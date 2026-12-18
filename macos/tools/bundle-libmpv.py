#!/usr/bin/env python3
"""Copies libmpv and every non-system dylib it needs into Lanterna.app/Contents/Frameworks.

Usage: bundle-libmpv.py <Lanterna.app> [--source /opt/homebrew/lib/libmpv.2.dylib] [--ffmpeg <ffmpeg>]

A release build passes the universal libmpv that tools/build-deps.sh builds (arm64 + x86_64, LGPL); the Homebrew
copy (arm64 only, GPL) is the default for local debug bundles only. `--ffmpeg` adds the command-line `ffmpeg` that
the same script builds (it converts files for a TV): it is copied to Contents/Frameworks/ffmpeg, shares the dylibs
and gets @loader_path as its rpath.

- Walks `otool -L` recursively, for every architecture in the file; /usr/lib and /System are system libraries and
  stay as they are. @rpath references are resolved next to the library that makes them, then in the source's folder
  (and in /opt/homebrew/lib only when the source itself is Homebrew's).
- Each library is copied once (by real path) under its real file name; every other name used to
  reference it (symlinks such as libavcodec.62.dylib) becomes a symlink next to it.
- Install names and dependency paths are rewritten to @rpath/<name>; the executable gets
  @executable_path/../Frameworks as an rpath.
- Every dylib and then the app are re-signed ad hoc (Developer ID is a later step).
- Fails loudly on a missing dependency, two different libraries with the same name, a library that
  lacks one of the executable's architectures, or any leftover path outside the system after the rewrite.
"""
import os
import re
import shutil
import subprocess
import sys

SYSTEM_PREFIXES = ("/usr/lib/", "/System/")
HOMEBREW_LIB = "/opt/homebrew/lib"
FALLBACK_DIRS = []


def run(*cmd):
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout


def die(msg):
    print(f"bundle-libmpv: error: {msg}", file=sys.stderr)
    sys.exit(1)


def archs_of(path):
    return run("lipo", "-archs", path).split()


def deps_of(path):
    """Dependency paths as written in the file, all architectures together (in order, without repeats)."""
    out = []
    for arch in archs_of(path):
        # The first line is the file name; the library's own name, if any, is among the rest.
        for line in run("otool", "-arch", arch, "-L", path).splitlines()[1:]:
            dep = line.strip().split(" (")[0]
            if dep not in out:
                out.append(dep)
    return out


def own_id(path):
    lines = run("otool", "-arch", archs_of(path)[0], "-D", path).splitlines()
    return lines[1].strip() if len(lines) > 1 else None


def rpaths_of(path):
    out = []
    for arch in archs_of(path):
        text = run("otool", "-arch", arch, "-l", path)
        for rp in re.findall(r"cmd LC_RPATH\n\s+cmdsize \d+\n\s+path (.+?) \(offset", text):
            if rp not in out:
                out.append(rp)
    return out


def resolve(dep, referrer):
    """Absolute real path of `dep` as seen from `referrer`, or None for a system library."""
    if dep.startswith(SYSTEM_PREFIXES):
        return None
    candidates = []
    if dep.startswith("@rpath/"):
        rest = dep[len("@rpath/"):]
        for rp in rpaths_of(referrer):
            rp = rp.replace("@loader_path", os.path.dirname(referrer))
            candidates.append(os.path.join(rp, rest))
        candidates += [os.path.join(d, rest) for d in FALLBACK_DIRS]
    elif dep.startswith("@loader_path/"):
        candidates.append(os.path.join(os.path.dirname(referrer), dep[len("@loader_path/"):]))
    elif dep.startswith("@executable_path/"):
        die(f"{referrer} references {dep}: unsupported")
    else:
        candidates.append(dep)
    for c in candidates:
        if os.path.exists(c):
            return os.path.realpath(c)
    die(f"{referrer} needs {dep}, not found (tried {candidates})")


def main():
    args = sys.argv[1:]
    source = "/opt/homebrew/lib/libmpv.2.dylib"
    if "--source" in args:
        i = args.index("--source")
        source = args[i + 1]
        del args[i:i + 2]
    ffmpeg = None
    if "--ffmpeg" in args:
        i = args.index("--ffmpeg")
        ffmpeg = os.path.abspath(args[i + 1])
        del args[i:i + 2]
        if not os.path.isfile(ffmpeg):
            die(f"{ffmpeg} not found")
    if len(args) != 1:
        die("usage: bundle-libmpv.py <Lanterna.app> [--source libmpv.dylib] [--ffmpeg ffmpeg]")
    app = os.path.abspath(args[0])
    exe = os.path.join(app, "Contents", "MacOS", "Lanterna")
    frameworks = os.path.join(app, "Contents", "Frameworks")
    if not os.path.isfile(exe):
        die(f"{exe} not found")
    if not os.path.exists(source):
        die(f"{source} not found")
    FALLBACK_DIRS.append(os.path.dirname(os.path.abspath(source)))
    if os.path.realpath(source).startswith("/opt/homebrew/"):
        FALLBACK_DIRS.append(HOMEBREW_LIB)
    exe_archs = archs_of(exe)

    # Phase 1: collect the closure. real path -> real file name; alias name -> real path.
    root = os.path.realpath(source)
    libs = {}      # real path -> real basename
    by_name = {}   # real basename -> real path
    aliases = {}   # alias basename -> real path
    deps_map = {}  # real path -> [(dep string as written, real path)]
    queue = [root]
    ffmpeg_real = os.path.realpath(ffmpeg) if ffmpeg else None
    if ffmpeg_real:
        queue.append(ffmpeg_real)
    while queue:
        p = queue.pop()
        if p in libs:
            continue
        name = os.path.basename(p)
        if name in by_name and by_name[name] != p:
            die(f"two different libraries named {name}: {by_name[name]} and {p}")
        libs[p] = name
        by_name[name] = p
        missing = [a for a in exe_archs if a not in archs_of(p)]
        if missing:
            die(f"{p} lacks {', '.join(missing)}, which the app is built for")
        me = None if p == ffmpeg_real else own_id(p)
        entries = []
        for dep in deps_of(p):
            if me and dep == me:
                continue
            real = resolve(dep, p)
            if real is None:
                continue
            entries.append((dep, real))
            alias = os.path.basename(dep)
            if alias != os.path.basename(real):
                if aliases.get(alias, real) != real:
                    die(f"alias {alias} points to two libraries")
                aliases[alias] = real
            queue.append(real)
        deps_map[p] = entries

    # The name the app loads libmpv with must exist too.
    src_alias = os.path.basename(source)
    if src_alias != libs[root]:
        aliases[src_alias] = root
    for alias in aliases:
        if alias in by_name:
            die(f"alias {alias} collides with a real library name")

    # Phase 2: copy.
    shutil.rmtree(frameworks, ignore_errors=True)
    os.makedirs(frameworks)
    for p, name in libs.items():
        dst = os.path.join(frameworks, name)
        shutil.copyfile(p, dst)
        os.chmod(dst, 0o755)
    for alias, real in aliases.items():
        os.symlink(libs[real], os.path.join(frameworks, alias))

    # Phase 3: rewrite install names and dependency paths.
    for p, name in libs.items():
        dst = os.path.join(frameworks, name)
        cmd = ["install_name_tool"] if p == ffmpeg_real else ["install_name_tool", "-id", f"@rpath/{name}"]
        for dep, real in deps_map[p]:
            new = f"@rpath/{os.path.basename(dep)}"
            if dep != new:
                cmd += ["-change", dep, new]
        # Homebrew rpaths would point outside the app.
        for rp in rpaths_of(dst):
            cmd += ["-delete_rpath", rp]
        if p == ffmpeg_real:
            cmd += ["-add_rpath", "@loader_path"]
        cmd.append(dst)
        run(*cmd)
    if "@executable_path/../Frameworks" not in rpaths_of(exe):
        run("install_name_tool", "-add_rpath", "@executable_path/../Frameworks", exe)

    # Phase 4: nothing may point outside the system or the bundle.
    for name in libs.values():
        dst = os.path.join(frameworks, name)
        for dep in deps_of(dst):
            if dep.startswith(SYSTEM_PREFIXES) or dep == f"@rpath/{name}":
                continue
            if dep.startswith("@rpath/") and os.path.exists(os.path.join(frameworks, dep[7:])):
                continue
            die(f"{name} still references {dep}")
        if rpaths_of(dst) != (["@loader_path"] if name == "ffmpeg" else []):
            die(f"{name} still has rpaths {rpaths_of(dst)}")

    # Phase 5: sign (dylibs first, then the app).
    for name in libs.values():
        run("codesign", "--force", "--sign", "-", os.path.join(frameworks, name))
    run("codesign", "--force", "--sign", "-", app)

    size = sum(os.path.getsize(os.path.join(frameworks, n)) for n in libs.values())
    print(f"Bundled {len(libs)} dylibs ({size / 1e6:.1f} MB, {' '.join(exe_archs)}) into {frameworks}")


if __name__ == "__main__":
    main()
