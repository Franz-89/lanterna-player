#!/usr/bin/env python3
"""Generate timed subtitles over the libfvad speech fixture shipped with webrtc-vad."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import wave


RATE = 16000
ROOT = Path(__file__).resolve().parents[1]
# Silence before each cue, then start and duration within the upstream 5.4-second WAV.
CLIPS = [
    (1.3, 0.3, 1.4), (2.1, 2.2, 1.7), (0.9, 0.6, 1.1), (3.4, 2.1, 2.4),
    (1.7, 0.2, 1.8), (2.9, 3.2, 1.4), (0.8, 0.9, 1.0), (2.3, 2.3, 2.0),
    (1.1, 0.3, 1.3), (3.0, 2.0, 2.6), (1.5, 0.7, 1.5), (2.6, 2.2, 2.2),
]


def voice_sample():
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--offline", "--locked", "--format-version", "1",
        "--manifest-path", str(ROOT / "windows/Cargo.toml"),
        "--filter-platform", "x86_64-pc-windows-msvc",
    ]))
    for package in metadata["packages"]:
        if package["name"] == "webrtc-vad":
            source = Path(package["manifest_path"]).parent
            return source / "resources/libfvad/tests/data/audio_tiny16.wav"
    raise SystemExit("Could not locate the libfvad speech sample in the lockfile.")


def timestamp(samples):
    seconds, millis = divmod(round(samples * 1000 / RATE), 1000)
    minutes, seconds = divmod(seconds, 60)
    return f"00:{minutes:02}:{seconds:02},{millis:03}"


def generate(ffmpeg):
    samples = ROOT / "samples"
    samples.mkdir(exist_ok=True)
    cues = []
    with tempfile.TemporaryDirectory(dir=samples) as work, wave.open(str(voice_sample()), "rb") as voice:
        if (voice.getnchannels(), voice.getsampwidth(), voice.getframerate()) != (1, 2, RATE):
            raise SystemExit("Expected the libfvad 16 kHz mono PCM fixture.")
        audio = Path(work) / "speech.wav"
        frame = Path(work) / "black.ppm"
        video = Path(work) / "subtitle-sync.mov"
        frame.write_bytes(b"P6\n320 180\n255\n" + bytes(320 * 180 * 3))
        with wave.open(str(audio), "wb") as out:
            out.setparams((1, 2, RATE, 0, "NONE", "not compressed"))
            for index, (gap, offset, duration) in enumerate(CLIPS, 1):
                voice.setpos(round(offset * RATE))
                pcm = voice.readframes(round(duration * RATE))
                out.writeframes(b"\0\0" * round(gap * RATE))
                start = out.tell()
                out.writeframes(pcm)
                cues.append((index, start, out.tell()))
            out.writeframes(b"\0\0" * (4 * RATE))
            duration = out.tell() / RATE
        subprocess.run([
            ffmpeg, "-nostdin", "-v", "error", "-y", "-loop", "1",
            "-framerate", "10", "-i", frame, "-i", audio, "-t", f"{duration:.6f}",
            "-fflags", "+bitexact", "-c:v", "mjpeg", "-threads:v", "1", "-c:a", "pcm_s16le", video,
        ], check=True)
        video.replace(samples / video.name)
    for name, shift in (("subtitle-sync.srt", 0), ("speech-late.srt", 2 * RATE)):
        text = "\n".join(
            f"{i}\n{timestamp(a + shift)} --> {timestamp(b + shift)}\nSpeech clip {i}\n"
            for i, a, b in cues
        )
        (samples / name).write_text(text, encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ffmpeg", default=str(ROOT / "vendor/libmpv/ffmpeg.exe"))
    args = parser.parse_args()
    ffmpeg = shutil.which(args.ffmpeg)
    if ffmpeg is None:
        parser.error(f"{args.ffmpeg} was not found. Pass --ffmpeg with its path.")
    generate(str(Path(ffmpeg).resolve()))
