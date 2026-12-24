#!/usr/bin/env python3
"""Makes the files of the 3D model section of the website (site/media/lantern.glb and its poster).

The source is the Khronos sample model "Lantern" (CC0, glTF-Binary). The made file keeps its three
nodes and its one material, and is light enough for a web page:

- the tangents are dropped (the viewer works the relief out from derivatives, as Lanterna does);
- the four 2048 px PNG textures become WebP through `EXT_texture_webp`, which is required, so the file
  is for readers that know it (Lanterna and the site's viewer do): colour 1024 px (the alpha channel
  is dropped, the material is opaque), normal 1024 px, metal-roughness 512 px, glow 512 px.

    python tools/site_model.py glb SOURCE.glb site/media/lantern.glb
    python tools/site_model.py poster PICTURE.png site/media/lantern-poster.webp [width]

`poster` turns a screenshot of the viewer into the WebP shown before the model loads and without
WebGL2 or JavaScript. Needs Pillow with WebP support, nothing else.
"""
from __future__ import annotations

import io
import json
import struct
import sys
from pathlib import Path

from PIL import Image

MAGIC, VERSION, JSON_CHUNK, BIN_CHUNK = 0x46546C67, 2, 0x4E4F534A, 0x004E4942
FLOAT, USHORT = 5126, 5123
# (size in pixels, WebP quality) of the colour, metal-roughness, normal and glow textures.
TEXTURES = [(1024, 82), (512, 80), (1024, 86), (512, 90)]
COMPONENTS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}


def read_glb(data: bytes) -> tuple[dict, bytes]:
    magic, version, _ = struct.unpack_from("<III", data, 0)
    if magic != MAGIC or version != VERSION:
        raise SystemExit("not a glTF 2.0 binary")
    document, blob, at = None, b"", 12
    while at < len(data):
        length, kind = struct.unpack_from("<II", data, at)
        chunk = data[at + 8 : at + 8 + length]
        if kind == JSON_CHUNK:
            document = json.loads(chunk)
        elif kind == BIN_CHUNK:
            blob = chunk
        at += 8 + length
    if document is None:
        raise SystemExit("no JSON chunk")
    return document, blob


def write_glb(document: dict, blob: bytes) -> bytes:
    text = json.dumps(document, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    blob += b"\0" * (-len(blob) % 4)
    total = 12 + 8 + len(text) + 8 + len(blob)
    return (
        struct.pack("<III", MAGIC, VERSION, total)
        + struct.pack("<II", len(text), JSON_CHUNK) + text
        + struct.pack("<II", len(blob), BIN_CHUNK) + blob
    )


def accessor_bytes(document: dict, blob: bytes, index: int) -> bytes:
    accessor = document["accessors"][index]
    view = document["bufferViews"][accessor["bufferView"]]
    if view.get("byteStride") or accessor.get("byteOffset") or accessor.get("sparse"):
        raise SystemExit("this script reads only tightly packed accessors without sparse data")
    size = {FLOAT: 4, USHORT: 2}[accessor["componentType"]] * COMPONENTS[accessor["type"]]
    start = view.get("byteOffset", 0)
    return blob[start : start + size * accessor["count"]]


def webp(image: Image.Image, size: int, quality: int) -> bytes:
    image = image.resize((size, size), Image.LANCZOS)
    out = io.BytesIO()
    image.save(out, "WEBP", quality=quality, method=6)
    return out.getvalue()


def make_glb(source: Path, target: Path) -> None:
    document, blob = read_glb(source.read_bytes())
    material = document["materials"][0]
    wanted = [
        material["pbrMetallicRoughness"]["baseColorTexture"]["index"],
        material["pbrMetallicRoughness"]["metallicRoughnessTexture"]["index"],
        material["normalTexture"]["index"],
        material["emissiveTexture"]["index"],
    ]
    out = bytearray()
    views, accessors, meshes = [], [], []

    def add_view(data: bytes, target_kind: int | None = None) -> int:
        out.extend(b"\0" * (-len(out) % 4))
        view = {"buffer": 0, "byteOffset": len(out), "byteLength": len(data)}
        if target_kind:
            view["target"] = target_kind
        out.extend(data)
        views.append(view)
        return len(views) - 1

    def add_accessor(view: int, component: int, count: int, kind: str, extra: dict | None = None) -> int:
        accessors.append({"bufferView": view, "componentType": component, "count": count, "type": kind, **(extra or {})})
        return len(accessors) - 1

    for mesh in document["meshes"]:
        (primitive,) = mesh["primitives"]
        attributes = primitive["attributes"]
        wanted_kinds = (("POSITION", "VEC3"), ("NORMAL", "VEC3"), ("TEXCOORD_0", "VEC2"))
        made = {}
        for name, kind in wanted_kinds:
            src = document["accessors"][attributes[name]]
            if src["componentType"] != FLOAT or src["type"] != kind:
                raise SystemExit(f"{mesh.get('name')}: {name} is not float {kind}")
            data = accessor_bytes(document, blob, attributes[name])
            extra = {}
            if name == "POSITION":
                values = struct.unpack(f"<{len(data) // 4}f", data)
                extra = {
                    "min": [min(values[k::3]) for k in range(3)],
                    "max": [max(values[k::3]) for k in range(3)],
                }
            made[name] = add_accessor(add_view(data, 34962), FLOAT, src["count"], kind, extra)
        indices = document["accessors"][primitive["indices"]]
        if indices["componentType"] != USHORT:
            raise SystemExit("indices are not 16 bit")
        made_indices = add_accessor(
            add_view(accessor_bytes(document, blob, primitive["indices"]), 34963), USHORT, indices["count"], "SCALAR"
        )
        meshes.append(
            {
                "name": mesh.get("name"),
                "primitives": [{"attributes": made, "indices": made_indices, "material": 0}],
            }
        )

    images, textures = [], []
    for slot, (size, quality) in zip(wanted, TEXTURES):
        picture = document["images"][document["textures"][slot]["source"]]
        view = document["bufferViews"][picture["bufferView"]]
        start = view["byteOffset"]
        image = Image.open(io.BytesIO(blob[start : start + view["byteLength"]]))
        data = webp(image.convert("RGB"), size, quality)
        images.append({"bufferView": add_view(data), "mimeType": "image/webp"})
        textures.append({"extensions": {"EXT_texture_webp": {"source": len(images) - 1}}})

    new_material = {
        "name": material.get("name"),
        "pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0},
            "metallicRoughnessTexture": {"index": 1},
        },
        "normalTexture": {"index": 2},
        "emissiveFactor": material["emissiveFactor"],
        "emissiveTexture": {"index": 3},
    }
    result = {
        "asset": {"version": "2.0", "generator": "lanterna tools/site_model.py", "copyright": "Khronos sample model Lantern, CC0"},
        "extensionsUsed": ["EXT_texture_webp"],
        "extensionsRequired": ["EXT_texture_webp"],
        "scene": document["scene"],
        "scenes": document["scenes"],
        "nodes": document["nodes"],
        "meshes": meshes,
        "materials": [new_material],
        "textures": textures,
        "images": images,
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": len(out) + (-len(out) % 4)}],
    }
    data = write_glb(result, bytes(out))
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(data)
    print(f"{target}: {len(data) / 1024:.0f} KB (binary chunk {len(out) / 1024:.0f} KB, textures included)")


def make_poster(source: Path, target: Path, width: int) -> None:
    image = Image.open(source).convert("RGB")
    height = round(image.height * width / image.width)
    if abs(image.height / image.width - 1) < 0.01:  # a screenshot a pixel off square is square
        height = width
    image = image.resize((width, height), Image.LANCZOS)
    target.parent.mkdir(parents=True, exist_ok=True)
    image.save(target, "WEBP", quality=82, method=6)
    print(f"{target}: {width}x{height}, {target.stat().st_size / 1024:.1f} KB")


def main(argv: list[str]) -> int:
    if len(argv) == 4 and argv[1] == "glb":
        make_glb(Path(argv[2]), Path(argv[3]))
        return 0
    if len(argv) in (4, 5) and argv[1] == "poster":
        make_poster(Path(argv[2]), Path(argv[3]), int(argv[4]) if len(argv) == 5 else 1280)
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
