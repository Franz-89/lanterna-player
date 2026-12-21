---
type: Agent Card
title: Platform parity matrix
description: What differs between the Windows, macOS and Linux apps today, which gaps are open and which differences are by design.
tags: [parity, platforms]
status: active
source_kind: agent-written
timestamp: 2026-12-21T15:21:21+01:00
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
- Open gaps (fix on the named platform):
  - Linux still uses hand-drawn Cairo icons and fixed width tiers (`linux/src/controls/layout.rs`). Windows and macOS use the redesigned single-row `60` DIP bar with shared Material Symbols Rounded paths (`shared/icons/material/`), transport cluster always shown (`Previous`/`Next` dimmed when unavailable), collapsible hover/focus volume slider, clickable `Elapsed`/`Total` labels, subtitle underline, Picture-in-Picture and gear buttons, and the narrow-window hiding order. On macOS the gear panel has no Sleep timer row and no secondary subtitles page (those features are not on macOS yet).
  - Windows and macOS default the compact audio window to 660 with a 432 minimum and a single-row audio bar. Linux uses a two-row audio bar with a 440 default and 360 minimum.
  - Windows and macOS video and audio sliders let the pointer reach 130 % using a boost segment after the 100 % gap. Linux pointer sliders reach 100 %; its keys and wheel can reach 130 %. Linux also exposes the full local range through AT-SPI.
  - Windows has the settings gear glass panel (anchored bottom-right `12` DIP above the bar, with Speed, Subtitles, Audio when >1 track, Chapters when chaptered and Sleep timer in-place sub-panels, keyboard navigation, UIA Menu/ExpandCollapse); Linux opens the existing settings panel instead; macOS has the panel without the Sleep timer row and without secondary subtitles (those features are not on macOS yet).
  - Windows shows `"Name (key)"` delayed button tooltips (`bar_tooltip_with_key` + `input::BINDINGS`) and macOS now does too; Linux does not.
  - macOS and Linux lack the Playback menu entry, QR/link/code panel, connected-phone list and phone session start, stop and exit integration. They expose no localized browser remote, playback or playlist commands, track and speed selection, full-screen control, skip prompts, thumbnails or live state over SSE. Core owns the browser assets and authenticated LAN protocol. Platform permission integration follows each OS.
  - macOS and Linux lack the Windows Subtitles ▸ Appearance and primary Delay submenus.
  - macOS and Linux lack secondary track selection, independent delay and position, per-file secondary memory and the translation source toggle. Core owns the secondary track and overlay lift.
  - macOS and Linux lack audio synchronization UI, including the persistent percentage indicator, localized refusal reasons, cancel, remembered synchronized selection and undo. Core exposes alignment through the `subtitle-sync` feature.
  - Series playback is Windows only: macOS and Linux lack the skip button and key (X), the next-episode countdown button with Enter/Esc, the sleep timer (T, menu submenu, suspend/shut-down countdown, volume fade), the settings rows "Skip intro and credits" / "Next episode automatically", the "S01E04 · Title" playlist labels and "Mark the intro" (Playback ▸ Series intro, Shift+X; the intro found by sound in the other episodes of the folder). Core already owns episode recognition and folder ordering (`library::series`, used by `FolderPlaylist::for_file`), chapter classification, `SkipTracker`, `NextEpisode` and `SleepTimer`, so both apps get episode order now and need only UI (features/series-playback). The intro fingerprint (`media::intro`: mark, search, per-file answers, `SkipTracker::add_segment`) is core too and needs only the menu entries, the worker thread and the bundled ffmpeg path.
  - macOS and Linux open an explicitly selected Insta360 LRV directly. Windows offers full resolution when a complete original is beside it (`windows/src/video/engine.rs`, `windows/src/dialogs/open_files.rs`).
  - macOS cuts a notice wider than `OSD_W` on one line (macos/Sources/Lanterna/controls/OSDView.swift, `byTruncatingTail`); Windows and Linux wrap it onto up to 3 lines (`notice::pill_height`).
  - macOS has no Menu key / Shift+F10 for the context menu (macos/Sources/Lanterna/input/KeyBindings.swift; Windows `Topic::Focus` in windows/src/input/types.rs, Linux linux/src/input.rs have them). Mouse right/Ctrl-click works.
  - macOS has no processor-check or CPU-limit rows in Settings: translation needs an Apple chip (`noAppleChip` in macos panels/settings/SettingsRows.swift); Windows and Linux show the processor check.
  - Taskbar/Dock progress on the app icon: Windows only (windows/src/platform/taskbar.rs, ITaskbarList3); macOS has a Dock menu but no Dock tile progress, Linux has no launcher progress.
  - HDR output is explicit only on macOS (EDR in macos/Sources/Lanterna/video/GLRenderer.swift, HDR.swift); Windows and Linux play HDR with mpv defaults and no tone-mapping options.
  - Pinch: macOS pinch toggles full screen on flat video and zooms 360 (InputController.magnify); Linux pinch zooms 360 only; Windows has no pinch handler. On a 360 video the wheel (two-finger scroll on macOS) zooms everywhere, except over the speaker button and volume slider where it stays the volume; Ctrl (⌘ on macOS) zooms there too.
  - macOS and Linux lack the Windows Open Address dialog, clipboard shortcut, address recents entry flow, localized input error and network-specific notice. Core shares the address length limit, restricted protocols, network timeout and seek/preview eligibility. The generic error callback is available to both adapters.
  - macOS and Linux lack the passthrough setting row and receiver-volume menu/OSD/UIA feedback. Core owns the option and reports negotiated output.
  - macOS and Linux lack the glass Statistics panel, once-per-second refresh, clipboard report and shortcut. Core exposes the snapshot and redacted source label.
  - Playlist steps carry the active speed. Reopening a file on its own restores its remembered speed. A new file opened from outside the playlist starts at 1×. Core shares these rules. macOS and Linux live UI verification is open.
  - All three open local file selections and build sibling playlists. Dropped folders are skipped. 360 look by pointer position and Google Cast are outside the current feature set.
- Differences by design:
  - Updates: Windows only (windows/src/updates, features/windows-updates); macOS ships a dmg; the Linux Flatpak updates from Lanterna's signed Flatpak repository through Flatpak itself (system/build-linux); the auto-update setting and rows exist only on Windows.
  - Cast firewall and public-network prompts: Windows only (windows/src/cast/firewall.rs, Defender Firewall); macOS and Linux need none.
  - Always on top: unavailable on Wayland, so Linux shows a hint (`pip_keep_on_top_hint`, linux/src/pip/ui.rs) and PiP is not pinned; the app cannot read or set its window position on Wayland, so Linux saves size and maximised state only, x/y stay 0 (linux/src/window/geometry.rs).
  - Window chrome: Windows uses the native caption and has no in-window top bar nor menu bar (context popup, taskbar thumbnail buttons); macOS has a custom top bar (TopBarView.swift), a full menu bar and a Dock menu; Linux has a libadwaita header bar (hidden in full screen and PiP) with a menu button and F10.
  - Single instance: Windows tags the window and forwards files (windows/src/app/single.rs); Linux uses GApplication; macOS relies on LaunchServices.
  - Video surface: Windows embeds mpv in a native window (`wid`), macOS and Linux use the libmpv render API; Linux can switch to dmabuf offload with `LANTERNA_VIDEO=offload` (linux/src/video.rs).
  - Media sessions: SMTC (Windows), Now Playing (macOS), MPRIS (Linux): same feature, other OS API.
  - Sleep inhibition: a playing video keeps the display awake on all three (Windows `Hold::Display` in windows/src/platform/sleep_guard.rs, macOS platform/SleepInhibitor.swift, Linux idle+suspend in linux/src/platform/inhibit.rs); a playing audio file holds only the system awake (display may sleep) on all three; paused holds nothing; casting holds the system awake on all three.
  - macOS-only strings `mac_*` (menu bar, Mac wording) and Linux-only keys (`menu_button`, `pip_keep_on_top_hint`, `seek_value`, `cast_no_ffmpeg`, `output_device_*`, `translation_local_unavailable`).
  - OSD and notice pills are 760 wide at most on all three (`OSD_W`).
CHANGE: new user-visible feature → core first, then one app each; if one app lags, add its row here under open gaps, with the file to touch. Check parity by comparing the menus, key tables (windows/src/input/table.rs, macos KeyBindings.swift, linux/src/input/bindings.rs) and i18n key usage across the three apps. Manual checks that need a person and devices are in docs/user-checks.md.
SEE: domain/glossary, domain/lifecycles, features/input-shortcuts, features/shortcuts-panel, features/menus, features/window-management, features/windows-updates, features/cast-ui-windows, features/video-render-windows, features/video-render-macos, features/video-render-linux
