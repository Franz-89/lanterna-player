#!/usr/bin/env python3
"""Adds spherical-video metadata to an MP4/MOV file, in place or to a new file.

ffmpeg's command line cannot attach spherical side data to a stream, so the test samples get
their metadata here. Dependency-free (standard library only).

  inject-spherical.py IN.mp4 OUT.mp4 [--v1] [--projection equirectangular|cubemap]
                      [--stereo mono|top-bottom|left-right] [--yaw D] [--pitch D] [--roll D]

Default is Spherical Video V2 (`st3d` + `sv3d`/`svhd`/`proj`/`prhd`/`equi|cbmp`) appended to the
video sample entry. `--v1` writes the Google V1 XMP `uuid` box in the video `trak` instead, where
yaw becomes InitialViewHeadingDegrees. If `moov` comes before `mdat`, the chunk offsets
(`stco`/`co64`) are shifted by the added size.
"""
import argparse
import struct
import sys

CONTAINERS = {b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"}
V1_UUID = bytes.fromhex("ffcc8263f8554a938814587a02521fdd")


def box(kind: bytes, payload: bytes) -> bytes:
    return struct.pack(">I", 8 + len(payload)) + kind + payload


def full_box(kind: bytes, payload: bytes, version: int = 0, flags: int = 0) -> bytes:
    return box(kind, struct.pack(">I", (version << 24) | flags) + payload)


def fixed16(deg: float) -> bytes:
    return struct.pack(">i", int(round(deg * 65536)))


def build_v2(args) -> bytes:
    stereo = {"mono": 0, "top-bottom": 1, "left-right": 2}[args.stereo]
    st3d = full_box(b"st3d", bytes([stereo]))
    svhd = full_box(b"svhd", b"lanterna-make-samples\x00")
    prhd = full_box(b"prhd", fixed16(args.yaw) + fixed16(args.pitch) + fixed16(args.roll))
    if args.projection == "equirectangular":
        proj_box = full_box(b"equi", struct.pack(">IIII", 0, 0, 0, 0))
    else:
        proj_box = full_box(b"cbmp", struct.pack(">II", 0, 0))
    sv3d = box(b"sv3d", svhd + box(b"proj", prhd + proj_box))
    return st3d + sv3d


def build_v1(args) -> bytes:
    stereo = {"mono": None, "top-bottom": "top-bottom", "left-right": "left-right"}[args.stereo]
    parts = [
        '<?xml version="1.0"?>',
        '<rdf:SphericalVideo xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" '
        'xmlns:GSpherical="http://ns.google.com/videos/1.0/spherical/">',
        "<GSpherical:Spherical>true</GSpherical:Spherical>",
        "<GSpherical:Stitched>true</GSpherical:Stitched>",
        "<GSpherical:StitchingSoftware>lanterna-make-samples</GSpherical:StitchingSoftware>",
        "<GSpherical:ProjectionType>equirectangular</GSpherical:ProjectionType>",
    ]
    if stereo:
        parts.append(f"<GSpherical:StereoMode>{stereo}</GSpherical:StereoMode>")
    parts.append(f"<GSpherical:InitialViewHeadingDegrees>{int(args.yaw)}</GSpherical:InitialViewHeadingDegrees>")
    parts.append(f"<GSpherical:InitialViewPitchDegrees>{int(args.pitch)}</GSpherical:InitialViewPitchDegrees>")
    parts.append(f"<GSpherical:InitialViewRollDegrees>{int(args.roll)}</GSpherical:InitialViewRollDegrees>")
    parts.append("</rdf:SphericalVideo>")
    return box(b"uuid", V1_UUID + "".join(parts).encode())


def parse(data: bytes, start: int, end: int):
    """Yields (offset, size, type) of the boxes in data[start:end]."""
    pos = start
    while pos + 8 <= end:
        size, kind = struct.unpack_from(">I4s", data, pos)
        hdr = 8
        if size == 1:
            size = struct.unpack_from(">Q", data, pos + 8)[0]
            hdr = 16
        elif size == 0:
            size = end - pos
        if size < hdr or pos + size > end:
            raise ValueError(f"bad box {kind!r} at {pos}")
        yield pos, size, kind, hdr
        pos += size


def find_video_path(data: bytes):
    """Returns [(offset, size, hdr)] boxes from moov down to the first video sample entry."""
    for moov in parse(data, 0, len(data)):
        if moov[2] != b"moov":
            continue
        for trak in parse(data, moov[0] + moov[3], moov[0] + moov[1]):
            if trak[2] != b"trak":
                continue
            chain = [moov, trak]
            ok = True
            for name in (b"mdia", b"minf", b"stbl", b"stsd"):
                nxt = next((b for b in parse(data, chain[-1][0] + chain[-1][3], chain[-1][0] + chain[-1][1]) if b[2] == name), None)
                if nxt is None:
                    ok = False
                    break
                chain.append(nxt)
            if not ok:
                continue
            stsd = chain[-1]
            # stsd: full box header (4) + entry count (4), then the entries.
            entries = list(parse(data, stsd[0] + stsd[3] + 8, stsd[0] + stsd[1]))
            if entries and entries[0][2] in (b"avc1", b"avc3", b"hvc1", b"hev1", b"vp09", b"av01", b"mp4v", b"apch", b"apcn"):
                return chain, entries[0]
    raise SystemExit("no video track found")


def patch_offsets(data: bytearray, moov, delta: int):
    def walk(start, end):
        for off, size, kind, hdr in parse(bytes(data), start, end):
            if kind in CONTAINERS:
                walk(off + hdr, off + size)
            elif kind == b"stco":
                n = struct.unpack_from(">I", data, off + hdr + 4)[0]
                for i in range(n):
                    p = off + hdr + 8 + 4 * i
                    struct.pack_into(">I", data, p, struct.unpack_from(">I", data, p)[0] + delta)
            elif kind == b"co64":
                n = struct.unpack_from(">I", data, off + hdr + 4)[0]
                for i in range(n):
                    p = off + hdr + 8 + 8 * i
                    struct.pack_into(">Q", data, p, struct.unpack_from(">Q", data, p)[0] + delta)

    walk(moov[0] + moov[3], moov[0] + moov[1])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("input")
    ap.add_argument("output")
    ap.add_argument("--v1", action="store_true")
    ap.add_argument("--projection", default="equirectangular", choices=["equirectangular", "cubemap"])
    ap.add_argument("--stereo", default="mono", choices=["mono", "top-bottom", "left-right"])
    ap.add_argument("--yaw", type=float, default=0.0)
    ap.add_argument("--pitch", type=float, default=0.0)
    ap.add_argument("--roll", type=float, default=0.0)
    args = ap.parse_args()

    data = bytearray(open(args.input, "rb").read())
    chain, entry = find_video_path(bytes(data))
    moov, trak = chain[0], chain[1]
    mdat = next((b for b in parse(bytes(data), 0, len(data)) if b[2] == b"mdat"), None)

    if args.v1:
        extra = build_v1(args)
        insert_at = trak[0] + trak[1]  # end of trak
        grow = [moov, trak]
    else:
        extra = build_v2(args)
        insert_at = entry[0] + entry[1]  # end of the sample entry
        grow = chain + [entry]

    # Grow the size fields from the inside out (offsets before insert_at do not move).
    for off, size, kind, hdr in grow:
        if hdr != 8:
            raise SystemExit("64-bit box sizes are not supported by this tool")
        struct.pack_into(">I", data, off, size + len(extra))
    data[insert_at:insert_at] = extra
    if mdat is not None and moov[0] < mdat[0]:
        patch_offsets(data, (moov[0], moov[1] + len(extra), moov[2], moov[3]), len(extra))
    open(args.output, "wb").write(data)


if __name__ == "__main__":
    sys.exit(main())
