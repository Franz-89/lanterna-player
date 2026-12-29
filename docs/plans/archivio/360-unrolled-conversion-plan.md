# Unrolled Conversion of 360 Camera Files

**Goal:** the converter makes ordinary equirectangular (2:1) files of the originals of 360 cameras: `.insv`, `.lrv` and `.osv` to MP4, MKV, MOV and WebM, `.insp` to every picture format. Both lenses are joined, the horizon is level, and the new file says that it is a sphere.

## Decisions

- No new control in the panel or option of the command line: a camera file is always unrolled.
- The geometry comes from `video360/alignment.rs`: the same lenses and level as in the player, for videos frame by frame (`level_track`, else the fixed level, else none).
- The remapping is done by core on the processor, so it is the same on the three systems. FFmpeg's `v360` is not used: it knows neither the calibration of each lens nor the polynomial of DJI, and works out its whole map again at each move of the horizon.
- The size is the height of one lens image by twice that (5760x2880 for 2880x2880 lenses). A smaller size chosen in the panel goes through the scaler that is there.
- **Quality:** High, Medium and Small work as for any other video, with no rule of their own for camera files. The bitrate of the source that they take into account is that of the two lens streams together.
- The two files of a recording (`_00_` and `_10_`) make one new file. Without the other file the conversion is refused and says so.
- GIF of a camera video and GoPro MAX `.360` stay refused.
- `ffmpeg` as shipped has no `rawvideo` encoder on any system. The frames leave it without loss as uncompressed gray PNG that hold the three planes of a 4:2:0 frame (`-c:v png -compression_level 0 -pred none -f image2pipe`), and go back as `V_UNCOMPRESSED` in Matroska, which also carries the mark of the sphere. Both were tried with the shipped program, at 8 bit (`I420`) and 10 bit (`Y3[11][10]`).

## 1. Remapping and photos

- [x] `core/src/video360/unroll.rs`: the remapper, with tests against the exact geometry and of its speed
- [x] `.insp` read as an equirectangular picture by the picture converter, with GPano metadata

## 2. Videos

- [x] Facts: which files and streams hold the lenses, the size and the bitrate of both
- [x] Plan: always encoded, the present quality levels, refusals
- [x] Run: frames out of `ffmpeg`, remapped, into the `ffmpeg` that encodes; cancel, stall and errors of both
- [x] The two files of a pair are one entry
- [x] Texts in the ten languages

## 3. Checks

- [x] Photos and videos of the owner converted, opened in Lanterna and compared with the original in the player
- [x] X3, X4, X5, ONE RS and Osmo 360 recordings converted
- [x] Time and memory measured
- [x] Cards, `docs/user-checks.md`, clippy and tests
