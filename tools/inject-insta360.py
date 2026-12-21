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
    return bytes_field(number, value.encode("ascii"))


def bytes_field(number: int, data: bytes) -> bytes:
    return varint(number << 3 | 2) + varint(len(data)) + data


def varint_field(number: int, value: int) -> bytes:
    return varint(number << 3 | 0) + varint(value)


def build_file_group(
    kind: int | None, index: int | None, identify: str | None
) -> bytes:
    msg = b""
    if kind is not None:
        msg += varint_field(1, kind)
    if index is not None:
        msg += varint_field(2, index)
    if identify is not None:
        msg += string_field(3, identify)
    return msg


def build_trailer(
    model: str,
    calibration: str,
    version: int,
    *,
    offset_v3: str | None = None,
    file_group_type: int | None = None,
    file_group_index: int | None = None,
    file_group_identify: str | None = None,
    fov_type: int | None = None,
    focus_sensor: int | None = None,
    expect_output_type: int | None = None,
) -> bytes:
    meta = (
        string_field(1, "SYNTH0000001")
        + string_field(2, model)
        + string_field(3, "v0.0.0-synthetic")
        + string_field(5, calibration)
    )
    group = build_file_group(
        file_group_type, file_group_index, file_group_identify
    )
    if group:
        meta += bytes_field(26, group)
    if fov_type is not None:
        meta += varint_field(47, fov_type)
    if offset_v3 is not None:
        meta += string_field(54, offset_v3)
    if focus_sensor is not None:
        meta += varint_field(57, focus_sensor)
    if expect_output_type is not None:
        meta += varint_field(58, expect_output_type)
    record = meta + struct.pack("<BBI", 1, 1, len(meta))
    length = len(record) + 72
    footer = bytes(32) + struct.pack("<II", length, version) + MAGIC
    return record + footer


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", default="Insta360 Synthetic")
    ap.add_argument("--calibration", required=True)
    ap.add_argument("--version", type=int, default=3)
    ap.add_argument("--offset-v3", default=None)
    ap.add_argument("--file-group-type", type=int, default=None)
    ap.add_argument("--file-group-index", type=int, default=None)
    ap.add_argument("--file-group-identify", default=None)
    ap.add_argument("--fov-type", type=int, default=None)
    ap.add_argument("--focus-sensor", type=int, default=None)
    ap.add_argument("--expect-output-type", type=int, default=None)
    ap.add_argument("input")
    ap.add_argument("output")
    args = ap.parse_args()
    shutil.copyfile(args.input, args.output)
    with open(args.output, "ab") as f:
        f.write(
            build_trailer(
                args.model,
                args.calibration,
                args.version,
                offset_v3=args.offset_v3,
                file_group_type=args.file_group_type,
                file_group_index=args.file_group_index,
                file_group_identify=args.file_group_identify,
                fov_type=args.fov_type,
                focus_sensor=args.focus_sensor,
                expect_output_type=args.expect_output_type,
            )
        )


if __name__ == "__main__":
    main()
