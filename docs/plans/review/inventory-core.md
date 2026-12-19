# Lanterna core inventory (core/ + root workspace)

Snapshot: /private/tmp/claude-501/s/453998342241/scratchpad/snap. Crate `lanterna-core` 0.7.1, edition 2024, `#![deny(unsafe_code)]` (unsafe only in `mpv.rs`). Total core ~29.5k lines (src ~20k, tests ~4.6k, examples ~0.4k, shader 551).
Root `Cargo.toml`: workspace members `core, windows, windows-kit, setup`; `exclude = ["prototypes"]`; resolver 3; release profile lto/panic=abort. NOT members but consumers of core by path: `linux/` (own Cargo.toml + Cargo.lock) and `macos/ffi/` (UniFFI crate). `macos/ffi` and `linux` are separate workspaces/lockfiles.

## 0. Key constraints for any move (read first)
- Apps import by MODULE PATH, not only through the crate-root re-exports. Module paths seen outside core (Windows/setup/Linux/macOS-ffi): `speech::{catalog,lang,whisper,source,planner,translate,srt}`, `speech::*` (SpeechError, TranslationModel, ModelChoice, TranslationChoice, Cue, CpuCheck, default_subtitles_dir, default_models_dir), `formats` (+`formats::MediaKind`, `kind_of_path`), `settings::{WindowSize, SETTINGS_FILE}`, `cast::dlna`, `cast::{Quality,Hdr,CastPrefs}`, `mpv::MpvLib`, `dji::{Calibration,LensModel}`, `insta360::twin_of`, `horizon::UpTrack`, `projection::level_rotation`, `view360::wrap_yaw`, `playlist::natural_cmp`. Moving a file means keeping a `pub use`/`pub mod` shim at the old path (or updating all apps) -> not a pure layout change otherwise.
- Crate-root re-exports in `core/src/lib.rs:1-44` are the main public API; keep it intact.
- Non-src path couplings: `core/shaders/equirect.glsl` (referenced by `view360.rs:115` include_str, `linux/src/video/sphere.rs`, `macos/Sources/Lanterna/SpherePass.swift`, docs); `core/tests/fixtures/dlna/*.xml` (include_str in `cast/dlna/description.rs:106`, `soap.rs:81-93`); `.github/workflows/release.yml:176-190` names test files `core/tests/rendering.rs`, `cast_controller.rs`, `integration.rs`; `installer/README.md:77`, `docs/core-spec.md:83`, `docs/*-app-spec.md` cite `core/src/mpv.rs`, `formats.rs`, shader; `macos/Sources/Lanterna/MediaFiles.swift:7` cites `core/src/formats.rs`; `cast/transcode.rs:1041` comment cites `core/tests/cast_transcode.rs`.
- Cargo auto-discovers `tests/*.rs` and `examples/*.rs` (+ `examples/<dir>/main.rs`); subdirs `common/mod.rs` and `support/mod.rs` are helper modules. Moving test files into subfolders requires `[[test]]` entries or a `tests/<name>/main.rs` layout.
- Core has NO i18n/strings, NO theme/design-tokens, NO dedicated logging module (those live in each app: `linux/i18n`, `macos/i18n`, etc.). Logging = `log` crate macros + `player.rs:2728 log_level`. Nothing to reorganise for those three canonical names in core.

## 1. Feature map
Line counts are whole-file (include inline `#[cfg(test)]` tests; test start line given where relevant).

| Feature | Files (path, lines) | Public API used by apps |
|---|---|---|
| playback-engine (mpv) | `mpv.rs` 1006 (tests @978); `player.rs` 3189 (tests @2874) | `mpv::{MpvLib, Mpv, MpvNode, MpvEvent, EndFileReason, GlRenderCallbacks, GlRenderContext}`; `Player, PlayerConfig, PlayerListener, RenderHost, PlaybackState, MediaInfo, Chapter, EndReason, SeekPrecision` (all re-exported at root) |
| video-render (GL render glue + shader) | `view360.rs` 254; `shaders/equirect.glsl` 551; render parts of `mpv.rs` (805-977) and `player.rs` (`attach_gl_renderer/render_frame/report_swap/detach_renderer` 1313-1383) | `ViewState, FOV_*, PITCH_LIMIT, view360::wrap_yaw`; `RenderHost`; `Mpv::render*` via Player |
| projection-360 | `projection.rs` 2031 (tests @1165); `insta360.rs` 1848 (tests @548,@1050); `insta360_open.rs` 320; `insta360_speed.rs` 444; `dji.rs` 1272 (tests @760); `horizon.rs` 479; `view360.rs` 254 | `Projection, ProjectionKind, ProjectionOverride, ProjectionSource, StereoLayout, FisheyeLens, DualFisheye, projection::level_rotation, insta360::twin_of, dji::{Calibration,LensModel}, horizon::UpTrack` |
| cast: plan | `cast/plan.rs` 757 (tests @516); `cast/media.rs` 387; `cast/device.rs` 336; `cast/mod.rs` 30 | `CastPlan, CastMode, CastPrefs, CastMedia, DeviceProfile, EncoderCaps, CastError, decide as decide_cast, cast::{Quality,Hdr}` |
| cast: transcode | `cast/transcode.rs` 1412 (tests @844) | `EncoderCaps` (impl), `FfmpegSource`/`FfmpegArgs`, `LiveSource` impl (via `cast::`) |
| cast: http | `cast/http.rs` 929 (tests @831) | `CastServer, ServerConfig, LiveSource, SidecarSub, local_ip_towards` |
| cast: controller | `cast/controller.rs` 961 (tests @688) | `CastController, ControllerConfig, CastSource, CastListener` |
| cast: discovery / DLNA | `cast/dlna/{mod 71, ssdp 176, description 160, renderer 171, session 340, soap 117, didl 138, http_client 287, xml 239, time 62}.rs` | `cast::dlna`, `Renderer, RendererInfo, CastSession, SessionListener, TransportState, DlnaError` |
| settings | `settings.rs` 644 (tests @276) | `Settings, SubtitleMode, SubtitleSize, WindowGeometry, settings::WindowSize, SETTINGS_FILE, Dirs, default_dirs, os_language` |
| playlist | `playlist.rs` 520 | `FolderPlaylist, Repeat, playlist::natural_cmp` |
| resume/history | `resume.rs` 480; `recent.rs` 194 | `ResumeStore, ResumeRules, FilePrefs, SubtitleTrackChoice, RecentList, RecentEntry, same_recent_file` |
| tracks-subtitles | `tracks.rs` 321; track parsing inside `player.rs` (2817-2858); `speech/srt.rs` 175; `cast/controller.rs` SRT decode (259-307) | `Track, TrackKind, TrackChoice, TrackPrefs, choose_tracks` |
| translation / auto-subtitles | `speech/{mod 62, cache 521, catalog 571, http 447, lang 96, planner 200, source 89, srt 175, translate 449, whisper 244}.rs` | `speech::*` (see section 0) |
| thumbnails / cover art | `thumbnails.rs` 575 | `ThumbnailGenerator` |
| timing/format | `formats.rs` 100; `cast/dlna/time.rs` 62 (UPnP time) | `MediaKind, formats::kind_of_path, is_media_file, is_video_file, is_audio_file` |
| i18n/strings | none in core (only `speech/lang.rs` 96, language-code helpers) | `speech::lang` |
| theme/design-tokens | none in core | - |
| logging | none (log crate calls only) | - |
| util / errors | `util.rs` 163; `error.rs` 41; `lib.rs` 44 | `CoreError, Result`; util is crate-private (`now_secs, normalize_media_separators, canonical_media_path, write_atomic, fnv1a64, file_key, dir_size`) |

## 2. Current layout of core/src
```
core/
  Cargo.toml  .gitignore(.cargo-home/ target/ target-360-check/)
  shaders/equirect.glsl
  examples/ cast_serve.rs  dlna_cast.rs  support/mod.rs
  tests/    integration.rs cast_controller.rs cast_http.rs cast_transcode.rs dlna.rs rendering.rs
            common/mod.rs  fixtures/dlna/*.xml
  src/
    lib.rs error.rs util.rs formats.rs
    mpv.rs player.rs view360.rs thumbnails.rs
    projection.rs insta360.rs insta360_open.rs insta360_speed.rs dji.rs horizon.rs   <- flat 360 files
    settings.rs resume.rs recent.rs playlist.rs tracks.rs                            <- flat app-state files
    cast/  mod media device plan transcode http controller  dlna/{mod ssdp description renderer session soap didl http_client xml time}
    speech/ mod cache catalog http lang planner source srt translate whisper
```
Only `cast/` and `speech/` are feature folders; 13 other feature files are flat in src/. `insta360_open`/`insta360_speed` are private (`mod`, `lib.rs:11-12`), everything else `pub mod`.

## 3. Files over ~600 lines: responsibilities and proposed splits
Each split = pure move. Rust rule that matters: child modules (`mod foo;` inside `player/mod.rs`) can see parent's private items via `super::`, and `impl` blocks of the same type may live in different child modules of the type's module, but private fields/fns then need `pub(super)`/`pub(crate)` -> that is a visibility change; flagged below.

### player.rs (3189; non-test ~2873, tests 2874-3189)
Responsibilities:
- 1-52 constants (hooks, dialogue filter strings, intervals); 54-210 public types (`PlayerConfig, EndReason, PlaybackState, Chapter, MediaInfo, SeekPrecision, RenderHost, PlayerListener`).
- 212-580 private state structs: `FileCtx, Returned, SpeedWatch, PreviewSwitch, Carried/CarriedSubtitle, InstaFile, V360 (412-522), Adopted, Shared, LevelLoader`.
- 582-1454 `impl Player` public API (open, transport, audio/subtitle, projection/view, renderer, shutdown); 1455 `Drop`.
- 1460-1517 helpers (`check_finite, path_str, SubStyle, dialogue_filter, apply_rotation, combined_rotation, source_rotation`).
- 1518-2685 `impl Shared` event-thread logic: load/open (1556-1739), 360 activation (1640-1784), resume/prefs (1785-1857), dialogue filter (1858-1895), subtitle choice (1896-1929), on_preloaded (1930), speed watch/preview switch (2017-2193), event loop `run/handle/on_*` (2240-2685).
- 2686-2873 free helpers: `hwdec_value, visible_tracks, spawn_detection, log_level, track_id, read_media_info, media_kind_from_tracks, parse_tracks (2817), parse_chapters (2846), subtitle_pos_for_inset`.
- 2874-3189 tests (40 `#[test]`).
Proposed `player/` folder: `mod.rs` (Player struct, new/shutdown/Drop, re-exports), `types.rs` (54-210), `api.rs` (impl Player 589-1454 split further into `playback.rs` transport, `tracks_api.rs`, `view360_api.rs`, `render.rs`), `shared.rs` (struct Shared + core impl), `events.rs` (run/handle/on_* 2240-2685), `load.rs` (1556-1929 load/apply), `speed_watch.rs` (SpeedWatch, 2017-2193), `view360_state.rs` (V360/InstaFile/LevelLoader 391-580, 1739-1784, 2292-2367), `dialogue.rs` (40-50, 1494-1503, 1858-1895), `media_info.rs` (parse_tracks/chapters/read_media_info 2739-2858), `tests.rs`.
FLAG: `Shared`, `FileCtx`, `V360` and their fields are private and used across all these regions; every split needs `pub(super)` on struct fields/fns (visibility change, no logic change). `Player` is `pub struct` so `impl Player` across files is fine. `parse_tracks/parse_chapters/media_kind_from_tracks/combined_rotation` are already `pub(crate)` -> safe to move. Lowest-risk first step: move only tests (`player/tests.rs`), types (54-210), media-info parsing (2739-2858), `SubStyle`/dialogue helpers.

### projection.rs (2031; tests 1165-2031 ~866 lines of tests, so ~1164 non-test)
- 1-124 types: `ProjectionKind, StereoLayout, ProjectionSource, Projection, FisheyeLens, DualFisheye, Rotation, IDENTITY`.
- 125-290 IMU axis tables and camera motion mapping (`ImuAxes, IMU_*, imu_axes, motion_in_view 217, level_track 242, level_rotation 265`) = Insta360/horizon feature.
- 292-523 camera quirks, `impl DualFisheye` (324-441), `impl Projection` (447-497), `ProjectionOverride` (499-523).
- 524-660 entry point: `applies_to, detect, detect_reader, detect_insta360, read_at, be32, finish`.
- 661-947 MP4/MOV parsing (`BoxHdr, box_header, children, detect_mp4, parse_moov/trak/mdia, st3d/sv3d/xmp`).
- 948-1164 Matroska/WebM (`ID_*`, `Ebml`, `detect_matroska`, `parse_mkv_*`).
- 1165-2031 tests.
Proposed `projection/`: `mod.rs` (re-export types), `types.rs` (1-124, 447-523), `fisheye.rs` (DualFisheye/quirks 292-441), `motion.rs` (125-290 IMU+level_track+level_rotation, `pub use` at `projection::level_rotation` mandatory), `detect.rs` (524-660), `mp4.rs` (661-947), `matroska.rs` (948-1164), `tests.rs`.
FLAG: `box_header, children, BoxHdr, read_at, be32, MAX_STEPS, parse_st3d...` are already `pub(crate)` and used by `insta360.rs`/`dji.rs` (see section 4) -> safe. Private fns shared between detect and mp4/mkv (`finish`, `be_i32`, `uint`) need `pub(super)`.

### insta360.rs (1848; tests @548-... and @1050-1848, ~800 lines of tests)
- 1-135 types (`LensCalibration, Calibration, TrailerInfo, Layout, VideoTrack, InsvInfo`), 137-258 file naming/pairing (`is_insta360_name, twin_of, primary_of, lrv_*`), 260-424 trailer read + protobuf metadata + calibration parse, 425-895 motion sensor (`read_up*, parse_imu_samples, up_from_samples, RawMotion, MotionFormat, read_motion*`), 896-1049 MP4 tracks + `inspect`, 548 `#[cfg(test)] up_between` helper in the middle, tests 1050-1848.
Proposed `insta360/`: `mod.rs`, `naming.rs` (137-258), `trailer.rs` (260-424), `motion.rs` (425-895 + 653-895), `tracks.rs` (896-1049), `open.rs` (= current `insta360_open.rs`), `speed.rs` (= `insta360_speed.rs`), `tests.rs`. Keep `pub use` of every pub fn at `insta360::*`. FLAG: `up_between` at line 549 is `#[cfg(test)] pub(crate)` outside a test mod; move with tests.

### dji.rs (1272; tests 760-1272)
Clean sections already marked: protobuf wire (60-157), lens calibration (159-427), MP4 sample tables (429-533), motion data (535-758). Proposed `dji/`: `mod.rs`, `protobuf.rs`, `calibration.rs`, `samples.rs`, `motion.rs`, `tests.rs`. `Value, Fields, fields, first, message` are private and shared -> `pub(super)`.

### cast/transcode.rs (1412; tests 844-1412)
Sections: encoder probe (67-210: `parse_encoder_list, probe_*, caps_from_results, impl EncoderCaps`), bitrates/length estimate (211-298), command line (299-651: `Pipeline, Host, FfmpegArgs, encoder/video/audio args`), live source (652-843: `OpenInfo, FfmpegSource, FfmpegReader`), tests 844-1412. Proposed `cast/transcode/`: `mod.rs`, `probe.rs`, `estimate.rs`, `args.rs`, `source.rs`, `tests.rs`. Mostly `pub(crate)` already; `Target`, `Filters`, helpers private within `args.rs` group so no visibility change except `Host` is `pub(crate)` (fine).

### cast/controller.rs (961; tests 688-961)
- 1-107 config/listener types; 109-165 `PosState, Relay` (SessionListener adapter); 166-388 misc helpers (mime_for 171, subtitle source/SRT decode 227-307, process helpers `watch_for_request, run_capture, run_capture_cancellable` 309-388); 389-687 `CastController` + `Served`/`SubCacheKey`; 679 `tv_address`; tests 688-961.
Proposed `cast/controller/`: `mod.rs` (CastController), `config.rs` (1-107), `relay.rs` (109-165), `subtitles.rs` (227-307 + 423-446 SubCacheKey/extract_srt_args), `process.rs` (309-388), `tests.rs`. These helpers are `pub(crate)` already.

### cast/http.rs (929; tests 831-929)
Pure parse/helpers (79-251: range parsing, probe zone, `build_head`, `random_token`), server core (253-535 `Media/Blob/State/Inner/CastServer/accept_loop`), request handling (538-830 `read_request, route, serve_file, serve_live, copy_body`). Proposed `cast/http/`: `mod.rs`, `range.rs` (79-170), `server.rs`, `request.rs`/`serve.rs`, `tests.rs`. FLAG: private `enum MediaKind` (258) and `Inner`, `Media`, `State` shared across server/serve -> `pub(super)`.

### cast/plan.rs (757; tests 516-757)
Plan enums/prefs (11-115), `HwEncoder/HwSupport/EncoderCaps` types (115-280), `CastPlan`, `CastError` (281-316), `decide` + helpers (317-515). Proposed: `plan/{mod,types,hw,decide,tests}.rs`; or lighter: move `HwEncoder/HwSupport/EncoderCaps` (115-280) to `cast/encoders.rs`, `CastError` (292-316) to `cast/error.rs`.

### settings.rs (644; tests 276-644)
Only ~275 non-test lines; keep as one file or `settings/{mod,types,dirs}.rs` (types 17-90, `Settings` 89-240, `os_language/parse_locale` 240-262 -> `locale.rs`, `Dirs/default_dirs` 263-275 -> `dirs.rs`) with `tests.rs`. Public paths `settings::*` must stay.

### Near-threshold, no split needed
`mpv.rs` 1006 (unsafe FFI, 1-320 raw structs/fn tables, 321-460 node/event types, 461-803 `Mpv`, 805-977 GL render; tests 978): splitting into `mpv/{mod,ffi,node,render}.rs` is possible but private raw types (`RawNode`, `Fns`) need `pub(super)`; `#![deny(unsafe_code)]` doc says unsafe is confined to "the mpv module", a folder keeps that true if `#[allow(unsafe_code)]` is on `mod mpv` in lib.rs (currently where? check before moving). `speech/catalog.rs` 571 (data tables 23-234 + logic), `thumbnails.rs` 575, `speech/cache.rs` 521, `playlist.rs` 520: below threshold.
Integration test files: `tests/integration.rs` 2529 (83 tests) and `rendering.rs` 580, see section 5.

## 4. Misplaced code
- `projection.rs:125-290` IMU axes / `motion_in_view` / `level_track` / `level_rotation(up)` -> belongs to insta360/horizon (motion), not projection types.
- `projection.rs:661-947` MP4 box walker (`BoxHdr, box_header, children, read_at, be32, MAX_STEPS`, all `pub(crate)`) is a generic container reader reused by `insta360.rs` (`find_moov` 911) and `dji.rs` -> candidate shared `container/{mp4,matroska}.rs` (or `media_container/`).
- Duplicate name: `projection::level_rotation(up) -> Rotation` (`projection.rs:265`, public, used by apps) and `view360::level_rotation(p, level)` (`view360.rs:73`, public). Different signatures; same name in two modules. Do not merge; note for docs.
- `view360.rs` mixes view state (31-79), shader option building/installing (80-254), and `SHADER_SOURCE` include (115).
- `cast/controller.rs:171-388`: `mime_for`, subtitle-source/SRT charset decode (`decode_srt`, Cyrillic ANSI) and process runners `run_capture*`, `watch_for_request` are not controller logic. SRT bits overlap `speech/srt.rs`; `run_capture*` is generic util.
- `cast/transcode.rs:176-210` `impl EncoderCaps` while the struct lives in `cast/plan.rs:195-280` (which has its own `impl EncoderCaps` at 211) -> impl split across two files.
- `cast/http.rs:31-35` DLNA feature-string constants (`FEATURES_*`) belong with `cast/dlna/didl.rs`; `http.rs:258` private `enum MediaKind` shadows `formats::MediaKind` (different meaning, same name).
- `settings.rs`: `KnownTv` (20, cast), `os_language/parse_locale` (240-262, locale), `Dirs/default_dirs` (263-275, paths), `WindowGeometry/WindowSize` (66-88, UI window state) are not settings-file logic proper.
- `player.rs`: track parsing (`parse_tracks`, `parse_chapters`, `media_kind_from_tracks`, `read_media_info` 2739-2858) belongs with `tracks.rs`; `V360`/`InstaFile`/`level` loading (391-522, 1739-1784, 2292-2367) is 360 feature; `SpeedWatch` (285, 380, 2017-2193) pairs with `insta360_speed.rs`; `dialogue_filter` (1494) is audio.
- `thumbnails.rs:309-366` `insta360_filter, front_lens, fisheye_crop_filter` are Insta360 geometry living in the thumbnail module.
- `speech/mod.rs:19-62` holds `SpeechError`, `From<io::Error>`, `boundary_seed` (49) = generic. `speech/http.rs` is a generic local HTTP/1.1 client (also `parse_url`, `is_loopback_host`) not speech-specific; `cast/dlna/http_client.rs` (287) is a second HTTP client -> two HTTP clients in different features.
- `util.rs`: `dir_size` (94, used by speech/thumbnails caches), `file_key/fnv1a64` (cache keys), `write_atomic` -> mixed bag but all crate-private, ok.
- `recent.rs` and `resume.rs` are both on-disk history stores (`recent.json`/`resume.json`) in separate flat files.

## 5. Tests / examples layout issues
- Mixed strategy: every large src file embeds `#[cfg(test)] mod tests` (player 315 lines, projection ~866, insta360 ~800, dji ~512, transcode ~568, controller 273, plan 241, settings 368, http 98, mpv ~28+). Tests make 25-45% of those files; moving them to sibling `tests.rs` (`#[cfg(test)] mod tests;` in the same module dir) is a pure move and halves most oversize files. They use private items (`use super::*`), so tests must stay as a child of the module they test.
- `tests/integration.rs` 2529 lines / 83 tests mixes: player lifecycle, resume, playlist, subtitles, thumbnails (946), 360 projection (1247+), embedded `mod gl` (1654-~1800, render), cast_media (1802), Insta360 merge/thumbnails (1951, 2197), DJI (1913). Split by feature into `tests/player_*.rs`, `tests/projection_360.rs`, `tests/insta360.rs`, `tests/thumbnails.rs`. Constraint: `release.yml:176-190` and `installer/README.md:77` mention `integration.rs`/`rendering.rs`/`cast_controller.rs` by name (exclusion list), and tests are serialised via a mutex inside the file; splitting into several test binaries changes serialisation (each binary is a separate process; cargo runs binaries sequentially, so still serial across files) but shared helpers need to move to `tests/common/mod.rs`.
- Helper duplication: `repo_root()`, `dll()`/`default_libmpv_candidates`, `sample()`, `wait_for()` duplicated in `integration.rs` (19-76), `rendering.rs` (24-85); `repo_root` also in `cast_controller.rs:23`, `cast_transcode.rs:17`, `examples/dlna_cast.rs:97`. `tests/common/mod.rs` (201) only holds the fake DLNA renderer, used by `cast_controller.rs` and `dlna.rs` (`mod common;`) but NOT by `cast_http.rs`, which defines its own `Fake`/`FakeReader`/HTTP helpers (cast_http.rs:13-70,177+). Candidate: `tests/common/{mpv.rs,paths.rs,fake_renderer.rs}` (each test file `mod common;` then uses what it needs; unused-item warnings are a risk because `#![deny(warnings)]`-like clippy `-D warnings` in CI at `release.yml:176`).
- `tests/rendering.rs` is `#![cfg(windows)]` (Win32 window); `cast_transcode.rs` has several `#[cfg(windows)]` blocks; windows dev-dependency in `core/Cargo.toml:18-21`.
- Fixtures: only `tests/fixtures/dlna/` (4 xml), and they are `include_str!`'d from `src/cast/dlna/*.rs` with `../../../tests/fixtures/...` (src depends on tests dir). Real media samples live in repo-root `samples/` (not in git; referenced via `repo_root()/samples`, also `macos/ffi/tests/*.rs`).
- Examples: `examples/cast_serve.rs`, `dlna_cast.rs`, shared `examples/support/mod.rs` (FfmpegTs, StderrLog, duration_of) - consistent; no problem. Both are manual cast demos (cast feature) -> could be grouped `examples/cast/` only with `[[example]]` entries (or directory-with-main.rs); low value.
- No `[[test]]`/`[[example]]` sections in Cargo.toml: all auto-discovery.
- `core/.gitignore` lists `target-360-check/`, `.cargo-home/` (stray local dirs; not a layout issue).

## 6. Proposed target tree for core/ (organised by feature)
Rules: every old public path stays valid via `pub use` in `lib.rs` / module `mod.rs`; crate-root re-exports unchanged; no logic edits; visibility widened only to `pub(super)`/`pub(crate)` where noted above.
```
core/
  Cargo.toml  .gitignore
  shaders/equirect.glsl              (unchanged: referenced by apps + view360 include_str)
  src/
    lib.rs  error.rs
    common/                          (util.rs split: fs.rs, hash.rs; speech/http + dlna/http_client stay in their features)
    engine/                          playback-engine
      mod.rs
      mpv/ {mod, ffi, node, render}.rs          (from mpv.rs; optional)
      player/ {mod, types, playback, tracks_api, view_api, render, shared, events, load, speed_watch, dialogue, media_info, tests}.rs
    video360/                        projection-360   (re-export as crate::projection, ::insta360, ::dji, ::horizon, ::view360 for path compat)
      projection/ {mod, types, fisheye, motion, detect, tests}.rs
      container/ {mp4, matroska}.rs             (from projection.rs 661-1164)
      insta360/ {mod, naming, trailer, motion, tracks, open, speed, tests}.rs
      dji/ {mod, protobuf, calibration, samples, motion, tests}.rs
      horizon.rs
      view360.rs   (view state + shader opts; shader source stays in core/shaders)
    cast/
      mod.rs  media.rs  device.rs  encoders.rs  error.rs
      plan/ {mod, types, decide, tests}.rs
      transcode/ {mod, probe, estimate, args, source, tests}.rs
      http/ {mod, range, server, serve, tests}.rs
      controller/ {mod, config, relay, subtitles, process, tests}.rs
      dlna/ (unchanged)
    settings/ {mod, types, locale, dirs, tests}.rs   (+ known_tv stays in cast or settings)
    library/                          playlist / resume / history
      playlist.rs  resume.rs  recent.rs
    media/                            tracks-subtitles, formats, thumbnails
      formats.rs  tracks.rs  thumbnails.rs
    speech/ (unchanged; generic http client could move to common/ but is used as speech::http? keep)
  tests/
    common/ {mod, mpv_env (repo_root/dll/sample/wait_for), fake_renderer}.rs
    fixtures/dlna/*.xml
    player_*.rs  (from integration.rs)  projection_360.rs  insta360.rs  thumbnails.rs
    cast_controller.rs cast_http.rs cast_transcode.rs dlna.rs rendering.rs (keep names: CI references them)
  examples/ cast_serve.rs dlna_cast.rs support/mod.rs   (unchanged)
```
Priority order for a pure-move refactor, lowest risk first: (1) extract inline tests to `tests.rs` siblings; (2) split `dji.rs`, `cast/transcode.rs`, `projection.rs` along their existing section markers; (3) group flat files into folders with `pub use` shims in `lib.rs`; (4) split `player.rs` last (needs `pub(super)` field/fn visibility); (5) split `tests/integration.rs`, deduplicate helpers (update `release.yml` exclude list and `installer/README.md`).
