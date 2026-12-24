#!/usr/bin/env python3
"""Generate every platform icon from the SVG sources in shared/brand/.

Inputs: shared/brand/*.svg (256x256 viewBox, transparent background). A source
named `<name>-small.svg` replaces `<name>.svg` for sizes <= 24 px.

Each SVG is rasterised once at 1024x1024 with headless Chrome, then downscaled
with Pillow (LANCZOS, premultiplied alpha) for every size. Outputs are listed in
`outputs()`: Windows .ico, macOS .icns, site favicon, Linux hicolor PNGs.
A file is written only when its bytes change.

Usage: python tools/make-icons.py [--chrome PATH] [--only NAME...]
NAME is an output file name or a group (lanterna.ico, Lanterna.icns, linux-app, ...).
Needs Python 3 and Pillow; Chrome is found on PATH or in the usual install folders.
"""
import argparse
import io
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
BRAND = ROOT / "shared" / "brand"
MASTER = 1024
SMALL_MAX = 24
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
# (ICNS type, pixel size); sizes without a point-size name are the @2x variants.
ICNS_TYPES = [
    (b"icp4", 16), (b"icp5", 32), (b"icp6", 64), (b"ic07", 128), (b"ic08", 256),
    (b"ic09", 512), (b"ic10", 1024), (b"ic11", 32), (b"ic12", 64), (b"ic13", 256),
    (b"ic14", 512),
]
APP_ID = "io.github.franz_89.lanterna-player"
LINUX_ICONS = ROOT / "linux" / "data" / "icons" / "hicolor"


def outputs():
    """One line per output: (group, path, format, svg name)."""
    rows = [
        ("windows", ROOT / "windows/assets/lanterna.ico", "ico", "app"),
        ("windows", ROOT / "windows/assets/file-video.ico", "ico", "video"),
        ("windows", ROOT / "windows/assets/file-audio.ico", "ico", "audio"),
        ("windows", ROOT / "windows/assets/file-video-360.ico", "ico", "video-360"),
        ("windows", ROOT / "windows/assets/file-image.ico", "ico", "image"),
        ("windows", ROOT / "windows/assets/file-model.ico", "ico", "model-3d"),
        ("windows", ROOT / "windows/assets/file-image-360.ico", "ico", "image-360"),
        ("site", ROOT / "site/lanterna.ico", "ico", "app"),
        ("macos", ROOT / "macos/Assets/Lanterna.icns", "icns", "app-macos"),
        ("macos", ROOT / "macos/Assets/FileVideo.icns", "icns", "video"),
        ("macos", ROOT / "macos/Assets/FileAudio.icns", "icns", "audio"),
        ("macos", ROOT / "macos/Assets/FileVideo360.icns", "icns", "video-360"),
        ("macos", ROOT / "macos/Assets/FileImage.icns", "icns", "image"),
        ("macos", ROOT / "macos/Assets/FileModel.icns", "icns", "model-3d"),
        ("macos", ROOT / "macos/Assets/FileImage360.icns", "icns", "image-360"),
    ]
    for d in sorted(LINUX_ICONS.glob("*x*")):
        size = int(d.name.split("x")[0])
        rows.append(("linux-app", d / "apps" / f"{APP_ID}.png", f"png{size}", "app"))
        rows.append(("linux-mime", d / "mimetypes" / f"{APP_ID}.video-360.png", f"png{size}", "video-360"))
    return rows


def find_chrome(override):
    cands = [override] if override else []
    cands += [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    ]
    cands += [shutil.which(n) for n in ("google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "chrome")]
    for c in cands:
        if c and Path(c).exists():
            return c
    sys.exit("Chrome not found: pass --chrome PATH")


def rasterize(chrome, svg, tmp):
    """Render one SVG to a 1024x1024 RGBA image with a transparent background."""
    png = tmp / (svg.stem + ".png")
    page = tmp / (svg.stem + ".html")
    page.write_text(
        '<!doctype html><html><body style="margin:0;background:transparent">'
        f'<img src="{svg.as_uri()}" width="{MASTER}" height="{MASTER}" style="display:block">'
        "</body></html>",
        encoding="utf-8",
    )
    profile = tmp / ("profile-" + svg.stem)
    cmd = [
        chrome, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run",
        f"--user-data-dir={profile}", "--allow-file-access-from-files",
        "--default-background-color=00000000", f"--window-size={MASTER},{MASTER}",
        f"--screenshot={png}", page.as_uri(),
    ]
    subprocess.run(cmd, check=True, capture_output=True, timeout=120)
    # On Windows the launcher can exit before the browser process writes the file.
    last, deadline = -1, time.time() + 60
    while time.time() < deadline:
        size = png.stat().st_size if png.exists() else -1
        if size > 0 and size == last:
            break
        last = size
        time.sleep(0.5)
    else:
        sys.exit(f"Chrome produced no screenshot for {svg.name}")
    im = Image.open(png)
    im.load()
    if im.size != (MASTER, MASTER):
        sys.exit(f"{svg.name}: screenshot is {im.size}, expected {MASTER}x{MASTER}")
    im = im.convert("RGBA")
    alpha = im.getchannel("A")
    corners = [alpha.getpixel(p) for p in ((0, 0), (MASTER - 1, 0), (0, MASTER - 1), (MASTER - 1, MASTER - 1))]
    if any(corners) or alpha.getextrema()[1] == 0:
        sys.exit(f"{svg.name}: render has no transparent corners (corner alpha {corners})")
    return im


class Masters:
    def __init__(self, chrome, tmp):
        self.chrome, self.tmp, self.cache = chrome, tmp, {}

    def get(self, name):
        if name not in self.cache:
            svg = BRAND / f"{name}.svg"
            if not svg.exists():
                sys.exit(f"missing source {svg}")
            self.cache[name] = rasterize(self.chrome, svg, self.tmp)
        return self.cache[name]

    def size(self, name, px):
        """Image of `name` at px, using the -small source for small sizes."""
        if px <= SMALL_MAX and (BRAND / f"{name}-small.svg").exists():
            name = f"{name}-small"
        src = self.get(name)
        return src.convert("RGBa").resize((px, px), Image.LANCZOS).convert("RGBA")


def png_bytes(im):
    buf = io.BytesIO()
    im.save(buf, "PNG", optimize=True)
    return buf.getvalue()


def build_ico(masters, name):
    blobs = [(s, png_bytes(masters.size(name, s))) for s in ICO_SIZES]
    head = struct.pack("<HHH", 0, 1, len(blobs))
    offset = 6 + 16 * len(blobs)
    entries, data = b"", b""
    for s, b in blobs:
        entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(b), offset)
        offset += len(b)
        data += b
    return head + entries + data


def build_icns(masters, name):
    body = b""
    for typ, px in ICNS_TYPES:
        b = png_bytes(masters.size(name, px))
        body += typ + struct.pack(">I", len(b) + 8) + b
    return b"icns" + struct.pack(">I", len(body) + 8) + body


def build(masters, fmt, name):
    if fmt == "ico":
        return build_ico(masters, name)
    if fmt == "icns":
        return build_icns(masters, name)
    return png_bytes(masters.size(name, int(fmt[3:])))


def verify(path, fmt):
    if fmt == "ico":
        sizes = Image.open(path).info.get("sizes")
        assert sizes and {(s, s) for s in ICO_SIZES} <= set(sizes), f"{path}: ico sizes {sizes}"
    elif fmt == "icns":
        im = Image.open(path)
        assert im.info.get("sizes") or im.size, f"{path}: unreadable icns"
    else:
        assert Image.open(path).size == (int(fmt[3:]),) * 2, f"{path}: wrong png size"


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--chrome")
    ap.add_argument("--only", nargs="+", metavar="NAME")
    args = ap.parse_args()
    rows = outputs()
    if args.only:
        rows = [r for r in rows if r[0] in args.only or r[1].name in args.only]
        if not rows:
            sys.exit("--only matched nothing")
    chrome = find_chrome(args.chrome)
    with tempfile.TemporaryDirectory(prefix="lanterna-icons-", ignore_cleanup_errors=True) as t:
        masters = Masters(chrome, Path(t))
        for _group, path, fmt, name in rows:
            data = build(masters, fmt, name)
            old = path.read_bytes() if path.exists() else None
            if old == data:
                state = "unchanged"
            else:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
                state = "written"
            verify(path, fmt)
            print(f"{state:9} {path.relative_to(ROOT).as_posix()}")


if __name__ == "__main__":
    main()
