# lanterna-core — specification (phase 2)

Shared Rust library used by the Windows shell (directly) and later by the macOS shell (through UniFFI). It owns everything that is not drawing: libmpv control, playback state, track choice, resume positions, folder playlists, settings and seek thumbnails.

## Constraints

- Crate at `core/` (`lanterna-core`, edition 2024). Dependencies are already chosen and vendored: `libloading`, `serde` (derive), `serde_json`, `toml`, `dirs`, `thiserror`, `log`; dev: `tempfile`. Do not add crates.
- Public API must stay UniFFI-friendly for later: no lifetimes or generics in public types, objects shared as `Arc<...>`, callbacks through a `Send + Sync` trait object, errors as one `thiserror` enum (`CoreError`), plain data structs/enums for state.
- No `unsafe` outside the `mpv` FFI module. No panics on bad input files or missing tracks.
- libmpv is loaded at runtime (`libloading`) from a path given by the caller (there is no MSVC import library). The DLL for tests is `C:\WebDev\lanterna\vendor\libmpv\libmpv-2.dll`; headers in `vendor\libmpv\include\mpv\client.h`.

## Modules

### `mpv` — safe low-level wrapper
- `MpvLib::load(path) -> Result<Arc<MpvLib>>`: resolves the `mpv_*` symbols needed (create, set_option_string, initialize, command, command_async, set_property, get_property, get_property_string, observe_property, wait_event, set_wakeup_callback, terminate_destroy, free, free_node_contents, error_string, client_api_version).
- `Mpv` handle: `new(lib, options: &[(String, String)])` (options set before initialize), `command(&[&str])`, `set_property_*` / `get_property_*` for string, f64, i64, bool, and `get_property_node` returning a Rust `MpvNode` tree (for `track-list`, `chapter-list`), `observe(name, format, reply_id)`, `wait_event(timeout) -> MpvEvent` (Rust enum covering at least: None, Shutdown, StartFile, FileLoaded, EndFile{reason, error}, PlaybackRestart, PropertyChange{name, value}, LogMessage, CommandReply), `set_wakeup_callback(Box<dyn Fn() + Send + Sync>)`. Drop calls terminate_destroy.

### `speech` — generated and translated subtitles (std only)
- `catalog`: the downloadable components as pinned data (URL, size, SHA-256, archive flag, folder, marker file). `COMPONENTS` is the Windows set (engine zip, the two whisper models, llama-server zip, Gemma); `LINUX_COMPONENTS` holds `whisper-server` and `llama-server` archives (`.tar.gz`) for Linux x86_64 and aarch64 from the `whisper-runtime-3` service release, pinned with the SHA-256 from its `SHA256SUMS.txt` and the sizes from the release's asset metadata. `whisper_runtime()` and `llama_runtime()` return the engine for the platform and processor the app is built for (Windows x86_64, Linux x86_64 and aarch64; `None` elsewhere). Models are shared by every platform. The other modules (`cache`, `planner`, `whisper`, `translate`, `service`, `source`, `srt`, `lang`) are the same for every app; starting processes, downloading and TLS belong to the apps.

### `player` — high-level player
- `Player::new(config: PlayerConfig, listener: Arc<dyn PlayerListener>) -> Result<Arc<Player>>`. `PlayerConfig` holds the libmpv path, an optional native window handle (`wid: Option<i64>`), extra mpv options, settings and the data directory.
- mpv options always applied: `vo=gpu-next` (overridable), `hwdec=auto-safe`, `osc=no`, `osd-level=0`, `input-default-bindings=no`, `input-vo-keyboard=no`, `keep-open=yes`, `idle=yes`, `audio-display=no`, `sub-auto=fuzzy`, `sub-file-paths=subs:Subs:sub:Subtitles`, `gpu-shader-cache-dir=<data dir>/shader-cache`, plus `wid` when given. With no `wid`, tests use `vo=null`, `ao=null`.
- An event thread drains mpv events (woken by the wakeup callback, no busy loop), keeps a `PlaybackState` and calls the listener. Listener methods: `on_state_changed(PlaybackState)`, `on_file_loaded(MediaInfo)`, `on_end_of_file(EndReason)`, `on_error(String)`. Callbacks run on the event thread; the UI marshals them.
- `PlaybackState`: path, position, duration, paused, volume, muted, speed, current audio/sub track ids, eof reached, buffering.
- `MediaInfo`: path, duration, title, kind (`MediaKind`), artist, album, video size, list of `Track { id, kind (Video/Audio/Subtitle), title, lang, codec, default, forced, external, albumart }`, chapters `{ title, start }`.
- Insta360 `.insv` files play as one 360 picture with both lenses. `MediaInfo.insta360_missing_twin` says a pair's other lens file is missing or cannot be used (half of the view is black); `MediaInfo.insta360_missing_lens` says a two-track file has one unusable lens (the same black half, without a twin file to blame); `MediaInfo.insta360_preview` says the LRV preview stands in for the original (path and resume key stay the original's). While a merged file plays, the core watches whether it keeps up in real time; when it falls behind it switches to the LRV preview next to the file (A-B loop, added subtitles and view direction carried over), or, with no preview, calls the optional listener method `on_slow_playback()` once.
- Continuous horizon levelling (`horizon`, setting `level_horizon`): after an Insta360 file starts, a background thread reads its whole motion record and fuses gyroscope and accelerometer (complementary filter, forward and backward, τ = 2 s) into an up track on a 100 Hz grid; every `time-pos` change and seek then levels the picture by the track instead of the fixed level of the first 10 s. Only cameras whose gyroscope was proven on real footage get a track (X3, X4, ONE RS 1-inch); the others, and the file until the track is ready, keep the fixed level.
- Commands: `open(path)`, `toggle_pause()`, `set_paused(bool)`, `seek_absolute(secs)`, `seek_relative(secs)`, `set_volume(0..=130)`, `set_muted`, `set_speed(0.25..=4.0)`, `select_audio(id)`, `select_subtitle(Option<id>)`, `add_subtitle_file(path)`, `next_chapter()` / `previous_chapter()`, `screenshot(path)`, `next_in_folder()` / `previous_in_folder()`, `shutdown()`.
- On `FileLoaded`: apply the track choice (see `tracks`), then resume (see `resume`).
- `open` and the folder navigation keep a `FolderPlaylist` for the current file.

### `tracks` — pure track choice (unit-tested)
`choose_tracks(tracks, prefs) -> TrackChoice { audio: Option<id>, subtitle: Option<id> }` with `prefs` from settings (`audio_languages: Vec<String>`, `subtitle_languages: Vec<String>`, `subtitle_mode: Auto | Always | Off`).
- Audio: first track matching the preferred languages in order; else the track flagged default; else the first.
- Subtitles: `Off` → none. `Always` → best match by preferred language (else default flag, else first). `Auto` → forced track in the audio language if any; otherwise a subtitle in the first preferred language only when the chosen audio is not in that language; otherwise none.
- Language matching is case-insensitive and treats ISO 639-1 and 639-2 codes as equal (`it`/`ita`/`Italian`, `en`/`eng`, `es`/`spa`, `fr`/`fre`/`fra`, `de`/`ger`/`deu`, `pt`/`por`, `ja`/`jpn`, plus a small table for the most common ~20 languages).

### `resume` — positions (unit-tested)
- Store in `<data dir>/resume.json`: key = hash of (absolute path, file size, modified time) → `{ position, duration, updated_at }`. Keep at most 1000 entries, dropping the oldest.
- Save on pause, on seek, every 15 s while playing, on file change and on shutdown.
- Resume only when position > 15 s and position < duration − 30 s and position < 95 % of duration; clear the entry when the file reaches its end. For audio, resume only files at least 20 minutes long: `ResumeRules.min_duration` uses `AUDIO_MIN_RESUME_DURATION = 1200` seconds.

### `formats` — media kinds
- `MediaKind { Video, Audio }`; `kind_of_path` classifies paths by extension. Unknown extensions default to video for folder playlist selection.
- `VIDEO_EXTENSIONS`: mkv, mk3d, mp4, m4v, mov, qt, 3gp, 3g2, avi, divx, webm, wmv, asf, flv, f4v, ts, mts, m2ts, m2t, mpg, mpeg, m2v, vob, ogv, ogm, mxf, rm, rmvb, dv, 3gpp, 3gp2, m1v, mpe, m2p, tod, tp, trp, evo, wtv, dvr-ms, ivf, nut, y4m, amv, bik, mj2, dav, nsv, nuv, gxf, lrv, vro, insv, osv.
- `AUDIO_EXTENSIONS`: mp3, m4a, m4b, aac, flac, wav, w64, aif, aiff, aifc, caf, au, ogg, oga, opus, spx, wma, ape, wv, tta, tak, mpc, shn, mka, ac3, eac3, dts, thd, mlp, mp2, mpa, amr, awb, ra, dsf, dff, mp1, weba, 3ga, m4r, ec3, dtshd, bwf, gsm, voc, vqf, snd, mpga.

### `playlist` — folder playlist (unit-tested)
- `FolderPlaylist::for_file(path)`: siblings of the same kind as the opened file, sorted with natural, case-insensitive order (`ep2` before `ep10`), current index, `next()` / `previous()` without wrap-around. An unknown opened extension selects videos.

### `settings` — user settings (unit-tested)
- `Settings` struct (serde, TOML) with defaults: `audio_languages = ["<os language>", "en"]`, `subtitle_languages` the same, `subtitle_mode = "auto"`, `volume = 100`, `remember_position = true`, `hardware_decoding = true`, `seek_step_secs = 5`, `volume_step = 5`.
- `Settings::load(dir)` creates the file with defaults when missing, tolerates unknown keys and fills missing ones; `save(dir)` writes atomically (temp file + rename).
- `default_dirs()` → config and data directories via `dirs` (`%APPDATA%\Lanterna`, `~/Library/Application Support/Lanterna`, XDG on Linux).
- OS language: `Settings::for_language(Option<&str>)` and `Settings::load_with_language(dir, Option<&str>)` take the shell-supplied OS language (`it`, `it-IT`, `ita`) used for the default `audio_languages`/`subtitle_languages` when the settings file is created (never for an existing file); without one, `LC_ALL`/`LANG`, then `en`. Windows passes the first preferred UI language (`GetUserPreferredUILanguages`); macOS should pass `Locale.current`. Track matching treats ISO 639-1 and 639-2 codes (`it` = `ita`) as equal.

### `thumbnails` — seek previews
- `ThumbnailGenerator::new(lib, cache_dir)` owns a second, headless mpv (`vo=image`, `vo-image-format=jpg`, `vo-image-jpeg-quality=80`, `ao=null`, `hr-seek=no`, `vf=scale=320:-2`, `frames=1`, output dir under the cache).
- `thumbnail_at(path, secs) -> Result<PathBuf>`: returns a cached JPEG for (file key, time bucket of 5 s) or produces one. Requests run on a worker thread; a newer request for the same file cancels pending older ones. If producing thumbnails this way does not work with this libmpv build, document why in the module and return `CoreError::Unsupported`.
- `ThumbnailGenerator::cover_art`: use embedded cover art if present; otherwise look for sibling `cover`, `folder`, `front` or `albumart` with a `.jpg`, `.jpeg` or `.png` extension; return `None` if none exists.

### `cast` — sending a video to a TV (DLNA)
- `dlna` (SSDP search from the addresses the caller gives, device description, SOAP to AVTransport, RenderingControl and ConnectionManager, `CastSession` with a command queue), `media`/`device`/`plan` (`Player::cast_media()`, `DeviceProfile`, `decide` → `CastPlan` with `CastMode` direct, remux or convert), `http` (`CastServer` on the LAN address towards the TV, `LiveSource` streams with byte seeks), `transcode` (`EncoderCaps::probe`, `FfmpegArgs`, `FfmpegSource`), `controller` (`CastController::connect/cast/seek/stop`). Standard library only, no platform code except how `ffmpeg` decodes on the GPU.
- Encoders (`HwEncoder`, in this order of preference): AMF, NVENC, VA-API, Media Foundation, VideoToolbox (a Mac), then the software `libx264` and `libopenh264` (H.264 only). `EncoderCaps` holds one `HwSupport` per encoder (`new(amf, nvenc, mf)` for the Windows ones, `with_videotoolbox(amf, nvenc, mf, vt)` for a Mac, `linux(vaapi, x264, openh264)`, `with(encoder, support)`) and the union that `decide` looks at. `probe` lists `ffmpeg -encoders` and tries every encoder the build has with a tiny encode (VA-API through `hwupload` to the default device; software encoders from `yuv420p`). Windows never probes the software encoders, even when its `ffmpeg` has them: without a GPU encoder a cast there is still `NoEncoder`.
- The `ffmpeg` command line depends on the system: on Windows decoding is D3D11VA for every encoder and the all-GPU pipeline is AMF's `vpp_amf` (unchanged); on Linux VA-API decodes and scales on the GPU (`scale_vaapi`, `tonemap_vaapi` for HDR to SDR where the driver has it) or uploads the CPU-filtered frames (`hwupload`), NVENC decodes with `-hwaccel auto`, and the software encoders decode on the CPU. The GPU pipeline falls back to the safe one when `ffmpeg` produces nothing. Auto quality stops at 720p when the encoder of the codec the plan uses is software (HDR kept on a GPU HEVC encoder is not capped).

## Render API (macOS)

mpv ignores `wid` on macOS (only X11, Windows and Android handle it), so the Mac shell draws through libmpv's render API with OpenGL. The mode is additive and off by default; the Windows shell is unaffected.

- `PlayerConfig::render_api: bool` (default `false`). When `true` the player uses `vo=libmpv`, applies no `wid`, and still opens audio normally. `mpv_options` can override as usual.
- `RenderHost` (trait, `Send + Sync`, implemented by the shell): `get_proc_address(name) -> u64` (address of an OpenGL function, 0 if missing) and `on_frame_ready()`. `on_frame_ready` is called by libmpv from any thread: it only schedules a redraw and never renders, calls the player or blocks on the GL thread.
- `Player::attach_gl_renderer(host)`: creates the render context. Call it on the GL thread with the GL context current, before `open`. Errors with `InvalidArgument` when `render_api` is off or a renderer is already attached. Without a renderer mpv holds the video output back, but the file still opens and reports `FileLoaded`.
- `Player::render_frame(fbo, width, height, flip_y) -> Result<bool>`: on the GL thread with the GL context current. Always draws into the framebuffer (`flip_y` flips it vertically, chosen by the host): when mpv has no new frame it redraws the last one (black before any file is loaded), so the host can repaint on resize or when its surface hands out a fresh buffer. Returns `true` when mpv reported a new frame since the previous call; the shell then swaps and calls `Player::report_swap()`. mpv may change GL state (including the bound framebuffer), so rebind what the shell needs afterwards.
- `Player::set_mpv_property(name, value)` / `Player::mpv_property(name)`: sets or reads an mpv property or option at runtime, as text. For output options that depend on the shell's display (the macOS shell switches `target-trc`, `target-prim`, `target-peak` and `dither-depth` for HDR on an EDR screen, and reads `video-params/gamma`); player behaviour stays in the typed methods. Tested by `mpv_property_can_be_set_at_runtime`.
- `Player::detach_renderer()`: frees the render context. Call it on the GL thread with the GL context current, before `shutdown`. Once it returns, `RenderHost` is never called again. It must not be called from inside a `RenderHost` callback.
- Lifetime: libmpv requires the render context to be freed before the mpv handle is destroyed. `shutdown` (and so `Drop`) frees a renderer the shell forgot to detach, but without a current GL context: always detach first. Implementation: the update callback is unregistered (waits for a running callback), then a gate flag is cleared, then the context is freed; `Shared` declares the render slot before the mpv handle so field drop order also respects the rule.
- Tests: `render_mode_loads_file_without_renderer`, `renderer_needs_render_api_mode`, and on macOS an offscreen CGL OpenGL context test that renders into an FBO and checks detach and shutdown.

## Tests
- Unit tests for `tracks`, `resume`, `playlist`, `settings` (no libmpv needed).
- Integration tests in `core/tests/` using the real DLL and the samples in `C:\WebDev\lanterna\samples\` (`h264-1080p.mp4` 30 s, `hevc10-hdr10-2160p.mp4` 15 s, `multi-audio-subs.mkv` 20 s with audio tracks `ita`/`eng` and one ASS subtitle `ita`, `truncated.mp4` damaged). Read the DLL path from `LANTERNA_MPV_DLL`, defaulting to the vendor path; skip with a message if missing. Cover: open + FileLoaded + duration, pause/seek/volume reflected in `PlaybackState`, MediaInfo tracks of the mkv, track choice applied, resume written and applied on reopen, truncated file reports an error without panic, thumbnail produced (or Unsupported), clean shutdown with no hang (timeouts in tests).
- `cargo test` and `cargo clippy --all-targets` must pass with no warnings.
