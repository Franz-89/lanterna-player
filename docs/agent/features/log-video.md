---
type: Agent Card
title: Log video colors
description: Conversion of log-recorded camera video (S-Log3, V-Log, D-Log, Apple Log, user .cube) to Rec.709 by a mpv hook shader, chosen per file from the Video menu.
tags: [video, color, log, lut]
status: active
source_kind: agent-written
timestamp: 2026-12-22T08:34:43+01:00
covers: [core/src/media/log_video.rs, core/src/media/log_video/**, core/src/engine/player/log_colors.rs]
src_hash: fb5000e23a19
---
PURPOSE: footage shot in a camera log curve looks flat and grey; the user picks the camera format (or a .cube file) in Video > Log colors and the picture is shown in Rec.709. One choice at a time, remembered per file, never automatic. Video files only (`MediaProfile::log_colors`).
ENTRY: `Player::set_log_colors` / `Player::log_colors` (`core/src/engine/player/log_colors.rs`); `LogColors` (Off, Profile(`LogProfile`), Lut(path)) in `core/src/media/log_video.rs`; menus in `windows/src/menus/menu/build.rs`, `linux/src/menus/build.rs`, `macos/Sources/Lanterna/menus/MenuModel.swift`.
FLOW:
1. Menu action → `set_log_colors(choice)` on the engine worker (Windows `App::set_log_colors`, Linux `Controller::set_log_colors`, macOS `PlayerController.setLogColors`).
2. `Shared::show_log_colors` → `shader::builtin(profile, SourceRange)` or `shader::lut(&Cube)` text → `cache::store` (`<data dir>/log-shaders/<fnv1a64>.glsl`, atomic write, newest 12 kept, never the hook in use, stale `.tmp` leftovers swept) → `Shared::edit_shader_list`: `glsl-shaders` read and written back as a node array under one lock (Log hook first; the 360 shader in `level.rs` uses the same function, so paths keep every character).
3. Same step: `vf add @lanterna-log:format=primaries=bt.709:gamma=bt.1886:light=display:sig-peak=1` retags the picture as Rec.709, so file tags (bt709, bt2020, hlg, pq) cause no second tone mapping (mpv 0.41 keeps the HLG/PQ light and peak unless they are named; 0.42 resets them).
4. Off → hook and filter removed. Error → hook list and filter both back to the previous state, `Err` returned (menus show `log_colors_lut_error`). A failed load (`EndFileReason::Error`) clears both.
5. Load: `restore_log_colors` (from `on_preloaded`) applies the remembered choice for videos only; a missing or bad .cube → plays without it, `on_log_colors_unavailable(file, reason)` after `on_file_loaded`.
6. `sync_log_range` runs on every change of `video-params/colorlevels`, `pixelformat` and `hw-pixelformat`: an unknown range (`auto`) is left alone; a built-in hook written for another range or depth is replaced. The variant starts at limited, 10 bit for each load (not inherited from the previous file).
7. `set_log_colors_for_load(loaded_at, ..)` / `set_log_colors_for_generation(..)` drop a choice made for a file that was replaced (menu actions and file dialogs capture the load first). `Player::log_colors()` is the choice on the picture now; the remembered one stays in the resume store (a missing table reads Off, picking it again loads it).
DATA: `ResumeEntry.log_colors` (`LogColors::id()`: `off` is not stored, profile id `slog3`, `slog3cine`, `vlog`, `dlog`, `applelog`, or `lut:<path>`); unknown ids load as text and read as Off. State in `Shared.log` (`LogApplied`).
CONTRACT: `LogProfile::ALL` order = menu order; `LogProfile::label()` names are the makers' own, not translated. `convert(profile, signal)` is the CPU reference of the shader. UniFFI: `Player.log_colors()`, `Player.set_log_colors(id) -> Option<String>` (reason), `log_color_formats()`, listener `on_log_colors_unavailable`. i18n keys `menu_log_colors`, `log_colors_off`, `menu_log_colors_lut`, `lut_files`, `load_lut_title`, `osd_log_colors`, `log_colors_lut_error`, `log_colors_lut_missing`, `log_colors_lut_not_found` (the apps' words for an empty reason: `reason_of` returns "" when the .cube file is not there, so no system error text is shown).
RULES:
- Built-ins are analytic GLSL generated from the constants in `curves.rs` and `gamut.rs`, one path for all platforms: curve decode per channel → 3x3 gamut matrix to Rec.709 (from published primaries) → negatives compressed toward luma → tone curve (`rec709::tone`: rational shoulder reaching 1 only at the cameras' clip point, slight toe; 18 % grey → signal 0.43, 90 % white → 0.80; 65 % of it follows the brightest channel to keep hue, saturation drops up to 50 % only between scene light 4 and 30) → Rec.709 OETF → clamp. No maker LUT is included or copied.
- `image-lut` works only in `vo=gpu-next`; the render API renderer (macOS, Linux) ignores `lut` and `image-lut` but runs user hook shaders, so a hook is the one mechanism. The user .cube goes in as a texture (`rgba16`, 3D `SIZE n n n`, 1D as `n 1`) inside a hook.
- Reference values tested: S-Log3 CV 95/420/598 for 0/18/90 %, V-Log 128/433/602, D-Log 95/408/586, Apple Log 18 % = 0.48827. D-Log M has no published curve: only through the user's .cube.
- Cameras store `signal = code / maximum code` whatever range the file declares. mpv expands limited-range files, so the built-in limited variant undoes it with the real depth (`(16*2^(b-8) + 219*2^(b-8)*p) / (2^b-1)`: 8-bit `(16+219p)/255`, 10-bit `(64+876p)/1023`); the full variant does not. Depth comes from the pixel format name (`bits_of_pixel_format`; hardware surface names are ignored).
- A user .cube takes the picture as mpv delivers it (0..1 after range expansion), so an identity table changes nothing in any range or depth. Entries go in as rgba16 after an affine map of the table's value range, undone in the shader, clamped after sampling (values below 0 or above 1 survive interpolation). The domain scale is computed in double precision; a domain that is too narrow or wide is refused.
- `.cube` parser (`cube.rs`) bounds: opened non-blocking and checked as a regular file on the handle (a pipe or device is refused), at most 4 tokens read per line, file ≤ 32 MiB, 3D size 2..=65, 1D size 2..=16384; BOM, CRLF, comments, TITLE, DOMAIN_MIN/MAX; malformed → `CubeError` with line number before mpv sees it.
- Both Sony gamuts are offered: S-Gamut3 and S-Gamut3.Cine differ visibly on saturated greens and subtly on skin.
GOTCHAS:
- Windows screenshots (`screenshot-to-file ... video`) include the hook and show Rec.709 signal values (no display transfer). On macOS and Linux the host draws the frame for the file, with the hook (features/screenshots). Seek-preview thumbnails (headless mpv) and cast (ffmpeg) are unconverted.
- Until mpv reports the range and pixel format of a load, the hook is the limited 10-bit variant; the first frame can show it.
- The hook works at once, the retag filter only with the next frame it passes; paused at the end of a file mpv decodes the last frame again, which takes some tenths of a second with the picture half converted. `Player::wait_for_log_colors` ends when the filter's output is there.
- `FILTER` falls back to `max-luma=203` for an mpv without `sig-peak`.
- macOS: `PlayerController.setLogColors` calls `waitForLogColors` before it reports, else the output is chosen from the old curve and stays wrong on a still frame. `GLRenderer` reads `video-out-params/gamma` (after the retag) and re-decides the output when the conversion changes, so an HLG/PQ clip converted to SDR leaves EDR.
- Texture format name is `rgba16` (unorm); `rgba16f` is not recognised.
CHANGE: new camera format → `LogProfile` variant (`curves.rs` constants with source, `gamut.rs` primaries if new, `shader.rs` decode), `ALL`, ids, i18n none (label is a name), reference test in `core/src/media/log_video/tests.rs`; verify `cargo test -p lanterna-core --lib log_video` and `cargo test -p lanterna-core --test rendering log` (Windows, real window; checks grey-card values, range variants, per-file memory, bad .cube, hw decoding kept).
SEE: features/menus, features/resume-recent, features/video-360, integrations/libmpv-render, features/thumbnails, features/playback-engine, features/i18n, domain/parity-matrix
