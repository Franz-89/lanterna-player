#!/usr/bin/env bash
# Generates the synthetic test videos in samples/ (git-ignored) with ffmpeg.
# Needs an ffmpeg build with libx264 and libx265. Works in Git Bash, macOS and Linux.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/samples"
mkdir -p "$out"
cd "$out"

cat > subs.ass <<'EOF'
[Script Info]
ScriptType: v4.00+
PlayResX: 1920
PlayResY: 1080

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,64,&H00FFFFFF,&H000000FF,&H00000000,&H64000000,0,0,0,0,100,100,0,0,1,3,1,2,40,40,60,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:01.00,0:00:05.00,Default,,0,0,0,,Lanterna - sottotitolo di prova
Dialogue: 0,0:00:06.00,0:00:10.00,Default,,0,0,0,,{\i1}Corsivo{\i0} e {\c&H00FFFF&}colore{\c}
EOF

q=(-hide_banner -loglevel error -y)

# H.264 1080p, 30 s, with audio.
ffmpeg "${q[@]}" -f lavfi -i testsrc2=size=1920x1080:rate=30 -f lavfi -i sine=frequency=440 -t 30 \
  -c:v libx264 -pix_fmt yuv420p -c:a aac h264-1080p.mp4

# HEVC 10-bit HDR10 4K, 15 s, no audio.
ffmpeg "${q[@]}" -f lavfi -i testsrc2=size=3840x2160:rate=24 -t 15 -c:v libx265 -pix_fmt yuv420p10le \
  -x265-params "colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1):max-cll=1000,400:log-level=error" \
  -tag:v hvc1 hevc10-hdr10-2160p.mp4

# MKV 720p, 20 s, two audio tracks (ita, eng) and an Italian ASS subtitle without the default flag.
ffmpeg "${q[@]}" -f lavfi -i testsrc2=size=1280x720:rate=25 -f lavfi -i sine=frequency=440 -f lavfi -i sine=frequency=880 \
  -i subs.ass -t 20 -map 0:v -map 1:a -map 2:a -map 3:s -c:v libx264 -pix_fmt yuv420p -c:a aac -c:s ass \
  -metadata:s:a:0 language=ita -metadata:s:a:0 title="Italiano" \
  -metadata:s:a:1 language=eng -metadata:s:a:1 title="English" \
  -metadata:s:s:0 language=ita multi-audio-subs.mkv

# Damaged file: the first 1.5 MB of the H.264 sample.
head -c 1500000 h264-1080p.mp4 > truncated.mp4

ls -la "$out"
