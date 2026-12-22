#!/usr/bin/env python3
"""Builds a synthetic GoPro MAX style `.360` file from an equirectangular test video.

The picture is converted into the two 4096x1344 equi-angular cubemap strips a MAX writes (layout in
core/src/video360/gopro.rs: strip 1 = left, front, right; strip 2 = down, back, up turned a quarter;
outer faces are two halves that repeat 64 pixels around the stitch line, the centre face has a
16 pixel margin). The two strips become two HEVC video tracks named like GoPro's encoder, next to an AAC
stereo track and a four-channel PCM track standing for the ambisonic one. The equirectangular
picture's centre is the front face.

Needs numpy and an ffmpeg with libx265 and libx264. Usage:
    make-max-sample.py INPUT.mp4 OUTPUT.360 [--start S] [--seconds N] [--fps R]
"""
import argparse
import math
import os
import subprocess
import sys
import tempfile

import numpy as np

W, H = 4096, 1344
CORE = H - 32
HALF = CORE / 2
OVERLAP = 64
MARGIN = 16
OUTER = CORE + OVERLAP
CENTRE = CORE + 2 * MARGIN

# (axis out of the face, right, up) in the 360 view's frame: x right, y up, z forward.
FRAMES = {
    "left": ((-1, 0, 0), (0, 0, 1), (0, 1, 0)),
    "front": ((0, 0, 1), (1, 0, 0), (0, 1, 0)),
    "right": ((1, 0, 0), (0, 0, -1), (0, 1, 0)),
    "down": ((0, -1, 0), (0, 0, -1), (1, 0, 0)),
    "back": ((0, 0, -1), (0, 1, 0), (1, 0, 0)),
    "up": ((0, 1, 0), (0, 0, 1), (1, 0, 0)),
}
STRIPS = [
    [("left", 0, OUTER, True), ("front", OUTER, CENTRE, False), ("right", OUTER + CENTRE, OUTER, True)],
    [("down", 0, OUTER, True), ("back", OUTER, CENTRE, False), ("up", OUTER + CENTRE, OUTER, True)],
]


def strip_directions(strip):
    """Unit direction (H, W, 3) read at every pixel of a strip."""
    cols = np.arange(W, dtype=np.float64) + 0.5
    rows = np.arange(H, dtype=np.float64) + 0.5
    out = np.zeros((H, W, 3))
    q = (H / 2 - rows) / HALF
    for name, x0, w, seam in STRIPS[strip]:
        a, r, u = (np.array(v, dtype=np.float64) for v in FRAMES[name])
        c = cols[x0:x0 + w] - x0
        if seam:
            along = np.where(c < w / 2, c, c - OVERLAP)
        else:
            along = c - w / 2 + HALF
        p = (along - HALF) / HALF
        tp = np.tan(p * math.pi / 4)[None, :, None]
        tq = np.tan(q * math.pi / 4)[:, None, None]
        d = a[None, None, :] + tp * r[None, None, :] + tq * u[None, None, :]
        out[:, x0:x0 + w, :] = d / np.linalg.norm(d, axis=2, keepdims=True)
    return out


def sampler(d, src_w, src_h):
    """Bilinear lookup tables into an equirectangular picture whose centre is +z."""
    lon = np.arctan2(d[..., 0], d[..., 2])
    lat = np.arcsin(np.clip(d[..., 1], -1, 1))
    x = (0.5 + lon / (2 * math.pi)) * src_w - 0.5
    y = (0.5 - lat / math.pi) * src_h - 0.5
    x0 = np.floor(x).astype(np.int64)
    y0 = np.floor(y).astype(np.int64)
    fx = (x - x0).astype(np.float32)[..., None]
    fy = (y - y0).astype(np.float32)[..., None]
    return (x0 % src_w, np.clip(y0, 0, src_h - 1), (x0 + 1) % src_w, np.clip(y0 + 1, 0, src_h - 1), fx, fy)


def lookup(frame, s):
    x0, y0, x1, y1, fx, fy = s
    top = frame[y0, x0] * (1 - fx) + frame[y0, x1] * fx
    bot = frame[y1, x0] * (1 - fx) + frame[y1, x1] * fx
    return np.clip(top * (1 - fy) + bot * fy + 0.5, 0, 255).astype(np.uint8)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("input")
    ap.add_argument("output")
    ap.add_argument("--start", type=float, default=0.0)
    ap.add_argument("--seconds", type=float, default=2.0)
    ap.add_argument("--fps", type=int, default=10)
    ap.add_argument("--ffmpeg", default="ffmpeg")
    args = ap.parse_args()
    ff = [args.ffmpeg, "-hide_banner", "-loglevel", "error", "-y"]

    probe = subprocess.run([args.ffmpeg, "-hide_banner", "-i", args.input], capture_output=True, text=True)
    size = None
    for line in probe.stderr.splitlines():
        if "Video:" in line:
            for tok in line.replace(",", " ").split():
                if "x" in tok and tok.split("x")[0].isdigit() and tok.split("x")[1].isdigit():
                    size = tuple(int(v) for v in tok.split("x"))
                    break
            break
    if not size:
        sys.exit("cannot read the size of the input")
    src_w, src_h = size

    tables = [sampler(strip_directions(i), src_w, src_h) for i in range(2)]
    reader = subprocess.Popen(
        ff + ["-ss", str(args.start), "-t", str(args.seconds), "-i", args.input, "-vf", f"fps={args.fps}",
              "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
        stdout=subprocess.PIPE)
    with tempfile.TemporaryDirectory() as tmp:
        parts = [os.path.join(tmp, f"strip{i}.mp4") for i in range(2)]
        writers = [
            subprocess.Popen(
                ff + ["-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-r", str(args.fps), "-i", "-",
                      "-c:v", "libx265", "-preset", "ultrafast", "-crf", "24", "-pix_fmt", "yuv420p",
                      "-tag:v", "hvc1", "-x265-params", "log-level=error:keyint=10", p],
                stdin=subprocess.PIPE)
            for p in parts
        ]
        frame_bytes = src_w * src_h * 3
        frames = 0
        while True:
            raw = reader.stdout.read(frame_bytes)
            if len(raw) < frame_bytes:
                break
            frame = np.frombuffer(raw, np.uint8).reshape(src_h, src_w, 3).astype(np.float32)
            for t, w in zip(tables, writers):
                w.stdin.write(lookup(frame, t).tobytes())
            frames += 1
        for w in writers:
            w.stdin.close()
            w.wait()
        reader.wait()
        if frames == 0:
            sys.exit("no frames read")
        secs = frames / args.fps
        audio = ["-f", "lavfi", "-t", f"{secs}", "-i", "sine=frequency=440:sample_rate=48000,aformat=channel_layouts=stereo"]
        ambi = ["-f", "lavfi", "-t", f"{secs}", "-i", "sine=frequency=220:sample_rate=48000,aformat=channel_layouts=quad"]
        subprocess.run(
            ff + ["-i", parts[0], "-i", parts[1]] + audio + ambi +
            ["-map", "0:v", "-map", "1:v", "-map", "2:a", "-map", "3:a",
             "-c:v", "copy", "-c:a:0", "aac", "-b:a:0", "96k", "-c:a:1", "pcm_s32le",
             "-metadata:s:v:0", "handler_name=GoPro H.265", "-metadata:s:v:1", "handler_name=GoPro H.265",
             "-metadata:s:a:0", "handler_name=GoPro AAC", "-metadata:s:a:1", "handler_name=GoPro AMB",
             "-f", "mp4", args.output],
            check=True)


if __name__ == "__main__":
    main()
