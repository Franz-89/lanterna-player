---
type: Agent Card
title: Platform parity matrix
description: What differs between the Windows, macOS and Linux apps today, which gaps are open and which differences are by design.
tags: [parity, platforms]
status: active
source_kind: agent-written
timestamp: 2026-12-22T13:10:28+01:00
covers: []
src_hash: e3b0c44298fc
---
PURPOSE: before adding or changing a user-visible feature, know what the other two apps do. Every playback, library, speech, cast and 360 feature of core is meant to behave the same on all three apps; the rows below are the exceptions. Anything not listed is the same behaviour (keys, menus' commands, panels, languages, accessibility, command line, file associations, media sessions).
RULES:
- A listed difference marked "by design" must stay; "open" is a gap a change may close. Closing or opening one means editing the platform apps and this card together.
- The three apps share core, i18n catalogs (`shared/i18n` for all, `linux/i18n` and `macos/i18n` for own keys), key meaning and OSD text; only OS conventions differ.
- Modifier mapping is by design: app commands use ⌘ on macOS and Ctrl on Windows/Linux (open, playlist panel, repeat, settings, zoom 360); 360 look uses Option+arrows on macOS (Ctrl+arrows is Mission Control); screenshot is ⇧⌘S on macOS (Ctrl+S, Print elsewhere); macOS has no F11, Alt+Enter, bare Q or bare Print.
- All three apps are always dark; no theme setting.
GOTCHAS:
- Phone remote differences: Linux asks the same OK/Cancel question as Windows before every start, but has no public-network detection (nothing on Linux reports it; a blocking firewall zone is the user's). Windows has no guard for commands behind a dialog; Linux (and macOS) let only play/pause, seek, volume and mute act behind one and drop the rest; on Linux the Insta360 full-resolution question counts as a file loading, so there every phone command waits for the answer.
- Open gaps (fix on the named platform):
  - Image mode (features/image-mode) is on all three. JPEG XR opens on Windows only: it is the format of Windows HDR screenshots and the system decodes it; elsewhere it would take one more C library (jxrlib) for files that hardly exist there. By design: macOS menu items show no key for Space, Z and R (they would clash with menu key equivalents), and pinch zooms a picture on macOS and Linux only. The zoom factors, zoom message, rotation step, actual-size step and the window-size rule (including after audio and a Custom window shaped by the user) are core's and equal on all three apps; a 360 file opens a window of its panorama's shape on all three. macOS and Linux live checks are open. Linux under software GL (llvmpipe) shows black grid lines on a photo zoomed to a non-integer scale because mpv's default Lanczos scaler misrenders there (plain mpv does the same; other scalers are clean), not an app defect.
  - Open dialog: Linux takes one file (`pick_file` in linux/src/dialogs/ui.rs calls `FileDialog::open`); Windows and macOS take several and make a playlist.
  - Command line: macOS plays only the first file given (macos app/CommandArguments.swift); Windows and Linux make a playlist of all.
  - Phone remote control: all three have the menu entry, panel, session and commands. macOS and Linux ask for consent before each start as Windows does, but have no public-network detection and no firewall flow. Behind a dialog or sheet macOS and Linux act only on play/pause, seek, volume and mute from the phone; Windows has no such guard. The macOS context menu holds the entry only while a file is open, because that menu's Playback submenu is off without one.
  - Series playback and "Mark the intro" (Playback ▸ Series intro, Shift+X; the intro found by sound in the other episodes of the folder) are on all three apps. The intro fingerprint (`media::intro`) is core. macOS shows the clock as `1:05` in "Mark intro end here (started at 1:05)" where Windows writes `01:05`, and its menu bar copy of the start entry carries no ⇧X hint.
  - macOS has no processor-check or CPU-limit rows in Settings: translation needs an Apple chip (`noAppleChip` in macos panels/settings/SettingsRows.swift); Windows and Linux show the processor check.
  - Taskbar/Dock progress on the app icon: Windows only (windows/src/platform/taskbar.rs, ITaskbarList3); macOS has a Dock menu but no Dock tile progress, Linux has no launcher progress.
  - HDR output is explicit only on macOS (EDR in macos/Sources/Lanterna/video/GLRenderer.swift, HDR.swift); Windows and Linux play HDR with mpv defaults and no tone-mapping options.
  - Pinch: macOS pinch toggles full screen on flat video and zooms 360 (InputController.magnify); Linux pinch zooms 360 only; Windows has no pinch handler. On a 360 video the wheel (two-finger scroll on macOS) zooms everywhere, except over the speaker button and volume slider where it stays the volume; Ctrl (⌘ on macOS) zooms there too.
  - Addresses: macOS and Linux both have the dialog, clipboard shortcut and notices. Linux has no link drag because Windows has none either.
  - Passthrough: macOS and Linux both have the setting row and receiver-volume feedback. macOS has no volume media keys; Linux also locks the MPRIS volume while the output is negotiated.
  - Playlist steps carry the active speed. Reopening a file on its own restores its remembered speed. A new file opened from outside the playlist starts at 1×. Core shares these rules. Linux was checked live; macOS live UI verification is open.
  - All three build sibling playlists. Dropped folders are skipped. 360 look by pointer position and the Google Cast protocol are outside the current feature set.
  - Screenshots save the same picture on all three apps (360 view as seen, whole frame or picture with log colors and rotation), except an unturned picture with transparency: Windows saves it over mpv's checkerboard as on screen, macOS and Linux keep the transparency (a turned one has the checkerboard everywhere). A frame the macOS or Linux app draws itself has 8 bits per channel, mpv's own capture 16 for a 10-bit source.
  - Log colors (Video ▸ Log colors, features/log-video): all three apps have the menu and the shared core path. The hook runs in the render API renderer on macOS and Linux with a synthetic log clip; check it with a real log file. Screenshots include the conversion everywhere.
  - GoPro MAX `.360`: core (`render_api`), Linux (`SpherePass` + `shaders.rs`) and macOS (`SpherePass` + `View360.swift` + `GLVideoLayer.swift`) now implement the EAC cubemap view (the 3K mode and GPMF levelling are not implemented on any platform). The host GLSL shaders (macOS GLSL 150 and Linux GLSL 150 / GLES 3.00) were compiled and rendered offscreen on Windows against `core/shaders/equirect.glsl`; the Linux crate and Swift package were not compiled or run on real macOS/Linux machines here (check in CI and on-device).
- Differences by design:
  - Updates: Windows only (windows/src/updates, features/windows-updates); macOS ships a dmg; the Linux Flatpak updates from Lanterna's signed Flatpak repository through Flatpak itself (system/build-linux); the auto-update setting and rows exist only on Windows.
  - Cast firewall and public-network prompts: Windows only (windows/src/cast/firewall.rs, Defender Firewall); macOS and Linux need none.
  - Casting an address: macOS and Linux disable the cast menu entry and button while an address plays (the TV cannot be given a stream the app does not serve, so it only fails); Windows still offers it.
  - Always on top: unavailable on Wayland, so Linux shows a hint (`pip_keep_on_top_hint`, linux/src/pip/ui.rs) and PiP is not pinned; the app cannot read or set its window position on Wayland, so Linux saves size and maximised state only, x/y stay 0 (linux/src/window/geometry.rs).
  - Window chrome: Windows uses the native caption and has no in-window top bar nor menu bar (context popup, taskbar thumbnail buttons); macOS has a custom top bar (TopBarView.swift), a full menu bar and a Dock menu; Linux has a libadwaita header bar (hidden in full screen and PiP) with a menu button and F10.
  - Several files picked in a file manager: Windows merges separate rapid launches into one playlist (`OpenBurst`, windows/src/video/engine.rs); the Linux `.desktop` has `Exec=lanterna %U`, so the file manager hands all selected files to one process and no merge is needed.
  - Single instance: Windows tags the window and forwards files (windows/src/app/single.rs); Linux uses GApplication; macOS relies on LaunchServices.
  - Video surface: Windows embeds mpv in a native window (`wid`), macOS and Linux use the libmpv render API; Linux can switch to dmabuf offload with `LANTERNA_VIDEO=offload` (linux/src/video.rs).
  - Media sessions: SMTC (Windows), Now Playing (macOS), MPRIS (Linux): same feature, other OS API.
  - Sleep inhibition: a playing video keeps the display awake on all three (Windows `Hold::Display` in windows/src/platform/sleep_guard.rs, macOS platform/SleepInhibitor.swift, Linux idle+suspend in linux/src/platform/inhibit.rs); a playing audio file holds only the system awake (display may sleep) on all three; paused holds nothing; casting holds the system awake on all three.
  - macOS-only strings `mac_*` (menu bar, Mac wording) and Linux-only keys (`menu_button`, `pip_keep_on_top_hint`, `seek_value`, `cast_no_ffmpeg`, `output_device_*`, `translation_local_unavailable`).
  - OSD and notice pills are 760 wide at most on all three (`OSD_W`).
CHANGE: new user-visible feature → core first, then one app each; if one app lags, add its row here under open gaps, with the file to touch. Check parity by comparing the menus, key tables (windows/src/input/table.rs, macos KeyBindings.swift, linux/src/input/bindings.rs) and i18n key usage across the three apps. Manual checks that need a person and devices are in docs/user-checks.md.
SEE: domain/glossary, domain/lifecycles, features/input-shortcuts, features/shortcuts-panel, features/menus, features/window-management, features/windows-updates, features/cast-ui-windows, features/video-render-windows, features/video-render-macos, features/video-render-linux
