# Lanterna for Windows: specification

The Windows player: a native Rust executable (`windows/`, binary `lanterna.exe`) built on `lanterna-core`, with its interface drawn directly through Win32, DirectComposition, Direct2D and DirectWrite. The shared product rules (layout, behaviour, shortcuts, visual identity) are described once in the agent cards; this file records what is specific to Windows and why. The agent cards in `docs/agent/` (`features/`, `system/`, `integrations/`) hold the details; they are named below. Build and packaging: `docs/agent/system/build-windows.md`.

## Goals

- A fast, quiet video player: dark, minimal, the video is the interface and controls appear only when needed. Windows 10 and 11 are supported; Windows 11 touches (Mica backdrop, rounded corners) are applied only when the system has them, with fallbacks to `Segoe UI` / `Segoe MDL2 Assets` (`windows/kit/src/theme.rs`, `windows/kit/src/window.rs`).
- Startup speed is a requirement, not a nicety: the window shows quickly on a black background with a dark title bar (no white flash), and the UI thread never waits for mpv. The `--measure` flag prints a `LANTERNA_TIMING` line (and appends it to `timings.log`) so a regression is visible.
- The other two apps copy the Windows look and values: the colours, sizes and animations shared by all three are in `shared/theme/theme.toml`, the rest in `windows/kit/src/theme.rs` (see `docs/agent/features/theme.md`).

## Design choices and reasons

- **Own drawing instead of a UI toolkit.** Each panel (bottom bar, top bar, OSD, empty state, menus, panels) is its own DirectComposition visual with its own surface, so redrawing one does not repaint the others; animations run on a timer only while something moves. The drawing foundation is the `lanterna-kit` crate (`windows/kit`), shared with the installer (`windows/setup`). See `docs/agent/features/drawing-primitives.md`.
- **mpv draws into a child window (`wid`).** The video lives in a child container created with `WS_DISABLED`, so it takes no mouse or key input: the app keeps all input (the core also turns mpv's own bindings off). The reasons and the worker-thread bridge are in `docs/agent/features/video-render-windows.md`. Consequence: dragging the window by the video cannot use `WM_NCHITTEST` -> `HTCAPTION`; the window procedure sends `WM_NCLBUTTONDOWN` with `HTCAPTION` after a small drag threshold instead (`windows/src/window/wndproc.rs`).
- **One worker thread owns the player.** All libmpv calls run on it; core callbacks come back as queued events handled on the UI thread. libmpv is mapped into the process on that thread while the window is created, so the UI never blocks.
- **Panics unwind.** The workspace keeps the default panic strategy (`Cargo.toml`) because the core wraps mpv callbacks and workers in `catch_unwind`: a failing callback must not take the player down. The release profile uses `lto` and `codegen-units = 1`.
- **Application manifest** (`windows/lanterna.manifest`): PerMonitorV2 DPI awareness, long paths, Common Controls v6, Windows 10/11.
- **Bundled media stack.** `windows/build.rs` embeds the manifest and icon and copies `libmpv-2.dll`, FFmpeg's DLLs and `ffmpeg.exe` from `vendor/libmpv/` next to the executable (libmpv loads the FFmpeg DLLs from that folder), plus the licences and `THIRD-PARTY-NOTICES.txt`. Development builds therefore have the same layout as the installed app. Packaging and updates: `docs/agent/features/windows-installer.md`, `docs/agent/features/windows-updates.md`.
- **Window size** follows the "Window size" setting (Half, Original, Double, Custom); how it is applied is in `docs/agent/features/window-management.md`.
- **Subtitles stay above the bar.** While the control bar is visible the subtitles are lifted by the core function `set_subtitle_bottom_inset`; ASS lines with an explicit `\pos` are not moved (`docs/agent/features/controls-bottom-bar.md`).
- **Translation is local only.** Subtitle text never leaves the PC: translation runs in a `llama-server` on `127.0.0.1` with models downloaded after a confirmation. The online services were removed on purpose. Hardware rules and settings: `docs/agent/features/speech-translation.md`; generation: `docs/agent/features/speech-generation.md`.
- **Interface text** comes from `shared/i18n/` in ten languages (`docs/agent/features/i18n.md`).

## Features documented elsewhere

Playback and shortcuts: `docs/agent/features/input-shortcuts.md`, `playback-engine.md`. Panels: `panels-scaffold.md`, `settings-panel-windows.md`, `about-panel.md`, `shortcuts-panel.md`. Audio files: `audio-mode.md`. 360 video: `video-360.md`. Picture-in-Picture: `pip.md`. TV casting: `cast-ui-windows.md`. Accessibility (UI Automation): `accessibility.md`. Media keys, taskbar, single instance, file associations: `platform-services.md`, `media-session.md`, `app-lifecycle.md`.

## Addresses, playback speed and diagnostics

- **Open ▸ Address…** (Ctrl+L) opens a dark dialog with a text field. Ctrl+V in the player opens a copied address directly, including on the empty screen. Windows plays direct HTTP and HTTPS sources, including HLS and DASH. Both input routes accept addresses up to 8 KiB after trimming. Unsupported schemes and oversized addresses show an input error. Address playback and seek previews use a 15-second network I/O timeout and restrict nested streams to the protocols needed for HTTP(S) playback and encrypted HLS. Failed network playback shows a connection notice. YouTube pages and yt-dlp are outside this feature.
- Recents and resume use the exact address as the source identity. Seekable streams with a known duration can resume. Windows uses an iconic taskbar representation for live, durationless and adaptive streams. Adaptive manifests can expose a finite live seek window, so they also omit seek thumbnails. Recent address rows load without thumbnails or background network requests.
- Previous, Next, playlist rows and automatic playlist advance carry the active speed. Reopening a file on its own restores its remembered speed. Opening a new file from outside the playlist starts at 1×. Speed memory works independently of the remember-position setting.
- **Audio to receiver (passthrough)** defaults to off. It requests AC-3, E-AC-3, DTS, DTS-HD and TrueHD passthrough through a compatible HDMI or S/PDIF output. Enabling it suspends dialogue enhancement. When the negotiated output is a bitstream, the Audio menu and volume or mute actions tell the user to adjust the volume on the receiver.
- **Video ▸ Statistics** (Ctrl+I) opens the glass overlay. It reads playback statistics once per second while open. The report includes the source, container, codecs, resolution, frame rate, HDR and Dolby Vision, video/audio bitrate, active decoder, decoder and output frame losses, A/V sync and audio output. The source label omits address credentials, query strings and fragments. **Copy** puts all the displayed fields on the clipboard as plain text.
- For live verification, run with `--verbose` and look in `lanterna.log` for `opening address`, `playback loaded`, `playback speed set`, `audio passthrough setting` and `audio passthrough active`. Use a Windows media bundle built with HTTP(S), HLS, DASH and the S/PDIF muxer.

## Subtitle appearance, second track and audio sync

- **Subtitles ▸ Appearance** groups Size, Dark background and the cast-only ASS style setting when available. The primary Delay submenu shows the current adjustment and the G/H shortcuts.
- **Subtitles ▸ Second subtitle** offers None and the other available tracks, including generated and translated subtitles. The secondary text appears smaller and above the primary. Both rise when the controls appear. The secondary track has independent delay and vertical position controls. Lanterna remembers the track, delay and position for each file.
- While a translation is selected, **Second subtitle ▸ Also show the original** toggles its source track. It works for translations of embedded, external and generated text.
- **Subtitles ▸ Sync with audio** aligns the selected text subtitle with the selected audio track of a local video. Playback continues during the background work. The menu shows progress and offers Cancel. On success Lanterna selects a synchronized SRT copy in the subtitle cache and reports the shift. A variable correction reports its median shift. If the fit is unreliable, Lanterna shows a warning and keeps the selected subtitle.
- Reopening the video restores the synchronized copy. **Undo synchronization** restores the original track and its previous delay. The original subtitle file stays intact. A repeat sync with the same inputs can use the cached result.

## Series: episodes, skip intro, next episode, sleep timer

- **Episodes.** Files named `S01E02`, `1x02`, `Episode 2` (also in the other app languages), `S01E01-E02`, anime-style ` - 02 `, or placed in `Season 2` / `Stagione 03` folders are recognised as episodes. When every file of a folder is an episode, the folder plays in season and episode order whatever the notations; otherwise in natural order. The playlist panel shows `S01E04 · Title`. Years, resolutions and codecs in names are never taken for episodes.
- **Skip button.** Chapters titled intro, opening, recap ("previously on"), credits, ending or preview (in the ten app languages and the usual release spellings; "Chapter 01" or "Capitolo 01" never match) get a **Salta …** button above the controls at the bottom right, even with the controls hidden. Settings ▸ Playback ▸ **Salta intro e titoli**: *Chiedi* (default: the button stays while the chapter plays), *Automatico* (skips after 3 s, with a message and **Annulla** for 8 s), *Mai* (no button). **X** skips the chapter being played, or undoes an automatic skip; elsewhere it says there is nothing to skip. The button is a UI Automation button named after its label and its appearance is announced.
- **Next episode.** When the next file of the playlist is the following episode (same series, next number, or first of the next season), a card "Prossimo: S01E05" with a 10 s countdown appears at the credits chapter, or in the last 15 s. **Riproduci ora** or Enter starts it; **Annulla** or Esc cancels it (in full screen the first Esc leaves full screen, the second cancels the card), the file then ends and playback stays there (also with repeat folder). The card shows a picture of the next episode (a frame at 15 % of the current file's length). Pausing freezes the countdown and a seek away hides the card. No card with Repeat ▸ file or an A-B loop. Settings ▸ Playback ▸ **Prossimo episodio automatico** (default on) turns it off. Not shown for audio, Picture-in-Picture or while casting.
- **Sleep timer.** Menu ▸ Playback ▸ **Timer di spegnimento**, or **T** to cycle off, 15, 30, 60, 90 minutes, end of this file, end of the playlist, off. The action is chosen in the same submenu: pause (default), close Lanterna, suspend the PC, shut the PC down. The volume fades over the last 10 s, or the last 10 s of the file, and the volume is given back when the timer is turned off or the action is pause; the saved volume is never the faded one. Suspend and shutdown always start a 30 s countdown dialog ("Annulla", the default button, and "Esegui ora"; an OSD count each second); Enter, Space, Esc or Annulla keeps the PC on, and a cancel is never overridden by the 30 s running out. The end-of-file timer stops the next-episode card; the end-of-playlist timer plays the files through.
- For live verification, run with `--verbose` and look in `lanterna.log` for `skip: prompt`, `skip: seeking to`, `next episode: card shown`, `next episode: cancelled`, `next episode: playing now`, `sleep timer: set to`, `sleep timer: ended` and `sleep timer: countdown`. The sample episodes come from `tools/make-samples.sh` (`samples/series/`).

## Insta360 previews

Opening an Insta360 LRV explicitly from Explorer, the Open dialog, a drop, Recent files, or Continue watching shows a dark confirmation when the original is in the same folder. A split recording needs both `_00_` and `_10_` files. A single `_00_` file qualifies when it contains two usable lens tracks. **Play at full resolution** opens the `_00_` file. **Keep the preview** opens the LRV. A selection of several files is checked for the entry that starts playing.

An incomplete original leaves the preview as the default without a prompt. Slow-playback fallback, playlist playback and navigation, and automatic startup restoration open previews without prompting.

## Rejected approaches

- **Prototyping the stack first, then keeping only the winner.** Video hosting, overlay composition, input routing through the disabled container, cursor hiding and fullscreen were validated with throwaway prototypes before the production code was written; the prototypes were removed.
- **Modal error boxes.** An unplayable file shows an OSD message and the empty state; modal dialogs are kept for real questions (confirmations).

## Non-goals and constraints

- No UI toolkit (WinUI, WPF, Qt): the interface is drawn by the app itself.
- No debug leftovers or experiments in `windows/src`: structure follows the feature folders shared with the macOS and Linux apps.
- Verification: `cargo build --release`, `cargo test` and `cargo clippy --all-targets` with no warnings; real-input checks with the scripts in `windows/tools/`.
