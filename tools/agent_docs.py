#!/usr/bin/env python3
"""Check, stamp and index the agent card bundle under docs/agent/.

Run from the repository root (or pass --root). Stdlib only.

  check [--uncovered DIR...] [--stale-as-warning]  validate cards (format, covers, stale hash, index); exit 1 on ERROR
  stamp CARD...               rewrite src_hash and timestamp after updating a card
  index                       regenerate docs/agent/index.md
"""

from __future__ import annotations

import argparse
import hashlib
import re
import subprocess
import sys
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path


BUNDLE = Path("docs/agent")
INDEX_NAME = "index.md"
FORMAT_NAME = "card-format.md"
NON_CARD_NAMES = (INDEX_NAME, FORMAT_NAME)
CARD_TYPE = "Agent Card"
LABELS = ("PURPOSE", "ENTRY", "FLOW", "DATA", "CONTRACT", "RULES", "GOTCHAS", "CHANGE", "SEE")
REQUIRED_FIELDS = (
    "type",
    "title",
    "description",
    "tags",
    "status",
    "source_kind",
    "timestamp",
    "covers",
    "src_hash",
)
MAX_BODY_LINES = 150
HISTORY_RE = re.compile(
    r"\b(previously|formerly|no longer|was (fixed|changed|removed|renamed)|bug ?fix|hotfix|deprecated|TODO|FIXME)\b",
    re.IGNORECASE,
)
LABEL_RE = re.compile(r"^([A-Z]+):")
CONTINUATION_RE = re.compile(r"^(- |\d+\.|  )")


@dataclass
class Card:
    id: str
    path: Path
    meta: dict[str, str]
    covers: list[str]
    body: list[str]


def parse_list(value: str) -> list[str]:
    inner = value.strip()
    if inner.startswith("[") and inner.endswith("]"):
        inner = inner[1:-1]
    item_list = list()
    for raw in inner.split(","):
        item = raw.strip().strip("'\"").strip()
        if item:
            item_list.append(item)
    return item_list


def parse_card(root: Path, path: Path) -> Card:
    line_list = path.read_text(encoding="utf-8").splitlines()
    meta: dict[str, str] = {}
    body_start = 0
    if line_list and line_list[0].strip() == "---":
        end = None
        for number in range(1, len(line_list)):
            if line_list[number].strip() == "---":
                end = number
                break
        if end is not None:
            for raw in line_list[1:end]:
                if ":" in raw and not raw.lstrip().startswith("#"):
                    key, value = raw.split(":", 1)
                    meta[key.strip()] = value.strip()
            body_start = end + 1
    bundle = root / BUNDLE
    card_id = path.relative_to(bundle).with_suffix("").as_posix()
    return Card(
        id=card_id,
        path=path,
        meta=meta,
        covers=parse_list(meta.get("covers", "")),
        body=line_list[body_start:],
    )


def load_cards(root: Path) -> list[Card]:
    bundle = root / BUNDLE
    card_list = list()
    for path in bundle.rglob("*.md"):
        if path.parent == bundle and path.name in NON_CARD_NAMES:
            continue
        card_list.append(parse_card(root, path))
    return sorted(card_list, key=lambda card: card.id)


def git_visible_file(root: Path, directory: str = ".") -> set[Path] | None:
    """Git-tracked or untracked-not-ignored files under directory; None when root is not in a git repo."""
    result = subprocess.run(
        ["git", "-C", str(root), "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", directory],
        capture_output=True,
    )
    if result.returncode != 0:
        return None
    path_list = [root / name for name in result.stdout.decode("utf-8", "replace").split("\0") if name]
    return {path for path in path_list if path.is_file()}


def expand_covers(root: Path, covers: list[str]) -> tuple[list[Path], list[str]]:
    found: set[Path] = set()
    missing = list()
    visible = git_visible_file(root) if covers else None
    for pattern in covers:
        effective = pattern + "/*" if pattern.endswith("/**") or pattern == "**" else pattern
        match_list = [path for path in root.glob(effective) if path.is_file() and (visible is None or path in visible)]
        if not match_list:
            missing.append(pattern)
        found.update(match_list)
    return sorted(found, key=lambda path: path.relative_to(root).as_posix()), missing


def compute_hash(root: Path, files: list[Path]) -> str:
    digest = hashlib.sha256()
    for path in sorted(files, key=lambda item: item.relative_to(root).as_posix()):
        digest.update(path.relative_to(root).as_posix().encode("utf-8"))
        digest.update(b"\0")
        content = path.read_bytes()
        # Text checkout line endings vary by platform. Keep binary assets byte-exact.
        if b"\r\n" in content and b"\0" not in content:
            try:
                content.decode("utf-8")
            except UnicodeDecodeError:
                pass
            else:
                content = content.replace(b"\r\n", b"\n")
        digest.update(content)
        digest.update(b"\0")
    return digest.hexdigest()[:12]


def list_source_file(root: Path, directory: str) -> list[Path]:
    """Files under directory: git-tracked or untracked-not-ignored inside a git repo, every file otherwise."""
    visible = git_visible_file(root, directory)
    if visible is not None:
        return sorted(visible)
    return sorted(path for path in (root / directory).rglob("*") if path.is_file())


def check_format(card: Card) -> list[str]:
    report = list()
    last_index = -1
    seen_purpose = False
    for number, line in enumerate(card.body, start=1):
        if not line.strip():
            continue
        label_match = LABEL_RE.match(line)
        if label_match:
            label = label_match.group(1)
            if label not in LABELS:
                report.append(f"ERROR FORMAT {card.id} line {number}: unknown label {label}")
            else:
                index = LABELS.index(label)
                if index <= last_index:
                    report.append(f"ERROR FORMAT {card.id} line {number}: label {label} out of order")
                last_index = max(last_index, index)
                seen_purpose = seen_purpose or label == "PURPOSE"
        elif not CONTINUATION_RE.match(line):
            report.append(f"ERROR FORMAT {card.id} line {number}: not a label or continuation line")
        if HISTORY_RE.search(line):
            report.append(f"WARN HISTORY {card.id} line {number}: {line.strip()}")
    if not seen_purpose:
        report.append(f"ERROR FORMAT {card.id}: missing PURPOSE")
    if len(card.body) > MAX_BODY_LINES:
        report.append(f"ERROR FORMAT {card.id}: body has {len(card.body)} lines, max {MAX_BODY_LINES}")
    return report


def check_cards(root: Path, cards: list[Card], uncovered_dirs: list[str]) -> list[str]:
    report = list()
    covered: set[Path] = set()
    owner: dict[Path, str] = dict()
    for card in cards:
        for field in REQUIRED_FIELDS:
            if not card.meta.get(field):
                report.append(f"ERROR META {card.id} {field}")
        if card.meta.get("type") and card.meta["type"] != CARD_TYPE:
            report.append(f"ERROR META {card.id} type")
        files, missing = expand_covers(root, card.covers)
        for path in files:
            if path in owner and owner[path] != card.id:
                report.append(f"ERROR DOUBLE {path.relative_to(root).as_posix()}: {owner[path]} and {card.id}")
            owner.setdefault(path, card.id)
        covered.update(files)
        for pattern in missing:
            report.append(f"ERROR COVER {card.id} {pattern}")
        stored = card.meta.get("src_hash")
        if stored and stored != compute_hash(root, files):
            report.append(f"ERROR STALE {card.id}")
        report.extend(check_format(card))
    for directory in uncovered_dirs:
        for path in list_source_file(root, directory):
            if path not in covered:
                report.append(f"WARN UNCOVERED {path.relative_to(root).as_posix()}")
    return report


INDEX_HEADER = "# Agent docs index — read the matching card before touching an area; code wins on conflict."
FOLDER_ORDER = ("system", "domain", "features", "integrations")


def render_index(cards: list[Card]) -> str:
    group: dict[str, list[Card]] = {}
    for card in cards:
        folder = card.id.split("/", 1)[0] if "/" in card.id else "."
        group.setdefault(folder, list()).append(card)
    known = [folder for folder in FOLDER_ORDER if folder in group]
    other = sorted(folder for folder in group if folder not in FOLDER_ORDER)
    line_list = [INDEX_HEADER]
    for folder in known + other:
        line_list.append("")
        line_list.append(f"## {folder}")
        for card in group[folder]:
            line_list.append(f"{card.id} | {card.meta.get('description', '')} | {','.join(card.covers)}")
    return "\n".join(line_list) + "\n"


def stamp_card(root: Path, card: Card, now: datetime) -> None:
    files, _ = expand_covers(root, card.covers)
    replacement = {
        "src_hash": compute_hash(root, files),
        "timestamp": now.isoformat(timespec="seconds"),
    }
    line_list = card.path.read_text(encoding="utf-8").split("\n")
    in_frontmatter = False
    for number, line in enumerate(line_list):
        if line.strip() == "---":
            if in_frontmatter:
                break
            in_frontmatter = number == 0
            continue
        if in_frontmatter and ":" in line:
            key = line.split(":", 1)[0].strip()
            if key in replacement:
                line_list[number] = f"{key}: {replacement[key]}"
    card.path.write_text("\n".join(line_list), encoding="utf-8")


def find_card(root: Path, cards: list[Card], ref: str) -> Card | None:
    for card in cards:
        if card.id == ref or card.path == (root / ref).resolve() or card.path == root / ref:
            return card
    return None


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", default=".")
    sub = parser.add_subparsers(dest="command", required=True)
    check_parser = sub.add_parser("check")
    check_parser.add_argument("--uncovered", nargs="*", default=list())
    check_parser.add_argument(
        "--stale-as-warning",
        action="store_true",
        help="report STALE cards as WARN (a code change not yet stamped) instead of ERROR",
    )
    check_parser.add_argument("--root", default=argparse.SUPPRESS)
    stamp_parser = sub.add_parser("stamp")
    stamp_parser.add_argument("ref", nargs="+")
    stamp_parser.add_argument("--root", default=argparse.SUPPRESS)
    index_parser = sub.add_parser("index")
    index_parser.add_argument("--root", default=argparse.SUPPRESS)
    args = parser.parse_args(argv)

    root = Path(args.root).resolve()
    bundle = root / BUNDLE
    if not bundle.is_dir():
        print(f"agent_docs: {bundle} not found; run from the repository root or initialise docs/agent/", file=sys.stderr)
        return 2
    cards = load_cards(root)

    if args.command == "index":
        (bundle / INDEX_NAME).write_text(render_index(cards), encoding="utf-8")
        print(f"index: {len(cards)} cards")
        return 0

    if args.command == "stamp":
        now = datetime.now().astimezone()
        status = 0
        for ref in args.ref:
            card = find_card(root, cards, ref)
            if card is None:
                print(f"agent_docs: card not found: {ref}", file=sys.stderr)
                status = 1
            else:
                stamp_card(root, card, now)
                print(f"stamped {card.id}")
        return status

    report = check_cards(root, cards, args.uncovered)
    if args.stale_as_warning:
        report = [line.replace("ERROR STALE", "WARN STALE", 1) for line in report]
    index_path = bundle / INDEX_NAME
    if not index_path.is_file() or index_path.read_text(encoding="utf-8") != render_index(cards):
        report.append("ERROR INDEX docs/agent/index.md out of date; run index")
    for line in report:
        print(line)
    if any(line.startswith("ERROR") for line in report):
        return 1
    print(f"OK {len(cards)} cards")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
