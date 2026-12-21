#!/usr/bin/env python3
"""Generates the Swift glyph paths of the interface icons from shared/icons/material/*.svg.

Input: every `*.svg` in the icons folder (Material Symbols Rounded, one or more `<path d=...>` each). The file
stem must be lower-case snake_case; it becomes the raw value of a `MaterialIcon` case, whose name is the
lowerCamelCase of the stem (`play_arrow` becomes `playArrow`). Path data is normalised to absolute M/L/Q/C/Z
commands in a 24x24 box with y down, the same rules as shared/build/icons.rs on Windows: M L H V Q T C S Z
in both cases are accepted, arcs and any other command are an error, a coordinate outside the box is an error.
Coordinates are rounded to 4 decimals. Output: `enum MaterialIcon` with `var path: CGPath`, cached per icon.
Nothing is read at runtime. The output is written only when its content changes.

Usage: gen-icons.py [--icons DIR] [--out FILE]   (standard library only)
"""
import argparse
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

NUMBER = re.compile(r"[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?")
TOKEN = re.compile(r"\s*,?\s*(?:([A-Za-z])|(" + NUMBER.pattern + "))")
# Number of arguments per command (lower-cased).
ARITY = {"m": 2, "l": 2, "h": 1, "v": 1, "q": 4, "t": 2, "c": 6, "s": 4, "z": 0}


class Error(Exception):
    pass


def camel(stem: str) -> str:
    parts = stem.split("_")
    return parts[0] + "".join(part[:1].upper() + part[1:] for part in parts[1:])


def tokenize(d: str) -> list:
    tokens = []
    pos = 0
    d = d.strip()
    while pos < len(d):
        match = TOKEN.match(d, pos)
        if not match:
            raise Error(f"unreadable path data near {d[pos:pos + 12]!r}")
        tokens.append(match.group(1) if match.group(1) else float(match.group(2)))
        pos = match.end()
    return tokens


def parse_view_box(text: str) -> tuple:
    try:
        values = [float(v) for v in re.split(r"[\s,]+", text.strip())]
    except ValueError as error:
        raise Error(f"invalid viewBox {text!r}") from error
    if len(values) != 4 or values[2] <= 0 or values[3] <= 0:
        raise Error(f"invalid viewBox {text!r}")
    return tuple(values)


def parse_path_data(d: str, view_box=(0.0, -960.0, 960.0, 960.0)) -> list:
    """Returns absolute ops in the 24x24 box: ("M", x, y), ("L", x, y), ("Q", ...), ("C", ...), ("Z",)."""
    vx, vy, vw, vh = view_box

    def norm(value: float) -> float:
        if not (0.0 <= value <= 24.0):
            raise Error(f"coordinate {value:g} is outside the 24x24 viewBox")
        return round(value, 4)

    def nx(x):
        return norm((x - vx) * 24.0 / vw)

    def ny(y):
        return norm((y - vy) * 24.0 / vh)

    tokens = tokenize(d)
    idx = 0
    cmd = None
    started = False
    cx = cy = sx = sy = 0.0
    last_q = last_c = None
    sub = []
    sub_draws = False
    ops = []

    def flush(close: bool):
        nonlocal sub, sub_draws
        if sub and sub_draws:
            ops.extend(sub)
            if close:
                ops.append(("Z",))
        sub = []
        sub_draws = False

    while idx < len(tokens):
        if isinstance(tokens[idx], str):
            cmd = tokens[idx]
            idx += 1
            if cmd.lower() not in ARITY:
                raise Error(f"unsupported path command {cmd!r}")
        elif cmd is None:
            raise Error(f"path must start with M/m: {d!r}")
        if not started and cmd.lower() != "m":
            raise Error(f"path must start with M/m: {d!r}")
        rel = cmd.islower()
        low = cmd.lower()
        if low == "z":
            flush(True)
            cx, cy = sx, sy
            last_q = last_c = None
            cmd = None
            continue
        count = ARITY[low]
        args = tokens[idx:idx + count]
        if len(args) != count or any(isinstance(a, str) for a in args):
            raise Error(f"missing numeric argument for {cmd!r} in {d!r}")
        idx += count
        if low != "m" and not sub:
            # A drawing command after Z begins a new subpath at the closed figure's start.
            sub.append(("M", nx(sx), ny(sy)))
        if low == "m":
            x, y = args
            if rel:
                x, y = x + cx, y + cy
            flush(False)
            started = True
            cx = sx = x
            cy = sy = y
            sub.append(("M", nx(cx), ny(cy)))
            last_q = last_c = None
            cmd = "l" if rel else "L"
        elif low == "l":
            x, y = args
            if rel:
                x, y = x + cx, y + cy
            cx, cy = x, y
            sub.append(("L", nx(cx), ny(cy)))
            sub_draws = True
            last_q = last_c = None
        elif low in ("h", "v"):
            v = args[0]
            if low == "h":
                cx = v + cx if rel else v
            else:
                cy = v + cy if rel else v
            sub.append(("L", nx(cx), ny(cy)))
            sub_draws = True
            last_q = last_c = None
        elif low == "q":
            qx, qy, x, y = args
            if rel:
                qx, qy, x, y = qx + cx, qy + cy, x + cx, y + cy
            last_q, last_c = (qx, qy), None
            cx, cy = x, y
            sub.append(("Q", nx(qx), ny(qy), nx(cx), ny(cy)))
            sub_draws = True
        elif low == "t":
            x, y = args
            if rel:
                x, y = x + cx, y + cy
            qx, qy = (2 * cx - last_q[0], 2 * cy - last_q[1]) if last_q else (cx, cy)
            last_q, last_c = (qx, qy), None
            cx, cy = x, y
            sub.append(("Q", nx(qx), ny(qy), nx(cx), ny(cy)))
            sub_draws = True
        elif low == "c":
            x1, y1, x2, y2, x, y = args
            if rel:
                x1, y1, x2, y2, x, y = x1 + cx, y1 + cy, x2 + cx, y2 + cy, x + cx, y + cy
            last_c, last_q = (x2, y2), None
            cx, cy = x, y
            sub.append(("C", nx(x1), ny(y1), nx(x2), ny(y2), nx(cx), ny(cy)))
            sub_draws = True
        else:  # "s"
            x2, y2, x, y = args
            if rel:
                x2, y2, x, y = x2 + cx, y2 + cy, x + cx, y + cy
            x1, y1 = (2 * cx - last_c[0], 2 * cy - last_c[1]) if last_c else (cx, cy)
            last_c, last_q = (x2, y2), None
            cx, cy = x, y
            sub.append(("C", nx(x1), ny(y1), nx(x2), ny(y2), nx(cx), ny(cy)))
            sub_draws = True
    flush(False)
    return ops


def parse_svg(text: str, source: str) -> list:
    try:
        root = ET.fromstring(text)
    except ET.ParseError as error:
        raise Error(f"{source}: {error}") from error
    if root.tag.rsplit("}", 1)[-1] != "svg":
        raise Error(f"{source}: missing <svg> element")
    if "viewBox" not in root.attrib:
        raise Error(f"{source}: missing viewBox")
    try:
        view_box = parse_view_box(root.attrib["viewBox"])
        ops = []
        for element in root.iter():
            if element.tag.rsplit("}", 1)[-1] == "path" and "d" in element.attrib:
                ops += parse_path_data(element.attrib["d"], view_box)
    except Error as error:
        raise Error(f"{source}: {error}") from error
    if not ops:
        raise Error(f"{source}: icon produced no path commands")
    return ops


def number(value: float) -> str:
    text = f"{value:.4f}".rstrip("0").rstrip(".")
    return text if text not in ("", "-0") else "0"


def point(x: float, y: float) -> str:
    return f"CGPoint(x: {number(x)}, y: {number(y)})"


def swift_ops(ops: list) -> list:
    lines = []
    for op in ops:
        kind, args = op[0], op[1:]
        pts = [point(args[i], args[i + 1]) for i in range(0, len(args), 2)]
        if kind == "M":
            lines.append(f"p.move(to: {pts[0]})")
        elif kind == "L":
            lines.append(f"p.addLine(to: {pts[0]})")
        elif kind == "Q":
            lines.append(f"p.addQuadCurve(to: {pts[1]}, control: {pts[0]})")
        elif kind == "C":
            lines.append(f"p.addCurve(to: {pts[2]}, control1: {pts[0]}, control2: {pts[1]})")
        else:
            lines.append("p.closeSubpath()")
    return lines


def render(icons: list) -> str:
    """icons: [(stem, ops)] sorted by stem."""
    if not icons:
        raise Error("no icons found")
    names = {}
    for stem, _ in icons:
        if not re.fullmatch(r"[a-z][a-z0-9]*(_[a-z0-9]+)*", stem):
            raise Error(f"{stem}: file name must be lower-case snake_case")
        name = camel(stem)
        if name in names:
            raise Error(f"{stem}: duplicate Swift name {name} (also {names[name]})")
        names[name] = stem
    out = [
        "// Generated by macos/tools/gen-icons.py from shared/icons/material. Do not edit.",
        "",
        "import CoreGraphics",
        "",
        "/// Material Symbols Rounded glyphs, each in a 24x24 box with y down and the origin at the top left.",
        "enum MaterialIcon: String, CaseIterable {",
    ]
    out += [f'    case {camel(stem)} = "{stem}"' for stem, _ in icons]
    out += ["", "    var path: CGPath {", "        switch self {"]
    out += [f"        case .{camel(stem)}: return MaterialIconPaths.{camel(stem)}" for stem, _ in icons]
    out += ["        }", "    }", "}", "", "private enum MaterialIconPaths {"]
    for stem, ops in icons:
        out.append(f"    static let {camel(stem)}: CGPath = {{")
        out.append("        let p = CGMutablePath()")
        out += [f"        {line}" for line in swift_ops(ops)]
        out += ["        return p", "    }()"]
    out += ["}", ""]
    return "\n".join(out)


def load(icons_dir: Path) -> list:
    files = sorted(icons_dir.glob("*.svg"))
    if not files:
        raise Error(f"{icons_dir}: no .svg files")
    icons = []
    for file in files:
        try:
            text = file.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as error:
            raise Error(f"{file}: {error}") from error
        icons.append((file.stem, parse_svg(text, file.name)))
    return icons


def main() -> int:
    root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--icons", type=Path, default=root.parent / "shared" / "icons" / "material")
    parser.add_argument("--out", type=Path, default=root / "Sources" / "Lanterna" / "Generated" / "MaterialIcons.swift")
    args = parser.parse_args()
    try:
        text = render(load(args.icons))
    except Error as error:
        print(f"gen-icons: {error}", file=sys.stderr)
        return 1
    args.out.parent.mkdir(parents=True, exist_ok=True)
    if not args.out.exists() or args.out.read_text(encoding="utf-8") != text:
        args.out.write_text(text, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
