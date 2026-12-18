#!/usr/bin/env python3
"""Appends an Insta360-style trailer to an MP4 file (a synthetic .insv for the test samples).

  inject-insta360.py [--model NAME] [--calibration STRING] [--version N] IN.mp4 OUT.insv

The input is copied and never modified. The trailer is what the cameras write after the MP4 data:
records `[data][format u8][id u8][size u32 LE]` (descriptor after the data), then a 72-byte footer
`[32 bytes padding][trailer length u32 LE][version u32 LE][32 ASCII magic]`. The only record written
is the metadata record (id 1, format 1 = protobuf) with string fields 1 serial, 2 model, 3 firmware
and 5 calibration. Dependency-free (standard library only).
"""
import argparse
import shutil
import struct

MAGIC = b"8db42d694ccc418790edff439fe026bf"


def varint(n: int) -> bytes:
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def string_field(number: int, value: str) -> bytes:
    data = value.encode("ascii")
    return varint(number << 3 | 2) + varint(len(data)) + data


def build_trailer(model: str, calibration: str, version: int) -> bytes:
    meta = (
        string_field(1, "SYNTH0000001")
        + string_field(2, model)
        + string_field(3, "v0.0.0-synthetic")
        + string_field(5, calibration)
    )
    record = meta + struct.pack("<BBI", 1, 1, len(meta))
    length = len(record) + 72
    footer = bytes(32) + struct.pack("<II", length, version) + MAGIC
    return record + footer


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", default="Insta360 Synthetic")
    ap.add_argument("--calibration", required=True)
    ap.add_argument("--version", type=int, default=3)
    ap.add_argument("input")
    ap.add_argument("output")
    args = ap.parse_args()
    shutil.copyfile(args.input, args.output)
    with open(args.output, "ab") as f:
        f.write(build_trailer(args.model, args.calibration, args.version))


if __name__ == "__main__":
    main()
