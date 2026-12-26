---
type: Agent Card
title: Cast HTTP server and transcode
description: The cast compatibility decision (direct, remux, convert), the ffmpeg live stream it produces, the media description, and the LAN-only HTTP server the TV pulls from.
tags: [cast, http, ffmpeg, transcode, security]
status: active
source_kind: agent-written
timestamp: 2026-12-26T05:27:12+01:00
covers: [core/src/cast/http.rs, core/src/cast/http/server.rs, core/src/cast/http/request.rs, core/src/cast/http/helpers.rs, core/src/cast/http/range.rs, core/src/cast/http/shared.rs, core/src/cast/http/tests.rs, core/src/cast/transcode.rs, core/src/cast/transcode/**, core/src/media/encoders.rs, core/src/media/encoders/**, core/src/cast/plan.rs, core/src/cast/plan/**, core/src/cast/media.rs, core/src/cast/media/**, core/tests/cast_http.rs, core/tests/cast_transcode.rs, core/examples/cast_serve.rs]
src_hash: e88e9abb13ab
---
PURPOSE: a DLNA TV does not receive the video, it fetches it by URL. This card owns what is served (the file, or a live MPEG-TS made by ffmpeg), the decision of how to serve it for a given TV, and the small HTTP server that only that TV may reach.
ENTRY: core/src/cast/mod.rs re-exports
- decision: `plan::decide(media, profile, prefs, encoders)` → `CastPlan { mode, video, audio, subtitles, reasons }` (`CastMode::{Direct, Remux, Convert}`)
- server: `CastServer::start(ServerConfig { bind_ip, allowed_peers })`, `set_file`, `set_live`/`set_live_with`, `set_cover`, `subtitle_url`, `seek_hint`, `clear`, `stop`, `requests_served`
- Windows: `LanHttp` leases the same server to a cast controller and a phone remote with independent route ownership.
- `LanHttp::attach_cast` waits up to 6 s (no lock held, polling) for the previous cast's route, which `CastController::disconnect` keeps until the TV answered the stop (up to 3 s); `ControllerConfig::cancel` ends the wait early. It blocks, so call `connect_on` from a worker thread (Windows job, macOS worker; Linux does not use `LanHttp`).
- stream: `FfmpegSource` (a `LiveSource`), `FfmpegArgs::build`, `estimate_len`
- encoders: core/src/media/encoders.rs (`HwEncoder`, `HwSupport`, `EncoderCaps`, `OutVideo`, `Host`, `decode_args`, `pixel_format`, `shared_caps(ffmpeg)`; re-exported by `cast` and `cast::plan`), `encoders/probe.rs` (`EncoderCaps::probe(ffmpeg)`)
- input: `CastMedia::from_mpv(...)` in `media.rs` (container, video/audio/subtitle streams, HDR, bit depth)
FLOW:
1. `decide`: video copyable only when codec, size, bit depth and HDR kind fit the `DeviceProfile` (else `Reason::*` and encode); audio track = prefs track else file default; the TV plays only the default track, so another track → remux; container unsupported → remux; copied codec that the remux container cannot carry → convert (`CannotRemux`).
2. Subtitles: none; `Embedded` (Direct only, TV shows it); `Sidecar` SRT served next to the video (`CaptionInfo.sec`); `BurnIn` for picture subtitles, for TVs without external SRT, and for ASS/SSA when `keep_sub_style` and an H.264 encoder exists (forces convert).
3. Direct: file served with byte ranges (`serve_file`). Remux/Convert: `FfmpegSource::open(start)` spawns ffmpeg at `-ss start -copyts`, MPEG-TS on stdout (audio-only: AAC ADTS); dropping the reader kills ffmpeg.
4. The stream length is unknown, so `estimate_len` (bitrate table `video_bitrate`, audio 192 k AAC / 448 k AC-3, margins 1.08 remux, 1.15 convert) is the `Content-Length`; a request for byte N starts ffmpeg at the matching time (linear map); a seek made by Lanterna sets `seek_hint(t)` first so the restart is exact.
5. HDR to SDR: `tonemap` plan flag; filter depends on encoder (AMD `vpp_amf` clips highlights → `Reason::HdrToneMapClipped`; Intel VA-API `tonemap_vaapi`; otherwise frames are only re-tagged BT.709 → `HdrToneMapFlat`). UI shows a colours notice.
6. Encoder choice: `HwEncoder::PREFERRED` = AMF, NVENC, VA-API, Media Foundation, VideoToolbox, libx264, libopenh264 (software ones H.264 only, Auto quality stops at 720p). `EncoderCaps::probe` encodes a tiny clip per encoder (10 s limit; Media Foundation with `-hw_encoding 1`, as every encode, so that the software encoder of the system does not pass for a card: without one a cast that needs encoding says `NoEncoder` before it starts); `shared_caps` probes once for each ffmpeg path and run of Lanterna (callers at the same time wait for that one probe; a probe that fails is kept too, but not a list of encoders that could not be had (`ffmpeg` not starting or not answering in 10 s), which the next caller asks for again, and an answer in which an encoder ran out of its 10 s stands for a minute (`Answer::Partly`), so that a busy computer gets its card back; `shared_caps_unless` stops waiting on a cancel, and the probe goes on), so a driver change shows after a restart. Windows and macOS never probe the software encoders (no GPU encoder ⇒ `NoEncoder`). Decode: D3D11VA on Windows, VideoToolbox on a Mac, VA-API on Linux (`scale_vaapi`, or `hwupload` of CPU-filtered frames), `-hwaccel auto` for NVENC, CPU for software encoders. `Pipeline::Gpu` keeps decode/scale/tonemap on the GPU, `Pipeline::Safe` downloads frames and filters on the CPU (fallback for any source).
DATA: `Quality` (Auto, P1080, P720, P2160) stored in settings as `cast_quality`; `Reason` list is for logs and notices; MIME of live video `video/mpeg`, audio `audio/vnd.dlna.adts`; DLNA features strings `FEATURES_FILE`, `FEATURES_LIVE`, `FEATURES_LIVE_AUDIO`.
CONTRACT: URLs handed to the TV are `http://<bind_ip>:<port>/<token>/media|stream|sub|cover/<n>.<ext>` plus the DIDL (`contentFeatures.dlna.org`, `CaptionInfo.sec` for the subtitle). The TV side is integrations/dlna-upnp.
RULES:
- Security model of the server, all enforced in `core/src/cast/http/`:
  - Dedicated cast bind: `local_ip_towards(tv_ip)` with port 0. IPv6 base URLs are bracketed. Shared Windows bind: ephemeral IPv4 wildcard socket; cast traffic must match both the TV address and the local address towards it. Advertised cast links use that local address.
  - Dedicated `allowed_peers` = `[tv_ip]`; IPv4-mapped IPv6 peers are unmapped. Peers outside both route scopes get 403 on a short-lived refuser thread (at most 8). Only cast requests count in `requests_served`.
  - Token: every URL starts with a 32-hex per-server token (`random_token`: 16 bytes from the operating system's random source); a wrong or missing token → 404, and the log shows the path with the token removed.
  - Exact URLs only: only resources installed by `set_*` exist (current media, its sidecar subtitle, cover), each under a counter-numbered name; there is no directory serving, so no path from the request ever reaches the filesystem. Only GET and HEAD (405 otherwise).
  - Limits: 8 simultaneous TV connections (extra → 503) plus a separate budget of 6 for phone-remote peers, head ≤ 16 KiB, 10 s request timeout, `Connection: close`, at most 2 live ffmpeg producers (`MAX_LIVE`; the oldest is closed so a seek's new connection can start).
  - Lifetime: `set_*` replaces the media and cancels its streams; `clear` makes old URLs 404. On Windows either lease can close its own routes while the other stays open. Releasing the last lease stops the listener and closes connections.
GOTCHAS:
- LG probes the stream tail (`bytes=90%-`) right after start: requests in the last 1 % get headers only (`is_tail_probe`), requests in the probe zone (≥ 85 %) wait `PROBE_GRACE` (400 ms) and do not start ffmpeg if the TV closes the connection; a fresh `seek_hint` is taken by such a request only if close to the hinted position.
- A stream longer than its estimated length loses its end on the TV, hence the generous convert margin.
- A paused TV stops reading: writes time out (5 s) and retry up to `WRITE_STALL_LIMIT` (1 h) before the connection is given up.
- The token is not a password: the firewall rule and the peer allow-list are the real boundary.
CHANGE: new codec/container rule → `plan.rs` + `plan/tests.rs`; ffmpeg command line → `transcode/args.rs` + `transcode/tests.rs`; encoder probe or decoding arguments → `media/encoders.rs`, `encoders/probe.rs` + `encoders/tests.rs` (`cargo test -p lanterna-core media::encoders`); server behaviour → `http/server.rs`/`request.rs`/`range.rs`; verify: `cargo test -p lanterna-core cast`, `core/tests/cast_http.rs`, `core/tests/cast_transcode.rs`; manual: `cargo run -p lanterna-core --example cast_serve`.
SEE: features/phone-remote, features/cast-session, features/cast-hls, features/cast-discovery (`DeviceProfile`), integrations/dlna-upnp, features/media-formats, features/cast-ui-windows (firewall rule), features/cast-ui-linux (ffmpeg lookup, Flatpak encoders), features/cast-ui-macos (bundled ffmpeg, VideoToolbox), features/file-conversion (uses `parse_encoder_list`, `shared_caps_unless`, `ProbeCase::run`)
