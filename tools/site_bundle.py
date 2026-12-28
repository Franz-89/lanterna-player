#!/usr/bin/env python3
"""Builds and checks the folder the website is deployed from.

site/ holds a whole design kit (demo pages, unused fragments and effects, tool state) of which
the pages load a small part. `build` copies only the files the pages reach; `check`
proves that every file those pages reference is in the deployed folder.

    python3 tools/site_bundle.py build site _site     copy the files the pages reach
    python3 tools/site_bundle.py check site _site     fail when a referenced file is missing
    python3 tools/site_bundle.py list site            print the files `build` would copy

A file is reached when it is one of the pages or of the files for search engines (robots.txt and
sitemap.xml, which `check` compares with the pages), or when a reached file names it: an
attribute of a page (src, href, poster, srcset, content), `url(...)` and `@import` in CSS, or a
quoted path (or `new URL('x', base)`) in a script, taken relative to the file and to the site
root. The kit also loads parts by name (`data-ui="files"` loads assets/ui/files/*, `data-fx`,
`data-moment` likewise); those folders are taken whole (without their demo.html), and so are fonts/ (with its licence) and assets/icons, whose files are
picked by name from diagram text (its demo page is left out). A new kit module loaded by a computed name needs a line in
DYNAMIC below.
"""
from __future__ import annotations

import re
import shutil
import sys
from pathlib import Path

PAGES = ["index.html", "compare.html", "formats.html", "news.html", "privacy.html", "command-line.html"]
# Read by search engines, named by no page.
ROOT_FILES = ["robots.txt", "sitemap.xml"]
ORIGIN = "https://lanternaplayer.com/"
# Folders taken whole: (attribute on a page, folder holding one sub-folder per value).
DYNAMIC = [("data-ui", "assets/ui"), ("data-fx", "assets/effects"), ("data-moment", "assets/moments")]
WHOLE_DIRS = ["assets/icons", "fonts"]
TEXT_SUFFIXES = {".html", ".css", ".js", ".mjs"}
# Files a page may name that the site does not carry itself (served by the deploy workflow).
EXTERNAL_PREFIXES = ("flatpak/",)

EXT = r"(?:js|mjs|css|json|svg|png|jpe?g|webp|gif|ico|woff2?|mp4|webm|vtt|html|mp3)"
ATTR_RE = re.compile(r"""\b(?:src|href|poster|data-src|data-href|content)\s*=\s*["']([^"']+)["']""")
SRCSET_RE = re.compile(r"""\bsrcset\s*=\s*["']([^"']+)["']""")
URL_RE = re.compile(r"""url\(\s*["']?([^"')]+?)["']?\s*\)""")
IMPORT_RE = re.compile(r"""@import\s+["']([^"']+)["']""")
STRING_RE = re.compile(r"""["'`]([A-Za-z0-9_./@%~-]*[A-Za-z0-9_-]\.""" + EXT + r""")(?:[?#][^"'`]*)?["'`]""")


def candidates(text: str, suffix: str) -> set[str]:
    found: set[str] = set()
    if suffix == ".html":
        found.update(ATTR_RE.findall(text))
        for srcset in SRCSET_RE.findall(text):
            found.update(part.split()[0] for part in srcset.split(",") if part.strip())
        found.update(URL_RE.findall(text))
        # inline scripts and styles of the page
        found.update(STRING_RE.findall(text))
    elif suffix == ".css":
        found.update(URL_RE.findall(text))
        found.update(IMPORT_RE.findall(text))
    else:
        found.update(STRING_RE.findall(text))
        found.update(URL_RE.findall(text))
    return found


def resolve(site: Path, owner: Path, ref: str) -> Path | None:
    ref = ref.strip()
    if ref.startswith(ORIGIN):
        ref = ref[len(ORIGIN):]
    if not ref or re.match(r"^(?:[a-z][a-z0-9+.-]*:|//|#|data:|\$|\{)", ref, re.I) or "${" in ref:
        return None
    ref = re.split(r"[?#]", ref, maxsplit=1)[0]
    if not ref or ref.endswith("/") or ref.startswith(EXTERNAL_PREFIXES):
        return None
    for base in (owner.parent, site):
        path = (base / ref.lstrip("/")).resolve() if ref.startswith("/") else (base / ref).resolve()
        try:
            path.relative_to(site.resolve())
        except ValueError:
            continue
        if path.is_file():
            return path
    return None


def page_attribute_values(site: Path, attribute: str) -> set[str]:
    values: set[str] = set()
    for page in PAGES:
        text = (site / page).read_text(encoding="utf-8")
        values.update(re.findall(r"""\b""" + re.escape(attribute) + r"""\s*=\s*["']([^"']+)["']""", text))
    return values


def reached(site: Path) -> set[Path]:
    site = site.resolve()
    seen: set[Path] = set()
    todo = [site / name for name in PAGES + ROOT_FILES]
    for attribute, folder in DYNAMIC:
        for name in page_attribute_values(site, attribute):
            directory = site / folder / name
            if directory.is_dir():
                todo.extend(p for p in directory.rglob("*") if p.is_file() and p.name != "demo.html")
    for folder in WHOLE_DIRS:
        todo.extend(p for p in (site / folder).rglob("*") if p.is_file() and p.suffix != ".html")
    while todo:
        path = todo.pop()
        if path in seen or not path.is_file():
            continue
        seen.add(path)
        if path.suffix.lower() in TEXT_SUFFIXES:
            text = path.read_text(encoding="utf-8", errors="replace")
            for ref in candidates(text, path.suffix.lower()):
                target = resolve(site, path, ref)
                if target is not None and target not in seen:
                    todo.append(target)
    return seen


def relative(site: Path, files: set[Path]) -> list[str]:
    return sorted(str(p.relative_to(site.resolve())) for p in files)


def build(site: Path, out: Path) -> int:
    files = relative(site, reached(site))
    for name in files:
        target = out / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(site / name, target)
    total = sum((site / n).stat().st_size for n in files)
    print(f"site bundle: {len(files)} files, {total / 1e6:.1f} MB copied to {out}")
    return 0


def search_engine_errors(out: Path) -> list[str]:
    """The sitemap lists every page once, at its canonical address, and robots.txt names it."""
    missing = [f"{name} is missing" for name in ROOT_FILES if not (out / name).is_file()]
    if missing:
        return missing
    errors = []
    listed = re.findall(r"<loc>\s*([^<\s]+)\s*</loc>", (out / "sitemap.xml").read_text(encoding="utf-8"))
    pages = [ORIGIN + ("" if page == "index.html" else page) for page in PAGES]
    if sorted(listed) != sorted(pages):
        different = ", ".join(sorted(set(listed) ^ set(pages))) or "a page is listed twice"
        errors.append(f"sitemap.xml and the pages of the site differ: {different}")
    if f"Sitemap: {ORIGIN}sitemap.xml" not in (out / "robots.txt").read_text(encoding="utf-8").splitlines():
        errors.append("robots.txt does not name the sitemap")
    return errors


def check(site: Path, out: Path) -> int:
    """Every file the pages reach in the source folder is in `out`, everything `out` references
    resolves inside `out`, and the files for search engines name the pages."""
    missing = [n for n in relative(site, reached(site)) if not (out / n).is_file()]
    for name in missing:
        print(f"::error::site bundle: {name} is referenced by the pages but not in {out}", file=sys.stderr)
    dangling = 0
    out_root, src_root = out.resolve(), site.resolve()
    for path in sorted(p for p in out_root.rglob("*") if p.suffix.lower() in TEXT_SUFFIXES):
        owner = src_root / path.relative_to(out_root)
        text = path.read_text(encoding="utf-8", errors="replace")
        for ref in candidates(text, path.suffix.lower()):
            target = resolve(src_root, owner, ref)
            if target is not None and not (out_root / target.relative_to(src_root)).is_file():
                print(f"::error::site bundle: {path.relative_to(out_root)} references {ref}, which is not in the bundle", file=sys.stderr)
                dangling += 1
    search = search_engine_errors(out)
    for error in search:
        print(f"::error::site bundle: {error}", file=sys.stderr)
    if missing or dangling or search:
        return 1
    print(f"site bundle: all files referenced by {', '.join(PAGES)} are present ({len(list(out_root.rglob('*')))} entries)")
    return 0


def main(argv: list[str]) -> int:
    if len(argv) >= 3 and argv[1] == "list":
        site = Path(argv[2])
        print("\n".join(relative(site, reached(site))))
        return 0
    if len(argv) == 4 and argv[1] in ("build", "check"):
        site, out = Path(argv[2]), Path(argv[3])
        return build(site, out) if argv[1] == "build" else check(site, out)
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
