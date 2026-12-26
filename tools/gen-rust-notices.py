#!/usr/bin/env python3
"""Writes the attribution notices of the Rust crates linked into a Lanterna build.

MIT, BSD, ISC and Apache-2.0 crates require their copyright notice and licence text to travel with the
binary. This reads `cargo metadata` of one or more manifests, keeps the crates the binary is built from
(normal dependencies on the given target platforms, no dev or build-only ones, not Lanterna's own crates),
collects each crate's licence files (LICENSE*, COPYING*, NOTICE*, UNLICENSE*) from its source folder and
writes one text file: every distinct licence text once, with the crates it applies to.

Usage:
  gen-rust-notices.py --manifest-path windows/Cargo.toml [--manifest-path ...] --target x86_64-pc-windows-msvc
                      [--target ...] --out THIRD-PARTY-RUST.txt [--offline]

The crate sources must be available to cargo (a normal build, or `cargo fetch`, or a vendored Flatpak
build with --offline). Exits with an error when the result is empty or a linked crate is missing its source.
"""
import argparse
import hashlib
import json
import os
import re
import subprocess
import sys

MIT_TEXT = (
    "Permission is hereby granted, free of charge, to any person obtaining a copy of this software and "
    "associated documentation files (the \"Software\"), to deal in the Software without restriction, including "
    "without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell "
    "copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the "
    "following conditions:\n\n"
    "The above copyright notice and this permission notice shall be included in all copies or substantial "
    "portions of the Software.\n\n"
    "THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT "
    "LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO "
    "EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN "
    "AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE "
    "OR OTHER DEALINGS IN THE SOFTWARE."
)

LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|notice|unlicense)([-_. ].*)?$", re.IGNORECASE)


def cargo_metadata(manifest, targets, offline):
    """The resolved dependency graph of one manifest, for the given target platforms (None = all)."""
    result = {"packages": {}, "nodes": {}, "roots": set()}
    for target in targets or [None]:
        cmd = ["cargo", "metadata", "--format-version", "1", "--locked", "--manifest-path", manifest]
        if target:
            cmd += ["--filter-platform", target]
        if offline:
            cmd.append("--offline")
        # cargo writes UTF-8, whatever the code page of the system says.
        out = subprocess.run(cmd, check=True, capture_output=True, encoding="utf-8").stdout
        meta = json.loads(out)
        for pkg in meta["packages"]:
            result["packages"][pkg["id"]] = pkg
        resolve = meta["resolve"]
        if resolve.get("root"):
            result["roots"].add(resolve["root"])
        for node in resolve["nodes"]:
            normal = {
                dep["pkg"]
                for dep in node["deps"]
                if any(kind["kind"] is None for kind in dep["dep_kinds"])
            }
            result["nodes"].setdefault(node["id"], set()).update(normal)
    return result


def linked_packages(graph):
    """Packages reachable from the roots through normal dependencies."""
    seen, stack = set(), list(graph["roots"])
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        stack.extend(graph["nodes"].get(pid, ()))
    return [graph["packages"][pid] for pid in seen]


def licence_files(pkg):
    folder = os.path.dirname(pkg["manifest_path"])
    found = []
    for name in sorted(os.listdir(folder)):
        path = os.path.join(folder, name)
        if os.path.isfile(path) and LICENCE_FILE.match(name):
            found.append((name, path))
    # Some crates keep their texts in a licenses/ folder (matched on the real entries: the file system may ignore case).
    for sub in sorted(os.listdir(folder)):
        sub_path = os.path.join(folder, sub)
        if sub.lower() in ("licenses", "license", "licence", "licences") and os.path.isdir(sub_path):
            for name in sorted(os.listdir(sub_path)):
                path = os.path.join(sub_path, name)
                if os.path.isfile(path):
                    found.append((f"{sub}/{name}", path))
    return found


def read_text(path):
    with open(path, "rb") as handle:
        return handle.read().decode("utf-8", errors="replace").replace("\r\n", "\n").strip("\n")


def notice_texts(pkg):
    """Include source notices and third-party code shipped below the crate root."""
    for _, path in licence_files(pkg):
        yield read_text(path)
    folder = os.path.dirname(pkg["manifest_path"])
    if pkg["name"] == "alass-core":
        # The crate publishes its copyright and GPL grant in the source header.
        source = read_text(os.path.join(folder, "src", "lib.rs"))
        header = source.split("\n\n", 1)[0].splitlines()
        if not any("Copyright" in line for line in header):
            sys.exit("gen-rust-notices: missing alass-core copyright header")
        # Each line, including blank lines, is a Rust line comment in this header.
        header = [line[2:].removeprefix(" ") for line in header if line.startswith("//")]
        yield "\n".join(header) + "\n\nThe full GNU GPL text is included in the accompanying LICENSE."
    if pkg["name"] == "meshopt":
        # The crate ships no licence file: the MIT notice of the bundled meshoptimizer is the tail
        # of its header, and the bindings have their own copyright.
        source = read_text(os.path.join(folder, "vendor", "src", "meshoptimizer.h"))
        start = source.rfind("/**\n * Copyright")
        if start < 0:
            sys.exit("gen-rust-notices: missing meshoptimizer copyright notice")
        notice = [line.removeprefix(" *").removeprefix(" ") for line in source[start:].splitlines()[1:-1]]
        authors = ", ".join(pkg.get("authors") or ["the authors of the meshopt crate"])
        yield (
            f"meshopt (Rust bindings): Copyright (c) {authors}. Licensed under the MIT license or the Apache "
            "License 2.0, at your option.\n\nmeshoptimizer (bundled in the crate):\n\n" + "\n".join(notice).strip("\n")
        )
    if pkg["name"] == "ufbx":
        # The crate (bindings and the bundled ufbx C library) ships no licence file; it is offered
        # under MIT or the Unlicense and Lanterna takes the MIT terms.
        authors = ", ".join(pkg.get("authors") or ["the authors of the ufbx crate"])
        yield (
            f"ufbx (Rust bindings and the bundled ufbx C library): Copyright (c) {authors}. Licensed under the MIT "
            "license or the Unlicense, at your option.\n\n" + MIT_TEXT
        )
    if pkg["name"] == "libwebp-sys":
        # The crate's own files cover the bindings; the bundled libwebp C code has its BSD licence here.
        for name in ("COPYING", "PATENTS"):
            yield read_text(os.path.join(folder, "vendor", name))
    if pkg["name"] == "rav1e":
        yield read_text(os.path.join(folder, "PATENTS"))
    if pkg["name"] == "webrtc-vad":
        for name in ("LICENSE", "PATENTS", "AUTHORS"):
            yield read_text(os.path.join(folder, "resources", "libfvad", name))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--manifest-path", action="append", required=True)
    parser.add_argument("--target", action="append", default=[])
    parser.add_argument("--out", required=True)
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()

    packages = {}
    for manifest in args.manifest_path:
        graph = cargo_metadata(manifest, args.target, args.offline)
        for pkg in linked_packages(graph):
            # Lanterna's own crates (path dependencies, no registry or git source) are GPL-3.0-or-later and
            # covered by the LICENSE file shipped next to these notices.
            if pkg["source"] is None:
                continue
            packages[(pkg["name"], pkg["version"])] = pkg

    if not packages:
        sys.exit("gen-rust-notices: no third-party crates found: the manifests or targets are wrong")

    texts = {}  # sha256 -> [text, [crates]]
    by_expression = {}  # licence expression -> digests of the texts of crates that have files
    without_files = []
    for (name, version), pkg in sorted(packages.items()):
        notices = [notice for notice in notice_texts(pkg) if notice]
        if not notices:
            without_files.append(pkg)
            continue
        label = f"{name} {version}"
        seen_here = set()
        for text in notices:
            digest = hashlib.sha256(text.encode()).hexdigest()
            if digest in seen_here:
                continue
            seen_here.add(digest)
            entry = texts.setdefault(digest, [text, []])
            entry[1].append(label)
            by_expression.setdefault(pkg.get("license"), set()).add(digest)

    # A crate that publishes no licence file (the uniffi crates are in a workspace whose LICENSE is not
    # packaged) gets the texts of a crate with the same licence expression, which are the standard text.
    unresolved = []
    for pkg in without_files:
        digests = by_expression.get(pkg.get("license")) if pkg.get("license") else None
        if not digests:
            unresolved.append(pkg)
            continue
        for digest in digests:
            texts[digest][1].append(f"{pkg['name']} {pkg['version']}")
    without_files = unresolved

    if not texts:
        sys.exit("gen-rust-notices: no licence texts found (are the crate sources downloaded?)")

    lines = [
        "Lanterna - third-party Rust crates",
        "==================================",
        "",
        "Lanterna is written in Rust. The crates below are compiled into the program. Each is distributed",
        "under the licence texts that follow, which are reproduced as the licences require. The crates are",
        "used unmodified; their source is on https://crates.io (name and version below) and in the",
        "Cargo.lock files of Lanterna's source code. Lanterna's own crates are covered by the GPL-3.0-or-later",
        "text in the LICENSE file shipped with this one.",
        "",
        f"{len(packages)} crates, {len(texts)} distinct licence texts.",
        "",
        "Crates (name version, licence expression, source)",
        "-------------------------------------------------",
    ]
    for (name, version), pkg in sorted(packages.items()):
        licence = pkg.get("license") or pkg.get("license_file") or "see the licence text"
        if name == "alass-core" and version == "2.0.0":
            licence = "GPL-3.0-or-later per source notice"
        if name == "webrtc-vad" and version == "0.4.0":
            licence = "MIT, with BSD-3-Clause libfvad"
        if name == "libwebp-sys":
            licence = "MIT, with BSD-3-Clause libwebp"
        lines.append(f"{name} {version}  ({licence})  https://crates.io/crates/{name}/{version}")
    lines.append("")
    for index, (digest, (text, crates)) in enumerate(
        sorted(texts.items(), key=lambda item: (-len(item[1][1]), item[1][1][0])), start=1
    ):
        lines.append("=" * 78)
        lines.append(f"Licence text {index} of {len(texts)}, applies to: " + ", ".join(crates))
        lines.append("=" * 78)
        lines.append("")
        lines.append(text)
        lines.append("")
    if without_files:
        lines.append("=" * 78)
        lines.append("Crates that publish no licence file")
        lines.append("=" * 78)
        lines.append("")
        for pkg in without_files:
            lines.append(
                f"{pkg['name']} {pkg['version']}: {pkg.get('license') or 'no licence expression'}"
                f" (copyright: {', '.join(pkg.get('authors') or ['see the crate source'])})"
            )
        lines.append("")
        print(
            "gen-rust-notices: no licence file in: "
            + ", ".join(f"{p['name']} {p['version']}" for p in without_files),
            file=sys.stderr,
        )

    out_dir = os.path.dirname(os.path.abspath(args.out))
    os.makedirs(out_dir, exist_ok=True)
    with open(args.out, "w", encoding="utf-8", newline="\n") as handle:
        handle.write("\n".join(lines))
    print(f"gen-rust-notices: {len(packages)} crates, {len(texts)} licence texts -> {args.out}", file=sys.stderr)


if __name__ == "__main__":
    main()
