#!/usr/bin/env python3
"""Builds the "What's new" page, the home line and the Atom feed from the release notes.

    python3 tools/site_news.py build docs/release-notes releases.json site _site
    python3 tools/site_news.py check docs/release-notes [site]

`build` runs after `site_bundle.py build`: it fills the marked regions of `<out>/news.html` and
`<out>/index.html`, writes `<out>/news.xml` and copies the pictures the notes name from `<site>`.
`releases.json` is the output of
`gh release list --exclude-drafts --exclude-pre-releases --limit 100 --json tagName,publishedAt`.
Only tags of the form vX.Y.Z that are published appear, with GitHub's publication date, so the notes
of a coming version stay out of the page, the home line and the feed until its release.

`check` fails when a notes file cannot be read or has a headline that is too long; with `site` it
also fails when a named picture is missing.

Metadata in a notes file is two HTML comments, invisible on GitHub:
    <!-- news: one-line headline -->
    <!-- news-image: media/x.jpg | alt text -->        (optional)
Install, Requirements and Note sections are left out of the page; every other section stays.
Notes are escaped as text: only bold, code, links (https or same-site) and nested lists become HTML.
"""
from __future__ import annotations

import html
import json
import re
import shutil
import sys
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path

ORIGIN = "https://lanternaplayer.com/"
RELEASES_URL = "https://github.com/Franz-89/lanterna-player/releases"
SKIPPED_SECTIONS = {"install", "requirements", "note"}
HEADLINE_MAX = 90
# First words that keep their capital in the home line ("New in 0.8: Mac and Linux apps").
PROPER_WORDS = {"Mac", "Macs", "Linux", "Windows", "Lanterna", "Apple", "Google", "Blender", "GoPro", "Insta360", "DJI", "Chromecast"}
MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]

TAG_RE = re.compile(r"^v(\d+)\.(\d+)\.(\d+)$")
META_RE = re.compile(r"<!--\s*(news|news-image)\s*:\s*(.*?)\s*-->", re.S)
SECTION_RE = re.compile(r"^\*\*([^*:]{1,40}?)\*\*$|^\*\*([^*]{1,40}?):\*\*\s*(.*)$")
ITEM_RE = re.compile(r"^(\s*)[-*] +(.*)$")
INLINE_RE = re.compile(r"`([^`]+)`|\*\*(.+?)\*\*|\[([^\]]+)\]\(([^)\s]+)\)")


class NewsError(Exception):
    pass


@dataclass
class Notes:
    version: str
    headline: str
    image: tuple[str, str] | None
    intro: list = field(default_factory=list)
    sections: list = field(default_factory=list)  # (title, blocks)
    headline_from_text: bool = False


@dataclass
class Entry:
    notes: Notes
    published: str  # YYYY-MM-DD


def inline(text: str, base: str = "") -> str:
    """Escapes `text` and turns bold, code and safe links into HTML."""
    out: list[str] = []
    pos = 0
    for m in INLINE_RE.finditer(text):
        out.append(html.escape(text[pos:m.start()], quote=False))
        pos = m.end()
        code, bold, label, href = m.groups()
        if code is not None:
            out.append(f"<code>{html.escape(code, quote=False)}</code>")
        elif bold is not None:
            out.append(f"<strong>{inline(bold, base)}</strong>")
        elif href.startswith("https://"):
            out.append(f'<a href="{html.escape(href)}" rel="noopener">{html.escape(label, quote=False)}</a>')
        elif ":" not in href and not href.startswith("//"):
            out.append(f'<a href="{html.escape(base + href)}">{html.escape(label, quote=False)}</a>')
        else:
            out.append(html.escape(label, quote=False))
    out.append(html.escape(text[pos:], quote=False))
    return "".join(out)


def plain(text: str) -> str:
    """The text without markdown marks."""
    text = re.sub(r"\[([^\]]+)\]\([^)\s]+\)", r"\1", text)
    return re.sub(r"[`*]", "", text).strip()


def parse_blocks(lines: list[str]) -> list:
    """Paragraphs ("p", text) and lists ("ul", [(indent, text)]) of a run of lines."""
    blocks: list = []
    para: list[str] = []

    def flush() -> None:
        if para:
            blocks.append(("p", " ".join(para)))
            para.clear()

    for line in lines:
        item = ITEM_RE.match(line)
        if not line.strip():
            flush()
        elif item:
            flush()
            indent, text = len(item.group(1).expandtabs(4)), item.group(2).strip()
            if blocks and blocks[-1][0] == "ul":
                blocks[-1][1].append([indent, text])
            else:
                blocks.append(("ul", [[indent, text]]))
        elif blocks and blocks[-1][0] == "ul" and not para and line.startswith(" "):
            blocks[-1][1][-1][1] += " " + line.strip()  # a wrapped list item
        else:
            para.append(line.strip())
    flush()
    return blocks


def render_blocks(blocks: list, base: str = "") -> str:
    out: list[str] = []
    for kind, content in blocks:
        if kind == "p":
            out.append(f"<p>{inline(content, base)}</p>")
            continue
        stack: list[int] = []  # indents of the open lists
        for indent, text in content:
            if not stack:
                out.append("<ul>")
                stack.append(indent)
            elif indent > stack[-1]:
                out.append("<ul>")
                stack.append(indent)
            else:
                out.append("</li>")
                while len(stack) > 1 and indent < stack[-1]:
                    stack.pop()
                    out.append("</ul></li>")
            out.append(f"<li>{inline(text, base)}")
        out.append("</li>" + "</ul></li>" * (len(stack) - 1) + "</ul>")
    return "\n".join(out)


def parse_notes(version: str, text: str) -> Notes:
    text = text.lstrip("﻿").replace("\r\n", "\n").replace("\r", "\n")
    headline, image = "", None
    for kind, value in META_RE.findall(text):
        if kind == "news" and not headline:
            headline = " ".join(value.split())
        elif kind == "news-image" and image is None:
            src, _, alt = value.partition("|")
            image = (src.strip(), alt.strip())
    body = META_RE.sub("", text)
    if not body.strip():
        raise NewsError("the notes are empty")

    intro_lines: list[str] = []
    sections: list[tuple[str, list[str]]] = []
    for line in body.split("\n"):
        m = SECTION_RE.match(line)
        if m:
            title = (m.group(1) or m.group(2)).strip()
            sections.append((title, [m.group(3)] if m.group(3) else []))
        elif sections:
            sections[-1][1].append(line)
        else:
            intro_lines.append(line)

    notes = Notes(version=version, headline=headline, image=image, intro=parse_blocks(intro_lines))
    for title, lines in sections:
        if title.lower() not in SKIPPED_SECTIONS:
            notes.sections.append((title, parse_blocks(lines)))
    if not notes.headline:
        first = next((c for k, c in notes.intro if k == "p"), "")
        sentence = re.split(r"(?<=[.!?])\s", plain(first), maxsplit=1)[0].rstrip(".")
        if len(sentence) > HEADLINE_MAX:
            sentence = sentence[: HEADLINE_MAX - 1].rsplit(" ", 1)[0].rstrip(",;:") + "…"
        notes.headline, notes.headline_from_text = sentence, True
    return notes


def read_notes(notes_dir: Path, tag: str) -> Notes:
    path = notes_dir / f"{tag}.md"
    try:
        text = path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as exc:
        raise NewsError(f"cannot read {path}: {exc}") from exc
    try:
        return parse_notes(tag[1:], text)
    except NewsError as exc:
        raise NewsError(f"{path}: {exc}") from exc


def version_key(tag: str) -> tuple[int, int, int]:
    return tuple(int(n) for n in TAG_RE.match(tag).groups())  # type: ignore[return-value]


def published_entries(notes_dir: Path, releases: list) -> tuple[list[Entry], list[str]]:
    """Published app releases with notes, newest first, and the warnings for those without."""
    entries: list[Entry] = []
    warnings: list[str] = []
    for rel in releases:
        tag = rel.get("tagName", "")
        if not TAG_RE.match(tag) or rel.get("isDraft") or rel.get("isPrerelease") or not rel.get("publishedAt"):
            continue
        if not (notes_dir / f"{tag}.md").is_file():
            warnings.append(f"{tag} is published but {notes_dir / (tag + '.md')} does not exist: left out of the news")
            continue
        entries.append(Entry(read_notes(notes_dir, tag), rel["publishedAt"][:10]))
    entries.sort(key=lambda e: version_key("v" + e.notes.version), reverse=True)
    return entries, warnings


def date_text(day: str) -> str:
    y, m, d = (int(n) for n in day.split("-"))
    return f"{d} {MONTHS[m - 1]} {y}"


def home_line(entry: Entry) -> str:
    major, minor, patch = entry.notes.version.split(".")
    name = f"{major}.{minor}" if patch == "0" else entry.notes.version
    line = entry.notes.headline
    first = line.split(" ", 1)[0]
    if first not in PROPER_WORDS and not re.search(r"[A-Z0-9]", first[1:]):
        line = line[:1].lower() + line[1:]
    return f"New in {name}: {line}"


def render_entry(entry: Entry, is_first: bool) -> str:
    n = entry.notes
    parts = []
    if n.image:
        src, alt = n.image
        parts.append(f'<figure class="news-v__pic"><img src="{html.escape(src)}" alt="{html.escape(alt)}" loading="lazy" decoding="async"></figure>')
    parts.append('<div class="news-v__text">')
    parts.append(render_blocks(n.intro))
    for title, blocks in n.sections:
        parts.append(f"<h3>{html.escape(title, quote=False)}</h3>")
        parts.append(render_blocks(blocks))
    parts.append(f'<p class="news-v__more"><a class="link" href="{RELEASES_URL}/tag/v{n.version}" rel="noopener">Downloads for {n.version} on GitHub</a></p>')
    parts.append("</div>")
    return (
        f'<details class="news-v" id="v{n.version}"{" open" if is_first else ""}>\n'
        f'<summary><h2 class="news-v__title">Lanterna {n.version}</h2>'
        f'<time class="news-v__date" datetime="{entry.published}">{date_text(entry.published)}</time>'
        f'<span class="news-v__line">{html.escape(n.headline, quote=False)}</span></summary>\n'
        f'<div class="news-v__body">\n' + "\n".join(parts) + "\n</div>\n</details>"
    )


def render_feed(entries: list[Entry]) -> str:
    def esc(s: str) -> str:
        return html.escape(s, quote=False)

    updated = f"{entries[0].published}T00:00:00Z"
    out = [
        '<?xml version="1.0" encoding="utf-8"?>',
        '<feed xmlns="http://www.w3.org/2005/Atom">',
        "<title>Lanterna: what's new</title>",
        f'<id>{ORIGIN}news.html</id>',
        f'<link rel="alternate" type="text/html" href="{ORIGIN}news.html"/>',
        f'<link rel="self" type="application/atom+xml" href="{ORIGIN}news.xml"/>',
        f"<updated>{updated}</updated>",
        "<author><name>Lanterna</name></author>",
    ]
    for e in entries:
        n = e.notes
        body = render_blocks(n.intro, ORIGIN) + "".join(f"<h3>{esc(t)}</h3>" + render_blocks(b, ORIGIN) for t, b in n.sections)
        out += [
            "<entry>",
            f"<title>Lanterna {n.version}: {esc(n.headline)}</title>",
            f'<id>{ORIGIN}news.html#v{n.version}</id>',
            f'<link rel="alternate" type="text/html" href="{ORIGIN}news.html#v{n.version}"/>',
            f"<updated>{e.published}T00:00:00Z</updated>",
            f"<summary>{esc(n.headline)}</summary>",
            f'<content type="html">{esc(body)}</content>',
            "</entry>",
        ]
    out.append("</feed>")
    return "\n".join(out) + "\n"


def fill(page: str, name: str, content: str, where: str) -> str:
    pattern = re.compile(r"(<!--\s*news:" + name + r"\s*-->).*?(<!--\s*/news:" + name + r"\s*-->)", re.S)
    if not pattern.search(page):
        raise NewsError(f"{where} has no <!--news:{name}--> ... <!--/news:{name}--> region")
    return pattern.sub(lambda m: m.group(1) + content + m.group(2), page, count=1)


def build(notes_dir: Path, releases_file: Path, site: Path, out: Path) -> int:
    try:
        releases = json.loads(releases_file.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise NewsError(f"cannot read the release list {releases_file}: {exc}") from exc
    if not isinstance(releases, list):
        raise NewsError(f"{releases_file} is not a list of releases")
    entries, warnings = published_entries(notes_dir, releases)
    for w in warnings:
        print(f"::warning::{w}", file=sys.stderr)
    if not entries:
        raise NewsError("no published release has notes: refusing to publish an empty news page")

    news_page, home_page = out / "news.html", out / "index.html"
    for page in (news_page, home_page):
        if not page.is_file():
            raise NewsError(f"{page} is missing: run site_bundle.py build first")
    news_html = fill(
        news_page.read_text(encoding="utf-8"), "list",
        "\n" + "\n".join(render_entry(e, i == 0) for i, e in enumerate(entries)) + "\n", str(news_page))
    link = f'<a href="news.html">{html.escape(home_line(entries[0]), quote=False)}</a>'
    home_html = fill(home_page.read_text(encoding="utf-8"), "line", link, str(home_page))
    news_page.write_text(news_html, encoding="utf-8", newline="\n")
    home_page.write_text(home_html, encoding="utf-8", newline="\n")
    (out / "news.xml").write_text(render_feed(entries), encoding="utf-8", newline="\n")

    for e in entries:
        if e.notes.image:
            src = e.notes.image[0]
            source = (site / src).resolve()
            if not source.is_file() or site.resolve() not in source.parents:
                raise NewsError(f"{e.notes.version}: the picture {src} is not in {site}")
            target = out / src
            target.parent.mkdir(parents=True, exist_ok=True)
            if not target.is_file():
                shutil.copy2(source, target)
    print(f"site news: {len(entries)} versions, newest {entries[0].notes.version}; home line: {home_line(entries[0])}")
    return 0


def check(notes_dir: Path, site: Path | None) -> int:
    failed = 0
    files = sorted(p for p in notes_dir.glob("v*.md") if TAG_RE.match(p.stem))
    if not files:
        print(f"::error::site news: no notes files in {notes_dir}", file=sys.stderr)
        return 1
    for path in files:
        try:
            n = read_notes(notes_dir, path.stem)
            render_entry(Entry(n, "2000-01-01"), False)
            if len(n.headline) > HEADLINE_MAX:
                raise NewsError(f"{path}: the headline has {len(n.headline)} characters (at most {HEADLINE_MAX})")
            if n.headline_from_text:
                print(f"::warning::site news: {path} has no <!-- news: ... --> headline; the first sentence is used", file=sys.stderr)
            if n.image and site is not None and not (site / n.image[0]).is_file():
                raise NewsError(f"{path}: the picture {n.image[0]} is not in {site}")
            if n.image and not n.image[1]:
                raise NewsError(f"{path}: the picture {n.image[0]} has no alt text")
        except NewsError as exc:
            print(f"::error::site news: {exc}", file=sys.stderr)
            failed += 1
    if not failed:
        print(f"site news: {len(files)} notes files read")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    try:
        if len(argv) == 6 and argv[1] == "build":
            return build(Path(argv[2]), Path(argv[3]), Path(argv[4]), Path(argv[5]))
        if len(argv) in (3, 4) and argv[1] == "check":
            return check(Path(argv[2]), Path(argv[3]) if len(argv) == 4 else None)
    except NewsError as exc:
        print(f"::error::site news: {exc}", file=sys.stderr)
        return 1
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
