#!/usr/bin/env bash
# Generates the synthetic test media in samples/ (git-ignored) with ffmpeg.
# Needs an ffmpeg build with libx264, libx265, libmp3lame and libopus. Works in Git Bash, macOS and Linux.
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

# Interlaced TV-style sample, MPEG-2, interlaced (the interlace filter makes it top field first).
ffmpeg "${q[@]}" -f lavfi -i testsrc2=size=480x272:rate=50 -vf interlace -t 4 \
  -c:v mpeg2video -flags +ilme+ildct mpeg2-interlaced.ts

# HEVC 10-bit HDR10 4K, 15 s, no audio.
ffmpeg "${q[@]}" -f lavfi -i testsrc2=size=3840x2160:rate=24 -t 15 -c:v libx265 -pix_fmt yuv420p10le \
  -x265-params "colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1):max-cll=1000,400:log-level=error" \
  -tag:v hvc1 hevc10-hdr10-2160p.mp4

# HEVC 10-bit with wide (BT.2020) primaries and the ordinary BT.709 curve, as some cameras tag log footage.
ffmpeg "${q[@]}" -f lavfi -i smptebars=size=640x360:rate=25 -t 6 -c:v libx265 -pix_fmt yuv420p10le \
  -x265-params "log-level=error:colorprim=bt2020:transfer=bt709:colormatrix=bt2020nc" \
  -tag:v hvc1 wide-gamut-bt709.mp4

# MKV 720p, 20 s, two audio tracks (ita, eng) and an Italian ASS subtitle without the default flag.
ffmpeg "${q[@]}" -f lavfi -i testsrc2=size=1280x720:rate=25 -f lavfi -i sine=frequency=440 -f lavfi -i sine=frequency=880 \
  -i subs.ass -t 20 -map 0:v -map 1:a -map 2:a -map 3:s -c:v libx264 -pix_fmt yuv420p -c:a aac -c:s ass \
  -metadata:s:a:0 language=ita -metadata:s:a:0 title="Italiano" \
  -metadata:s:a:1 language=eng -metadata:s:a:1 title="English" \
  -metadata:s:s:0 language=ita multi-audio-subs.mkv

# Portrait phone clip: 1080p frames with a 90 degree display-rotation tag (stream copy, so the picture itself is not rotated).
ffmpeg "${q[@]}" -display_rotation 90 -i h264-1080p.mp4 -t 5 -c copy rotated-90.mp4

# Damaged file: the first 1.5 MB of the H.264 sample.
head -c 1500000 h264-1080p.mp4 > truncated.mp4

# --- Audio samples ------------------------------------------------------------------------------
mkdir -p audio/flac-folder
ffmpeg "${q[@]}" -f lavfi -i testsrc=size=300x300:rate=1 -frames:v 1 -c:v mjpeg -update 1 audio/flac-folder/cover.jpg
ffmpeg "${q[@]}" -f lavfi -i sine=frequency=440:duration=5 -i audio/flac-folder/cover.jpg \
  -map 0:a -map 1:v -c:a libmp3lame -c:v copy -disposition:v attached_pic -id3v2_version 3 \
  -metadata title="Test Tone" -metadata artist=Lanterna -metadata album=Samples audio/cover-embedded.mp3
ffmpeg "${q[@]}" -f lavfi -i sine=frequency=660:duration=5 -c:a flac audio/flac-folder/track.flac
ffmpeg "${q[@]}" -f lavfi -i sine=frequency=880:duration=5 -c:a libopus audio/no-cover.opus
ffmpeg "${q[@]}" -f lavfi -i anullsrc=r=24000:cl=mono -t 1500 -c:a aac -b:a 24k -f mp4 audio/audiobook.m4b

# --- 360-degree samples -------------------------------------------------------------------------
# A labelled cube (N, E, S, W, UP, DOWN faces with grid and timecode) becomes an equirectangular
# 3840x1920 video through ffmpeg's v360 (used only here, to build the test pattern; the player never
# uses it). N is the centre of the picture, E a quarter turn to its right, S the left/right seam.
# ffmpeg's command line cannot write spherical metadata, so tools/inject-spherical.py adds it to the
# MP4 files; the MKV is remuxed from the MP4 and ffmpeg writes its Projection/StereoMode elements.
case "$(uname -s)" in
  Darwin) font=/System/Library/Fonts/Supplemental/Arial.ttf ;;
  MINGW*|MSYS*|CYGWIN*) font='C\:/Windows/Fonts/arial.ttf' ;;
  *) font=/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf ;;
esac
py=python3
"$py" -c "" 2>/dev/null || py=python

face() { # colour label -> a labelled 1280x1280 cube face
  echo "color=c=$1:s=1280x1280:r=24:d=10,drawgrid=w=160:h=160:t=3:c=white@0.5,drawtext=fontfile='$font':text='$2':fontsize=450:fontcolor=white:borderw=10:bordercolor=black:x=(w-tw)/2:y=(h-th)/2-60,drawtext=fontfile='$font':text='%{pts\:hms}':fontsize=70:fontcolor=white:borderw=4:bordercolor=black:x=(w-tw)/2:y=h-170"
}
enc360=(-c:v libx264 -preset veryfast -crf 24 -g 24 -pix_fmt yuv420p)

# c3x2 face order: right, left, up, down, front, back.
ffmpeg "${q[@]}" \
  -f lavfi -i "$(face 0x2e7d32 E)" -f lavfi -i "$(face 0xf9a825 W)" -f lavfi -i "$(face 0x6a1b9a UP)" \
  -f lavfi -i "$(face 0x455a64 DOWN)" -f lavfi -i "$(face 0xc62828 N)" -f lavfi -i "$(face 0x1565c0 S)" \
  -filter_complex "[0][1][2]hstack=3[t];[3][4][5]hstack=3[b];[t][b]vstack,v360=input=c3x2:output=e:w=3840:h=1920:interp=lanczos,format=yuv420p[v]" \
  -map "[v]" "${enc360[@]}" 360-equirect-nometa.mp4

# Spherical V2 (sv3d/st3d), mono; the same file as Matroska (Projection + StereoMode); Google V1 (XMP)
# with an initial heading of 90 degrees.
"$py" "$root/tools/inject-spherical.py" 360-equirect-nometa.mp4 360-equirect-mono.mp4
ffmpeg "${q[@]}" -i 360-equirect-mono.mp4 -c copy 360-equirect-mono.mkv
"$py" "$root/tools/inject-spherical.py" --v1 --yaw 90 360-equirect-nometa.mp4 360-equirect-v1.mp4
# The same with a silent audio track: render API mode loads a file without a renderer only when it has audio.
ffmpeg "${q[@]}" -i 360-equirect-nometa.mp4 -f lavfi -i anullsrc=r=48000:cl=stereo -shortest -c:v copy -c:a aac 360-audio-raw.mp4
"$py" "$root/tools/inject-spherical.py" 360-audio-raw.mp4 360-equirect-mono-audio.mp4
rm -f 360-audio-raw.mp4

# Top-bottom stereo, 2560x2560: the top half is the pattern, the bottom half the same pattern
# negated, so a viewer showing the wrong eye is obvious.
ffmpeg "${q[@]}" -i 360-equirect-nometa.mp4 \
  -filter_complex "[0]scale=2560:1280,split[a][b];[b]negate[n];[a][n]vstack[v]" -map "[v]" "${enc360[@]}" 360-stereo-tb-raw.mp4
"$py" "$root/tools/inject-spherical.py" --stereo top-bottom 360-stereo-tb-raw.mp4 360-equirect-stereo-tb.mp4
rm -f 360-stereo-tb-raw.mp4


# --- Synthetic Insta360 .insv samples -------------------------------------------------------------
# Known geometry, so the projection can be checked exactly. Both lenses are 960x960 equirectangular ->
# fisheye views of 360-equirect-nometa.mp4 (v360 fisheye, h_fov = v_fov = 200 degrees):
#   lens A (0): yaw 0, looks at the cube face N (the centre of the equirectangular picture);
#   lens B (1): yaw 180, looks at the face S.
# Each lens circle has its centre at the middle of its 960x960 image and a radius of 480 px (the circle
# touches the image edges; 200 degrees across the diameter). Calibration in the real cameras' conventions
# (see DualFisheye::from_calibration): per lens radius_cx_cy_a1_a2_a3, sensor space eqH = 960, lens 1
# offset by +960 in x; the radius is the image of the ray 95 degrees off the axis (480 * 95 / 100 = 456)
# and a3 = 90 means upright circles, as on the X3/X5:
INSV_CALIB='2_456.000_480.000_480.000_0.000_0.000_90.000_456.000_1440.000_480.000_0.000_0.000_90.000_1920_960_960'
INSV_OFFSET_V3='2_1.700000_730.000_730.000_480.000_480.000_0.000_0.000_180.000_0.000000_0.000000_0.000000_0.20000000_-0.15000000_-0.90000000_-0.00020000_-0.00005000_1920_960_41_1.700000_730.000_730.000_1440.000_480.000_0.000_0.000_0.000_0.000000_0.000000_0.000000_0.21000000_-0.16000000_-0.85000000_0.00030000_0.00006000_1920_960_41'
# Files in samples/insta360 (all 3 s, 25 fps, H.264):
#   VID_20990101_000000_00_001.insv  lens A, 960x960, AAC audio, trailer        (pair, primary)
#   VID_20990101_000000_10_001.insv  lens B, 960x960, no audio, NO trailer      (pair, twin)
#   VID_20990101_000001_00_002.insv  lens A track then lens B track, audio, trailer (single file, two tracks)
#   LRV_20990101_000000_11_001.insv  lens A (left half) and lens B (right half) in one 1920x960 frame, trailer
#   VID_20990101_000002_00_003.insv  copy of the first file; its _10_ twin is deliberately missing
#   CAM_20990101000000_0001_D.OSV    DJI Osmo 360 style: the two-track file with NO Insta360 trailer
mkdir -p insta360
# Outside the lens circle the picture is black (limited-range luma 16, neutral chroma), as on a real camera.
outside='gt(hypot(X-W/2+0.5,Y-H/2+0.5),W/2)'
mask="geq=lum='if($outside,16,lum(X,Y))':cb='if($outside,128,cb(X,Y))':cr='if($outside,128,cr(X,Y))'"
fish() { # yaw -> 960x960 fisheye view of the pattern, corners masked
  echo "[0:v]v360=input=e:output=fisheye:h_fov=200:v_fov=200:w=960:h=960:yaw=$1,format=yuv420p,$mask"
}
# Byte-identical output on every run: one encoder thread and one filter thread (threaded x264 and
# frame-parallel filters make the bitstream depend on timing), no encoder version strings.
enci=(-threads 1 -filter_threads 1 -filter_complex_threads 1 -fflags +bitexact -flags:v +bitexact -flags:a +bitexact
  -c:v libx264 -preset veryfast -crf 26 -g 25 -r 25 -pix_fmt yuv420p)
src=(-t 3 -i 360-equirect-nometa.mp4)
sine=(-f lavfi -t 3 -i sine=frequency=440)

ffmpeg "${q[@]}" "${src[@]}" "${sine[@]}" -filter_complex "$(fish 0)[v]" -map "[v]" -map 1:a \
  "${enci[@]}" -c:a aac -b:a 48k -shortest insta360/lens-a.mp4
ffmpeg "${q[@]}" "${src[@]}" -filter_complex "$(fish 180)[v]" -map "[v]" "${enci[@]}" -an insta360/lens-b.mp4
ffmpeg "${q[@]}" "${src[@]}" "${sine[@]}" -filter_complex "$(fish 0)[a];$(fish 180)[b]" \
  -map "[a]" -map "[b]" -map 1:a "${enci[@]}" -c:a aac -b:a 48k -shortest insta360/two-tracks.mp4
ffmpeg "${q[@]}" "${src[@]}" "${sine[@]}" -filter_complex "$(fish 0)[a];$(fish 180)[b];[a][b]hstack[v]" \
  -map "[v]" -map 1:a "${enci[@]}" -crf 34 -c:a aac -b:a 24k -shortest insta360/lrv.mp4

inject() { "$py" "$root/tools/inject-insta360.py" --model "Insta360 Synthetic" --calibration "$INSV_CALIB" --offset-v3 "$INSV_OFFSET_V3" --fov-type 3 --focus-sensor 3 --expect-output-type 0 --version 3 "$@"; }
inject --file-group-type 6 --file-group-index 0 --file-group-identify "SYNTHGRP001" insta360/lens-a.mp4 insta360/VID_20990101_000000_00_001.insv
cp insta360/lens-b.mp4 insta360/VID_20990101_000000_10_001.insv
inject --file-group-type 6 --file-group-index 0 insta360/two-tracks.mp4 insta360/VID_20990101_000001_00_002.insv
inject --file-group-type 6 --file-group-index 1 --file-group-identify "SYNTHGRP001" insta360/lrv.mp4 insta360/LRV_20990101_000000_11_001.insv
cp insta360/VID_20990101_000000_00_001.insv insta360/VID_20990101_000002_00_003.insv
cp insta360/two-tracks.mp4 insta360/CAM_20990101000000_0001_D.OSV

# --- Synthetic GoPro MAX .360 samples -------------------------------------------------------------
# The equirectangular test cube above converted into the two 4096x1344 cubemap tracks of a MAX
# (tools/make-max-sample.py: layout in core/src/video360/gopro.rs): N (red) is the front face. Two
# chapters of one recording, 6 s and 4 s at 2 fps, each with an AAC stereo and a four-channel PCM track.
mkdir -p gopro-max
"$py" "$root/tools/make-max-sample.py" 360-equirect-nometa.mp4 gopro-max/GS010001.360 --start 0 --seconds 6 --fps 2
"$py" "$root/tools/make-max-sample.py" 360-equirect-nometa.mp4 gopro-max/GS020001.360 --start 6 --seconds 4 --fps 2

# --- Split camera recordings ------------------------------------------------------------------
# Different GoPro part durations make the boundary and the total independently testable.
mkdir -p split/{gopro,gopro-tagged,dji,insta360}
ffmpeg "${q[@]}" -f lavfi -i testsrc2=size=160x96:rate=25 -t 2 -c:v libx264 -pix_fmt yuv420p split/gopro/GX011234.MP4
ffmpeg "${q[@]}" -f lavfi -i color=blue:size=160x96:rate=25 -t 4 -c:v libx264 -pix_fmt yuv420p split/gopro/gx021234.mp4
ffmpeg "${q[@]}" -i split/gopro/GX011234.MP4 -c copy -metadata 'title=Trail ride' split/gopro-tagged/GX011234.MP4
cp split/gopro/gx021234.mp4 split/gopro-tagged/gx021234.mp4
for part in 001 002; do
  cp insta360/two-tracks.mp4 "split/dji/CAM_20990101000000_0001_D_${part}.OSV"
done
# Real split recordings: the identify field is the camera path of the first part, the index grows
# by 2 per part and the file number by 1; the names carry different times.
split_first=/DCIM/Camera01/VID_20990101_000000_00_001.insv
inject --file-group-type 12 --file-group-index 0 --file-group-identify "$split_first" \
  insta360/lens-a.mp4 split/insta360/VID_20990101_000000_00_001.insv
inject --file-group-type 12 --file-group-index 2 --file-group-identify "$split_first" \
  insta360/lens-a.mp4 split/insta360/VID_20990101_000003_00_002.insv
cp insta360/lens-b.mp4 split/insta360/VID_20990101_000000_10_001.insv
cp insta360/lens-b.mp4 split/insta360/vid_20990101_000003_10_002.INSV

rm -f insta360/lens-a.mp4 insta360/lens-b.mp4 insta360/two-tracks.mp4 insta360/lrv.mp4

# --- Series samples -------------------------------------------------------------------------------
# Three 24 s episodes of a made-up show. Episodes 1 and 10 carry chapters like a release would
# (recap, opening, the episode, ending); episode 2 has none. A plain text sort would put S01E10
# before S01E02.
mkdir -p series
cat > series/chapters.ffmetadata <<'EOF'
;FFMETADATA1
[CHAPTER]
TIMEBASE=1/1000
START=0
END=3000
title=Previously on Lanterna
[CHAPTER]
TIMEBASE=1/1000
START=3000
END=8000
title=Opening
[CHAPTER]
TIMEBASE=1/1000
START=8000
END=18000
title=Part 1
[CHAPTER]
TIMEBASE=1/1000
START=18000
END=24000
title=Ending
EOF
episode_in=(-f lavfi -i testsrc2=size=640x360:rate=25 -f lavfi -i sine=frequency=440)
episode_out=(-t 24 -threads 1 -c:v libx264 -preset veryfast -crf 30 -pix_fmt yuv420p -c:a aac -b:a 48k)
ffmpeg "${q[@]}" "${episode_in[@]}" -i series/chapters.ffmetadata -map 0:v -map 1:a -map_metadata 2 \
  "${episode_out[@]}" "series/Some Show - S01E01 - Pilot.mkv"
ffmpeg "${q[@]}" "${episode_in[@]}" -map 0:v -map 1:a \
  "${episode_out[@]}" "series/Some Show - S01E02 - Second.mkv"
ffmpeg "${q[@]}" "${episode_in[@]}" -i series/chapters.ffmetadata -map 0:v -map 1:a -map_metadata 2 \
  "${episode_out[@]}" "series/Some Show - S01E10 - Tenth.mkv"
rm -f series/chapters.ffmetadata

# --- Intro samples --------------------------------------------------------------------------------
# Three 50 s episodes (tiny picture) that share a 20 s "opening" of stepped synthetic notes, heard
# at 4 s, 12 s and 22 s over a different quiet background each. No chapters: the fingerprint has to
# find the opening. The audio is tagged English.
mkdir -p series-intro
notes() { # notes <seed> <rate-per-second> <level>: six voices of pseudo-random notes
  local e=""
  for v in 1 2 3 4 5 6; do
    e+="+sin(2*PI*(200+2800*abs(mod(sin(floor(t*$2)*($1+$v*7.31))*43758.5453,1)))*t)"
  done
  echo "$3*(0${e})/6"
}
intro_expr="$(notes 12.9898 4 0.9)"
for n in 1 2 3; do
  case $n in 1) at=4000 ;; 2) at=12000 ;; 3) at=22000 ;; esac
  ffmpeg "${q[@]}" -f lavfi -i testsrc2=size=160x90:rate=5 \
    -f lavfi -i "aevalsrc=exprs='$(notes "$((n * 31 + 3)).137" 3 0.05)+0.02*(random(0)-0.5)':s=16000:d=50" \
    -f lavfi -i "aevalsrc=exprs='${intro_expr}':s=16000:d=20" \
    -filter_complex "[2:a]adelay=${at}|${at}[i];[1:a][i]amix=inputs=2:normalize=0:duration=first[a]" \
    -map 0:v -map "[a]" -t 50 -c:v libx264 -preset veryfast -crf 35 -pix_fmt yuv420p -c:a aac -b:a 64k \
    -metadata:s:a:0 language=eng "series-intro/Intro Show - S01E0${n}.mkv"
done

# --- AVCHD and .mod samples -----------------------------------------------------------------------
# 00000 + 00001: one recording the camera cut in two (seamless playlist item); 00002: a recording of
# its own; 00003: an item that starts 2.5 s into its clip (cannot be joined); 00004: in no playlist.
rm -rf avchd
mkdir -p avchd/BDMV/{STREAM,PLAYLIST,CLIPINF}
printf 'INDX0100\0\0\0\0\0\0\0\0' > avchd/BDMV/INDEX.BDM
mts() { # name seconds colour frequency
  ffmpeg "${q[@]}" -f lavfi -i "color=$3:size=160x96:rate=25" -f lavfi -i "sine=frequency=$4" \
    -t "$2" -c:v libx264 -pix_fmt yuv420p -c:a aac -f mpegts "avchd/BDMV/STREAM/$1.MTS"
}
mts 00000 2 green 440
mts 00001 3 blue 660
mts 00002 2 red 880
mts 00003 3 yellow 550
mts 00004 2 white 330
"$py" -c '
import pathlib, struct
START = 63000  # first video timestamp of ffmpeg MPEG-TS output (1.4 s), 45 kHz ticks
def write_mpl(path, items):
    body_items = bytearray()
    for clip, in_t, secs, connection in items:
        out_t = in_t + int(round(secs * 45000))
        body = clip.encode("ascii") + b"M2TS\x00" + bytes([connection]) + b"\x00" + struct.pack(">II", in_t, out_t) + b"\x00" * 12
        body_items += struct.pack(">H", len(body)) + body
    hdr = b"MPLS0100" + struct.pack(">III", 40, 0, 0) + b"\x00" * 20
    pl = struct.pack(">IHHH", 6 + len(body_items), 0, len(items), 0) + body_items
    pathlib.Path(path).write_bytes(hdr + pl)
# connection 1 = new recording, 5 = continues the previous item seamlessly.
write_mpl("avchd/BDMV/PLAYLIST/00000.MPL", [("00000", START, 2.0, 1), ("00001", START, 3.0, 5), ("00002", START, 2.0, 1)])
write_mpl("avchd/BDMV/PLAYLIST/00001.MPL", [("00002", START, 2.0, 1), ("00003", START + 112500, 0.5, 5)])
'

# Camcorder-style MPEG-2 Program Stream (.mod).
ffmpeg "${q[@]}" -f lavfi -i testsrc2=size=320x240:rate=25 -f lavfi -i sine=frequency=440 \
  -t 2 -c:v mpeg2video -c:a ac3 -f dvd camcorder-sample.mod

ls -la "$out"
