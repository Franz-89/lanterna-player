#!/usr/bin/env python3
"""Generates the Swift string tables of the Mac app from the TOML translation files.

Inputs (same flat TOML format, one file per language, same 10 language codes):
  shared/i18n/<lang>.toml   texts shared with the Windows app (never edited for Mac needs)
  macos/i18n/<lang>.toml         Mac-only keys (prefix `mac_`) and Mac overrides of shared keys
                                 (same key name, no prefix: e.g. `empty_hint` says ⌘O instead of Ctrl+O)

The Mac file wins over the shared one. Italian is the reference: the build fails when a language
misses a key, has an extra key, or uses other `{placeholders}` than Italian; when a Mac key without
the `mac_` prefix overrides nothing (a typo), or a `mac_` key shadows a shared one; and when a
language file is missing on one side. Output: static tables, nothing is read at runtime.

Usage: gen-strings.py [--shared DIR] [--mac DIR] [--out FILE]   (standard library only)
"""
import argparse
import re
import sys
import tomllib
from pathlib import Path

REFERENCE = "it"
MAC_PREFIX = "mac_"
SWIFT_KEYWORDS = {"default", "in", "is", "as", "case", "class", "func", "let", "var", "open", "close", "init", "self", "super", "repeat", "where"}


class Error(Exception):
    pass


def placeholders(source: str, key: str, text: str) -> frozenset:
    names = set()
    rest = text
    while "{" in rest:
        literal, _, tail = rest.partition("{")
        if "}" in literal:
            raise Error(f"{source}: key {key!r} has an unmatched closing brace")
        name, closed, rest = tail.partition("}")
        if not closed:
            raise Error(f"{source}: key {key!r} has an unclosed placeholder")
        if not re.fullmatch(r"[a-z][a-zA-Z0-9]*(_[a-zA-Z0-9]+)*", name):
            raise Error(f"{source}: key {key!r} has an invalid placeholder near {name!r}")
        names.add(name)
    if "}" in rest:
        raise Error(f"{source}: key {key!r} has an unmatched closing brace")
    return frozenset(names)


def load_dir(directory: Path) -> dict:
    tables = {}
    if not directory.is_dir():
        raise Error(f"cannot read {directory}")
    for path in sorted(directory.glob("*.toml")):
        try:
            table = tomllib.loads(path.read_text(encoding="utf-8"))
        except (tomllib.TOMLDecodeError, UnicodeDecodeError) as error:
            raise Error(f"{path}: {error}") from error
        for key, value in table.items():
            if not isinstance(value, str):
                raise Error(f"{path}: key {key!r} must be a string")
        tables[path.stem] = table
    return tables


def merge(shared: dict, mac: dict, shared_dir: Path, mac_dir: Path) -> dict:
    """Returns {language: {key: text}} after checking every rule; raises Error listing all problems."""
    problems = []
    if REFERENCE not in shared:
        raise Error(f"missing {shared_dir / (REFERENCE + '.toml')}")
    if set(shared) != set(mac):
        problems.append(
            f"language files differ: only in {shared_dir}: {sorted(set(shared) - set(mac))}; "
            f"only in {mac_dir}: {sorted(set(mac) - set(shared))}")
    merged = {}
    for code in sorted(set(shared) & set(mac)):
        shared_table, mac_table = shared[code], mac[code]
        table = dict(shared_table)
        for key, value in mac_table.items():
            if key.startswith(MAC_PREFIX):
                if key in shared_table:
                    problems.append(f"{mac_dir / (code + '.toml')}: Mac-only key {key!r} also exists in the shared file")
            elif key not in shared_table:
                problems.append(f"{mac_dir / (code + '.toml')}: key {key!r} overrides nothing "
                                f"(Mac-only keys start with {MAC_PREFIX!r})")
            table[key] = value
        merged[code] = table
    if problems:
        raise Error("\n".join(problems))
    reference = merged[REFERENCE]
    ref_placeholders = {key: placeholders(f"{REFERENCE}.toml", key, text) for key, text in reference.items()}
    for code, table in merged.items():
        missing = sorted(set(reference) - set(table))
        extra = sorted(set(table) - set(reference))
        if missing or extra:
            problems.append(f"{code}: keys differ from it (missing: {missing}; extra: {extra})")
            continue
        for key, text in table.items():
            if "�" in text:
                problems.append(f"{code}: key {key!r} contains U+FFFD (encoding damage)")
            if text.count("?") > reference[key].count("?"):
                problems.append(f"{code}: key {key!r} has more '?' than it (non-ASCII characters lost in encoding?)")
            try:
                found = placeholders(f"{code}.toml", key, text)
            except Error as error:
                problems.append(str(error))
                continue
            if found != ref_placeholders[key]:
                problems.append(f"{code}: key {key!r} has placeholders {sorted(found)}; "
                                f"expected {sorted(ref_placeholders[key])} from it")
    if problems:
        raise Error("\n".join(problems))
    return merged


def camel(name: str, upper_first: bool) -> str:
    parts = re.split(r"[_-]", name)
    words = [parts[0][:1].upper() + parts[0][1:] if upper_first else parts[0]]
    words += [part[:1].upper() + part[1:] for part in parts[1:]]
    result = "".join(words)
    if not upper_first and result in SWIFT_KEYWORDS:
        result = f"`{result}`"
    return result


def swift_string(text: str) -> str:
    out = []
    for ch in text:
        if ch == "\\":
            out.append("\\\\")
        elif ch == '"':
            out.append('\\"')
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\t":
            out.append("\\t")
        elif ord(ch) < 0x20:
            out.append(f"\\u{{{ord(ch):x}}}")
        else:
            out.append(ch)
    return '"' + "".join(out) + '"'


def render(merged: dict) -> str:
    codes = sorted(merged)
    keys = sorted(merged[REFERENCE])
    case_names = {}
    for code in codes:
        name = camel(code, upper_first=False).strip("`")
        if name in case_names.values():
            raise Error(f"language code {code!r} maps to a duplicate Swift name {name}")
        case_names[code] = name
    key_names = {}
    for key in keys:
        name = camel(key, upper_first=False)
        if name in key_names.values():
            raise Error(f"key {key!r} maps to a duplicate Swift name {name}")
        key_names[key] = name
    out = ["// Generated by macos/tools/gen-strings.py from shared/i18n and macos/i18n. Do not edit.", ""]
    out.append("/// The interface languages, in the order of their codes.")
    out.append("enum Lang: Int, CaseIterable {")
    out.append("    case " + ", ".join(case_names[c] for c in codes))
    out.append("")
    out.append("    var code: String {")
    out.append("        switch self {")
    for code in codes:
        out.append(f"        case .{case_names[code]}: {swift_string(code)}")
    out.append("        }")
    out.append("    }")
    out.append("}")
    out.append("")
    out.append("/// The translation keys (the TOML keys in lowerCamelCase).")
    out.append("enum Key: Int {")
    for key in keys:
        out.append(f"    case {key_names[key]}")
    out.append("}")
    out.append("")
    out.append("/// The TOML key of every `Key`, indexed by `Key.rawValue` (what the Rust side calls the texts).")
    out.append("enum KeyNames {")
    out.append("    static let all: [String] = [")
    for key in keys:
        out.append(f"        {swift_string(key)},")
    out.append("    ]")
    out.append("}")
    out.append("")
    out.append("/// One table per language, indexed by `Key.rawValue`.")
    out.append("enum StringTables {")
    out.append("    static let all: [[String]] = [" + ", ".join(case_names[c] for c in codes) + "]")
    for code in codes:
        out.append(f"    static let {case_names[code]}: [String] = [")
        for key in keys:
            out.append(f"        {swift_string(merged[code][key])},")
        out.append("    ]")
    out.append("}")
    out.append("")
    return "\n".join(out)


def main() -> int:
    here = Path(__file__).resolve().parent
    root = here.parent
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--shared", type=Path, default=root.parent / "shared" / "i18n")
    parser.add_argument("--mac", type=Path, default=root / "i18n")
    parser.add_argument("--out", type=Path, default=root / "Sources" / "Lanterna" / "Generated" / "StringTables.swift")
    args = parser.parse_args()
    try:
        merged = merge(load_dir(args.shared), load_dir(args.mac), args.shared, args.mac)
        text = render(merged)
    except Error as error:
        print(f"gen-strings: {error}", file=sys.stderr)
        return 1
    args.out.parent.mkdir(parents=True, exist_ok=True)
    if not args.out.exists() or args.out.read_text(encoding="utf-8") != text:
        args.out.write_text(text, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
