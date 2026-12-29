---
type: Agent Card
title: Platform services
description: Small per-OS services the apps need around playback: sleep inhibition, taskbar progress and buttons, logging, startup timing, document portal, MIME list and Win32 helpers.
tags: [platform, sleep-inhibit, taskbar, logging, timing, portal, mime]
status: active
source_kind: agent-written
timestamp: 2026-12-28T11:42:05+01:00
covers: [windows/src/platform.rs, windows/src/platform/clipboard.rs, windows/src/platform/logging.rs, windows/src/platform/power.rs, windows/src/platform/show_in_folder.rs, windows/src/platform/sleep_guard.rs, windows/src/platform/timing.rs, windows/src/platform/taskbar.rs, windows/src/platform/taskbar/**, windows/src/platform/util.rs, windows/src/platform/util/**, windows/kit/src/platform.rs, windows/kit/src/platform/com.rs, windows/kit/src/platform/hex.rs, windows/kit/src/platform/system.rs, windows/kit/src/platform/util.rs, windows/kit/src/platform/util/**, macos/Sources/Lanterna/platform/Log.swift, macos/ffi/src/logging.rs, macos/ffi/src/logging/**, macos/Sources/Lanterna/platform/SleepInhibitor.swift, macos/Sources/Lanterna/platform/Timing.swift, macos/Tests/LanternaTests/media_session/SleepInhibitorTests.swift, linux/src/platform.rs, linux/src/platform/**]
src_hash: 6e79968151c8
---
PURPOSE: OS-facing helpers that are not UI and not core: suspend or shut down the PC for the sleep timer (`platform::power::Power`, Windows only; `SetSuspendState` and `shutdown.exe /s /t 0`; tests use a recording fake), keep the machine awake while playing, show progress and prev/play/next on the Windows taskbar, write logs, measure startup (`--measure`), resolve Flatpak document-portal paths, keep the desktop MIME list in step with the core's formats, plus small Win32 string/geometry helpers. Each platform has its own implementation; no shared core code.
ENTRY:
- Sleep: Windows `SleepGuard` (created in `sync_integrations`, windows/src/app/integrations.rs); Linux `Inhibitor::start` (platform/inhibit.rs); macOS `SleepInhibitor.update` (called from `AppDelegate.updateSleepInhibitor`).
- Clipboard (Windows): `clipboard::{read,write}` handles UTF-16 text, used by Paste Address and Copy Statistics.
- Taskbar (Windows only): `Taskbar::new` + `Taskbar::update(ThumbState)` from `sync_integrations`; button clicks → `App::on_thumb_button`.
- Logging: Windows `logging::init(data_dir, verbose)`, Linux `logging::init()`, macOS `initLogging()` (UniFFI,macos/ffi/src/logging.rs, first line of main.swift; stderr like Linux) for the `log` lines of core and the bridge, and `Log.error` for the app's own messages (stderr).
- Timing: `timing::init` first in main; marks `mark_window`, loaded, first frame; `emit` prints the report. macOS `Timing.initOrigin` in main.swift.
- Portal: Linux `portal::host_paths(Vec<PathBuf>)` on every path list from file chooser, drop, open-with (one `GetHostPaths` call for all documents).
- Portal: `portal::is_lent_file_folder` names the folder the portal makes to lend one file, where a new file would not reach the host (the conversion asks for another folder then). The conversion calls `host_paths` off the main thread.
FLOW:
0. Windows `show_in_folder(file)` opens the folder with the file selected (`SHOpenFolderAndSelectItems`) on a thread with COM, separators made `\`. When the shell cannot (a path of 260 UTF-16 units or more, a file that is gone, an error) it opens the nearest ancestor folder it can (`ShellExecuteW` with `explore`); the name is never part of a command line.
1. Playback tick → app computes playing / has_video → hold decision → guard created or dropped.
2. Playback tick → `progress_for` → `ProgressGate::next` → taskbar button progress.
3. `--measure` run → marks → one `LANTERNA_TIMING {...}` stdout line + `timings.log`.
DATA:
- Hold rule: core `keep_awake` decides for all three (Windows `hold_for_profile`, Linux `wanted_flags`, macOS `SleepInhibitor.hold`), photos and slideshows included (features/image-mode): video playing → screen + system; audio playing → system only; paused/stopped/ended → nothing. The same answer (screen + system, or a cast) tells the file conversion that a video plays (features/file-conversion). Linux adds suspend-only hold for the whole cast.
- Windows `Progress`: None (no media, ended, unknown/zero duration, non-finite), `Normal(‰)` green while playing, `Paused(‰)` yellow.
- Files: Windows `<data dir>/lanterna.log` (opened on first message, trimmed at `MAX_BYTES` 512 KiB; warn/error, everything with `--verbose`); `timings.log` next to the exe on Windows and macOS (macOS `LANTERNA_TIMINGS_LOG` overrides), `~/.local/share/Lanterna/timings.log` on Linux.
CONTRACT:
- `LANTERNA_TIMING` line format, values not reached = -1, same origin meaning on all three (process creation, kernel start time).
- Linux and macOS `LANTERNA_LOG=error|warn|info|debug|trace`; default warn (macOS has no `--verbose`). Both stderr loggers drop HTTP/TLS crate lines (`is_wire_log`).
- Windows taskbar button ids `BUTTON_PREVIOUS/PLAY_PAUSE/NEXT`; `APP_USER_MODEL_ID = "Lanterna.Player"` (windows/src/platform/util.rs).
- windows/kit/src/platform/system.rs: `system_tool`/`system32` (system programs by full path, never by bare name; the folder comes from `GetSystemDirectoryW`, not from the environment) and `FIREWALL_RULE_NAME`, shared by the app and Setup.
- windows/kit/src/platform: `Apartment` (COM init guard), `encode_hex` (hex.rs is `#[path]`-included by windows/setup/build.rs, so it stays dependency-free), `utf16`/`wide`, `Rect` (core's, re-exported), language getters re-exported from kit i18n. Used by app and installer.
RULES:
- Windows `SetThreadExecutionState` is per thread: guards counted in thread-local `HELD`, applied state is the sum; create and drop on the UI thread.
- Linux inhibit holds again after a refused open (the file that plays stays; `Update::OpenFailed` with `keeps_file`).
- Linux inhibit through `GtkApplication::inhibit` (session manager, desktop portal in sandbox: no extra Flatpak permission); flags the session refuses are not asked again until what is wanted changes; closing the window releases and blocks new holds. Audio keeps only suspend, like mpv's `stop-screensaver`.
- macOS: libmpv's render API leaves sleep to the embedder → app holds `ProcessInfo.beginActivity`: playing video = `.idleDisplaySleepDisabled` + `.idleSystemSleepDisabled`, playing audio-only = `.idleSystemSleepDisabled` (display may sleep), paused/ended/closed nothing (`SleepInhibitor.hold(for:)`, tested).
- Taskbar: state change sent at once; value-only change at most every 500 ms (`PROGRESS_INTERVAL`); `ProgressGate::reset` when the shell recreates the button (`register_messages`, `is_button_created`); button `HICON`s render from the shared `Icon` vector paths (`SkipPrevious`, `PlayArrow`/`Pause`, `SkipNext`) via Direct2D `ID2D1DCRenderTarget` + `GdiFlush`, keeping premultiplied BGRA pixels in a 32-bpp DIB and an alpha-derived WORD-aligned 1-bpp mask.
- Linux logger never writes HTTP/TLS crate lines (`is_wire_log`): at debug level they include headers with the translation API key.
- Linux portal: only paths under the document portal mount (`/run/flatpak/doc`, `/run/user/<uid>/doc`) touch the bus, in one call with a short timeout, main thread; any failure keeps the original path. Why: in the sandbox an exported file sits alone in its folder, so folder playlist and neighbouring subtitles would be lost.
- Linux mime.rs (test-only): `MIME_BY_EXTENSION` must cover every extension of `lanterna_core::media::formats` or list it in `NO_MIME_TYPE`; tests also check the .desktop file and AppStream metainfo list exactly the table's types. Camera video extensions `insv`, `osv` and `360` use the shared MP4 MIME entry; picture extensions `insp`, `mpo` and `jps` use `image/jpeg`, `apng` `image/png`, `rwl` the Panasonic raw type. `NO_MIME_TYPE` holds rare containers and `blend`. Types shared-mime-info lacks (`ply`, `fbx`, `usd*`, `pam`, `jls`, `dpx`, `dcs`) are declared in `data/<app id>.xml`, which the tests hold to the table. The table covers video, audio, picture and 3D extensions of the core. The running app reads the .desktop itself (see features/media-session).
  Per platform (why):
- `set_iconic_preview` uses DWM iconic representation and disables Peek for unpreviewable network sources. Progress hides while that representation is active.
- The user's known folders on Windows (app and installer) come from `lanterna_kit::util::known_folder`.
- linux/src/platform/screen_reader.rs tells whether Orca runs, for the auto-hide rule (features/controls-bottom-bar).
- Taskbar thumbnail toolbar exists only on Windows (shell feature); its icons are drawn again when the window moves to a monitor with another scale (`Taskbar::set_dpi`). macOS has the Dock menu (in features/media-session); Linux has no equivalent.
- Linux `util.rs` holds the non-Win32 part of the Windows util (`fmt_time` = core `format_clock`, `rotated_size`); macOS has none (Swift formats in views).
- Logging differs: Windows writes a file (GUI app has no console), Linux stderr (Flatpak/journal collect it), macOS stderr; macOS never shows modal alerts, user-visible errors go to the OSD.
- Linux `platform/power.rs`: `Power` trait (`can_suspend`, `can_shutdown`, `suspend`, `shutdown`; the actions take a `done` callback and never block the main loop, with a 120 s timeout because logind may wait for the user to confirm) over logind `org.freedesktop.login1.Manager` through gio, `Can*` asked once and asynchronously (`Power::query`, unknown counts as not available until the answer arrives and the open panel is refreshed); the Flatpak needs `--system-talk-name=org.freedesktop.login1`.
GOTCHAS:
- macOS `SleepInhibitorTests.swift` lives in `Tests/LanternaTests/media_session/` next to Now Playing tests.
- windows/src/platform.rs also declares `associations` (file associations), owned by features/windows-installer.
- Linux `platform/test_support.rs` is test-only helper code.
CHANGE: new hold rule → change core `keep_awake` and its tests, then the app tests; new timing mark → add to all three `timing` modules so reports stay comparable; new Win32 helper shared with installer → windows/kit/src/platform.
SEE: features/media-session, features/windows-installer, features/i18n, system/build-windows
