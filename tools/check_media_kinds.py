#!/usr/bin/env python3
"""Fail when code outside the media-kind files decides behaviour from the kind of a file.

Run from the repository root (or pass --root). Python 3.8+, stdlib only.

Behaviour that depends on the kind of file is a question to `MediaProfile` (`core/src/media/profile.rs`), and
only `formats.rs`, `profile.rs` and the detector `media_info.rs` name a `MediaKind` variant. This tool scans:

  Rust   `MediaKind::<Variant>` (also `MediaKind::{Audio, ..}`) outside tests and the allowlist below.
  Swift  `kind == .audio`, `kind != .image`, `.video == kind`, `MediaKind.audio` and `case .audio` inside a
         `switch` on a kind, outside tests. Track kinds (`track.kind`, `$0.kind`) are not media kinds.

  --count   print only the number of violations per app and exit 0 (to drive them to zero)
  --root    the repository root (default: the current directory)
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

SCAN_DIRS = ("core/src", "windows/src", "linux/src", "macos/ffi/src", "macos/Sources")

# The app a path belongs to, for the per-app count.
APPS = (
    ("core", "core/src"),
    ("windows", "windows/src"),
    ("linux", "linux/src"),
    ("macos", "macos/"),
)

# Path prefix (a file or a folder) -> why it may name a media kind.
ALLOWED = {
    "core/src/media/formats.rs": "defines MediaKind and the extension lists that decide it",
    "core/src/media/profile.rs": "the profile table: one row per kind",
    "core/src/engine/player/media_info.rs": "the detector that decides the kind from the tracks and the sniffed content",
    "core/src/cast/http/": "an unrelated `MediaKind` of the cast HTTP server (stream parts), not the file kind",
}

RUST_VARIANT = re.compile(r"\bMediaKind::(?:\{|[A-Z][a-z]\w*)")
SWIFT_NOT_MEDIA = re.compile(r"(\$\d|\btracks?|\bt|\bsub|\bcandidate)\.kind\b")
SWIFT_CMP = re.compile(
    r"(?P<lhs>[\w$.]*[kK]ind)\s*(?:==|!=)\s*\.(?:video|audio|image)\b"
    r"|\.(?:video|audio|image)\s*(?:==|!=)\s*(?P<rhs>[\w$.]*[kK]ind)\b"
    r"|\bMediaKind\.(?:video|audio|image)\b"
    r"|\bif\s+case\s+\.(?:video|audio|image)\s*=\s*[\w$.]*[kK]ind\b"
)
SWIFT_SWITCH = re.compile(r"\bswitch\s+([\w$.()?]*[kK]ind)\s*\{")
SWIFT_CASE = re.compile(r"^\s*case\s+\.(?:video|audio|image)\b")

HINT_RUST = "ask a `MediaProfile` question (a named field) or add a method on `MediaKind` in formats.rs"
HINT_SWIFT = "ask the `MediaProfile` from `mediaProfile(kind:duration:image:)`, or `openableFormats()` for file types"


def is_test_file(path: Path) -> bool:
    name = path.name
    if name in ("tests.rs", "test_support.rs", "test_util.rs", "testing.rs") or name.endswith("_tests.rs"):
        return True
    if name.endswith("Tests.swift") or name.endswith("Test.swift"):
        return True
    return any(part in ("tests", "Tests", "test_support") for part in path.parts[:-1])


def allowed(rel: str) -> bool:
    return any(rel == prefix or (prefix.endswith("/") and rel.startswith(prefix)) for prefix in ALLOWED)


def app_of(rel: str) -> str:
    for app, prefix in APPS:
        if rel.startswith(prefix):
            return app
    return "other"


def code_part(line: str) -> str:
    """The line without a `//` comment (a `//` inside a string is rare enough here to ignore)."""
    stripped = line.lstrip()
    if stripped.startswith("//") or stripped.startswith("*") or stripped.startswith("/*"):
        return ""
    index = line.find(" //")
    return line if index < 0 else line[:index]


def rust_test_lines(lines: list[str]) -> set[int]:
    """The 0-based lines of items marked `#[cfg(test)]` (a module, an impl, a function, a use)."""
    skipped: set[int] = set()
    i = 0
    while i < len(lines):
        if re.match(r"\s*#\[cfg\(test\)\]", lines[i]):
            start, depth, seen = i, 0, False
            j = i
            while j < len(lines):
                text = code_part(lines[j])
                depth += text.count("{") - text.count("}")
                seen = seen or "{" in text
                if j > start and not text.lstrip().startswith("#[") and (
                    (seen and depth <= 0) or (not seen and text.rstrip().endswith(";"))
                ):
                    break
                j += 1
            skipped.update(range(start, min(j, len(lines) - 1) + 1))
            i = j + 1
        else:
            i += 1
    return skipped


def scan_rust(lines: list[str]) -> list[tuple[int, str]]:
    skipped = rust_test_lines(lines)
    found = []
    for n, line in enumerate(lines):
        if n in skipped:
            continue
        match = RUST_VARIANT.search(code_part(line))
        if match:
            found.append((n + 1, f"`{match.group(0)}` outside the media-kind files: {HINT_RUST}"))
    return found


def scan_swift(lines: list[str]) -> list[tuple[int, str]]:
    found = []
    switch_depths: list[int] = []  # brace depth just inside each open `switch` on a kind
    depth = 0
    for n, raw in enumerate(lines):
        line = code_part(raw)
        match = SWIFT_CMP.search(line)
        if match:
            subject = match.group("lhs") or match.group("rhs") or ""
            if not SWIFT_NOT_MEDIA.search(subject if "." in subject else "") and not SWIFT_NOT_MEDIA.search(line):
                found.append((n + 1, f"comparison with a media kind `{match.group(0).strip()}`: {HINT_SWIFT}"))
        if switch_depths and depth == switch_depths[-1] and SWIFT_CASE.match(line):
            found.append((n + 1, f"`{line.strip()}` switches on a media kind: {HINT_SWIFT}"))
        switch = SWIFT_SWITCH.search(line)
        if switch and not SWIFT_NOT_MEDIA.search(switch.group(1)):
            switch_depths.append(depth + 1)
        depth += line.count("{") - line.count("}")
        while switch_depths and depth < switch_depths[-1]:
            switch_depths.pop()
    return found


def scan(root: Path):
    """Yield (relative path, line, message) for every violation."""
    for scan_dir in SCAN_DIRS:
        base = root / scan_dir
        if not base.is_dir():
            continue
        for path in sorted(base.rglob("*")):
            if path.suffix not in (".rs", ".swift") or not path.is_file():
                continue
            rel = path.relative_to(root).as_posix()
            if is_test_file(Path(rel)) or allowed(rel):
                continue
            lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
            for line, message in scan_rust(lines) if path.suffix == ".rs" else scan_swift(lines):
                yield rel, line, message


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", default=".")
    parser.add_argument("--count", action="store_true", help="print the violations per app and exit 0")
    args = parser.parse_args(argv)
    root = Path(args.root)
    violations = list(scan(root))
    counts = {app: 0 for app, _ in APPS}
    for rel, _, _ in violations:
        counts[app_of(rel)] = counts.get(app_of(rel), 0) + 1
    if args.count:
        for app, count in counts.items():
            print(f"{app}: {count}")
        print(f"total: {len(violations)}")
        return 0
    for rel, line, message in violations:
        print(f"ERROR {rel}:{line}: {message}")
    if violations:
        per_app = ", ".join(f"{app} {count}" for app, count in counts.items())
        print(f"{len(violations)} media kind comparison(s) outside the allowlist ({per_app})", file=sys.stderr)
        return 1
    print("OK media kinds")
    return 0


if __name__ == "__main__":
    sys.exit(main())
