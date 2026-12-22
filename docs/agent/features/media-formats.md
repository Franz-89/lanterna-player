---
type: Agent Card
title: Media formats
description: Which files Lanterna treats as video, audio or subtitles by extension, and the small shared helpers that sit next to it (menu command rules, screenshot names, text templates).
tags: [core, media, formats]
status: active
source_kind: agent-written
timestamp: 2026-12-22T14:03:46+01:00
covers: [core/src/media.rs, core/src/media/formats.rs, core/src/media/formats/**, core/src/media/commands.rs, core/src/media/profile.rs, core/src/common.rs, core/src/common/text.rs, macos/Sources/Lanterna/platform/MediaFiles.swift]
src_hash: 38b1d55c42da
---
PURPOSE: one list of media extensions for all apps (open dialogs, drag and drop, folder playlists, file associations), one `MediaKind` rule, and the platform-independent rules for what the playback menu offers. Keeps the three apps from drifting.
ENTRY: core/src/media/formats.rs `kind_of_path`, `is_media_file`, `is_video_file`, `is_audio_file`, `is_image_file`, `VIDEO_EXTENSIONS`, `AUDIO_EXTENSIONS`, `IMAGE_EXTENSIONS`, `SUBTITLE_EXTENSIONS`; core/src/media/commands.rs `capabilities`; core/src/media/profile.rs `MediaProfile`; macos/Sources/Lanterna/platform/MediaFiles.swift `MediaFiles`.
FLOW:
1. Callers ask `kind_of_path(path)`: extension lowercased (ASCII) → `MediaKind::Video` if in VIDEO_EXTENSIONS, `Audio` if in AUDIO_EXTENSIONS, `Image` if in IMAGE_EXTENSIONS, else `None` (not media).
2. GoPro MAX `.360` is a video extension and eligible for split playback. Folder playlists (`core/src/library/playlist.rs`) follow `same_group` (features/playlist); `media_kind_from_tracks` (engine/player/media_info.rs) decides the kind of a loaded file from its tracks: image recognised before loading, or only `image` tracks without audio → Image; any video track that is not cover art → Video; else Audio.
3. Menus: each app builds native menus, then calls `capabilities(CommandContext{has_media, profile, is_360, loading, pip, playlist_count})` to enable items.
4. `.mod` is a video extension shared with tracker music: `is_accepted_media_file` and `Player::open` accept it only when the file starts with an MPEG program stream pack header (`is_mpeg_ps_mod`), so folder playlists, multi-file selections and drops skip tracker files and a direct open is refused (`OpenRefused`). The `.moi` aspect companion is not read: 16:9 flags in `.mod` are not corrected.
5. Unsupported camera RAW (`.r3d`, `.ari`, `.arx`, `.crm`, `.braw`) is not a media extension. `unsupported_raw_maker` (extension plus a header signature, except `.braw`: extension alone, its container layout varies) names the maker; header probes read regular files only; `Player::open`/`open_files` then fail with `CoreError::UnsupportedRaw{maker}` (also `is_open_refused`), and each app shows the `error_unsupported_raw` notice (features/osd, features/i18n) while playback stays untouched.
DATA:
- `MediaKind`: Video, Audio, Image (still and animated; animation is a detail of the loaded file, `MediaInfo.image`). There is no playlist-file kind. `MediaProfile` has one row per kind; `for_info` adds play/pause, click and frame step to animations and the timeline to long ones.
- Video list includes camera files `insv`, `osv`, `lrv` (see features/camera-formats) and Matroska 3D `mk3d`; audio list includes `mka`, `caf`, `dsf`, `dff`.
- Subtitle list: srt, ass, ssa, sub, vtt, sup, smi, idx. Only the "load subtitles" pickers use it.
- `SPEEDS` = 0.5, 0.75, 1.0, 1.25, 1.5, 2.0 and `ROTATIONS` = 0, 90, 180, 270 (clockwise) are the fixed submenu choices.
CONTRACT:
- Consumers of the lists: windows/src/dialogs/picker.rs (open dialog), windows/setup/src/registry.rs (file associations written at install; windows/installer/test-install.ps1 reads the same constants), linux/src/dialogs/open.rs and linux/src/menus/ui.rs (filters), macOS through UniFFI `video_extensions`, `audio_extensions`, `subtitle_extensions`, `media_kind_of_path` (macos/ffi/src/functions.rs) → `MediaFiles.videoExtensions` etc. for the open panel's `UTType` filters and `MediaFiles.request` (single file = folder playlist, several = explicit playlist via `prepareOpenFiles`).
- `capabilities` consumers: windows/src/menus/menu/build.rs, linux/src/menus/build.rs. macOS calls it through UniFFI `command_capabilities` from macos/Sources/Lanterna/menus/MenuRules.swift.
- Screenshot naming helpers `screenshot_base`, `screenshot_name`, `screenshot_path` live in formats.rs; features/screenshots uses them.
- `common::text::format_template(template, values, TemplateMode)` fills `{name}` placeholders of interface texts: `SinglePass` (Windows kit, Linux) copies values verbatim and never rescans them; `Sequential` (macOS FFI `strings.rs`) replaces per value in order.
RULES:
- Local file filtering is by extension. Direct HTTP(S) addresses are demuxed by mpv without an extension gate. Adding a format = adding the lowercase extension to the right list; every app and the installer pick it up from there.
- Extensions are stored lowercase without the dot; comparison ignores ASCII case.
- `MediaProfile` = one row per kind with the abilities that depend on the kind (subtitles, seek preview, screenshot, PiP, frame step, click to pause, aspect, fill, rotate, 360, log colors, speech, series, auto-hide). Apps store the profile of the loaded file (`for_info`) and gate a feature on its field, never on the kind. The audio flag of each app only means "compact audio layout" (features/audio-mode). `Default` (empty window) rules nothing out: `has_media` does.
- `capabilities` = profile field && `has_media`; `log_colors` needs media, settled (not loading) and a video profile; `fill_screen` and `rotate` also need flat (not 360) and settled (not loading) media; `shuffle` needs >1 playlist entry; `playlist` is off in PiP.
- Linux desktop file MimeType lists mime types, not extensions: insv, osv, lrv and 360 are offered through the shared video/mp4 type, and extensions without a shared type do not offer Lanterna from the file manager (macOS registers insv and osv document types in Info.plist; Windows associates every extension of the three lists). Pictures: the table also maps every `IMAGE_EXTENSIONS` entry, and all three platforms only offer Lanterna for them, never as the default.
GOTCHAS:
- A new extension must also be mapped on Linux (`linux/src/platform/mime.rs`, `.desktop` MimeType, metainfo) and macOS (Info.plist `CFBundleDocumentTypes`) by hand; only Windows follows the core lists automatically. The Linux and macOS tests fail when a list drifts.
- A file mpv cannot play but whose extension is listed opens, then fails at load (`OpenRefused`/error event); a playable file with an unlisted extension is not selectable in pickers or playlists.
- `common.rs` re-exports helpers for several features (`write_atomic`, `sweep_stale_tmp`, download, resume rule, window geometry); only `text` is owned by this card.
CHANGE: new extension → formats.rs lists (+ tests in formats/tests.rs) → Linux `.desktop`, macOS `Info.plist` if the type should be offered by the OS. New menu rule → commands.rs `CommandContext`/`CommandCapabilities`, then each app's menu build. New ability that depends on the kind → a `MediaProfile` field. Verify: `cargo test -p lanterna-core media::`.
SEE: features/log-video, features/network-playback, features/camera-formats, features/playlist, features/menus, features/screenshots, features/tracks-subtitles, features/i18n, integrations/uniffi-bridge, features/playback-engine
