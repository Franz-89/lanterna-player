# Lanterna — work plan

- Goal: a fast, polished desktop video player built on libmpv, with the features most people need.
- Architecture (option B): shared Rust core + native interface for each system (Windows, then macOS in Swift + AppKit, then Linux in Rust + GTK4, see phase 6).
- Priority: application quality (startup, first frame, smoothness, HDR) before development convenience.
- Windows environment verified on 2026-12-16: Rust 1.100 (MSVC), Visual Studio Build Tools 2026, Windows SDK 10.0.26100. Missing: .NET SDK, libmpv, a tool for extracting `.7z` archives.

## Phase 0 — Preparation

- [x] Choose the name: Lanterna
- [x] Create the folder, git repository, README and `.gitignore`
- [x] Download the libmpv development build for Windows x86_64 into `vendor/` (shinchiro 2026-12-10; MinGW import lib only, so the DLL is loaded at runtime)
- [x] Install the .NET SDK (needed only for the WinUI 3 prototype) and 7-Zip
- [x] Prepare test files in `samples/` (generated with ffmpeg): H.264 1080p, HEVC 10-bit HDR10 4K, MKV with ASS subtitles and two audio tracks, truncated file

## Phase 1 — Windows prototypes

- Purpose: choose the Windows UI technology by measuring, not by intuition.
- In both prototypes mpv draws in its own native window (Direct3D 11, `vo=gpu-next`) and the controls sit in a transparent layer above it.

### 1.1 Win32 + DirectComposition prototype (Rust)

- [x] Win32 window with mpv in a child window (`WS_DISABLED` container, so mouse and keyboard input reaches the main window)
- [x] Overlaid control bar using DirectComposition (`CreateTargetForHwnd` topmost + Direct2D) with fade
- [x] Open the file passed on the command line (double-click)
- [x] Fullscreen without visible flicker
- [x] Window resizing (tested with real dragging; intermediate frames were not captured)
- [x] Clicks on the bar (seek, play) and keyboard shortcuts, tested with real input
- [x] Fixed: the bar sometimes did not reappear after hiding (removed the `SetCursorPos` trick, cursor hidden via `WM_SETCURSOR`, safety check on mouse position); regression test in `prototypes/win32-rs/tools/verify.ps1`

### 1.2 WinUI 3 prototype (C#)

- [x] WinUI 3 window with mpv in a child window (at the bottom of the z-order, XAML above with a custom transparent backdrop)
- [x] Same overlaid control bar, working keyboard and double-click
- [x] Command-line opening and fullscreen (z-order must be reasserted on every `WM_SIZE`)
- [x] Live resizing without flicker (`windows/tools/check-resize.ps1`: captures at ~50 fps of the window only, no white, black or corrupted frames; during playback the video follows the edge with about one frame of delay, at most 24 px at 1000 px/s)

### 1.3 Measurements and decision

- [x] Measure time from launch to first frame for both prototypes (2026-12-16, alternating and sequential runs)
- [x] Check damaged file handling and memory usage
- Development display: HDR supported (up to 1499 nits) but Windows HDR disabled. In SDR the HDR10 video is converted correctly (PQ curve and libplacebo tone mapping, 8-bit P709 output).
- [x] Verify HDR output with Windows HDR enabled (BT.2020/PQ output chain)
- Test on 2026-12-17 with `windows/tools/check-hdr.ps1` (enables HDR, tests, restores its previous state): with Windows HDR enabled mpv automatically switches the swapchain to R10G10B10A2 in `RGB_FULL_G2084_NONE_P2020` (PQ/BT.2020), for both HDR10 and SDR video. HDR10 is adapted to the display's 1499 nits, not converted to SDR. Explicit `target-colorspace-hint` changes nothing (the default is sufficient). To check visually: SDR video brightness with HDR enabled (measured immediately afterward, see below).
- On-screen measurement on 2026-12-17 (`windows/tools/check-sdr-white.ps1`, DXGI capture in linear scRGB, Windows SDR white at 240 nits): with HDR enabled, white in an SDR video in Lanterna is at 238 nits versus 240 for a normal SDR window (−0.8%), so mpv already follows the Windows slider. Mid and dark grays are slightly darker (75% −3.5%, 50% −8.4%, 25% −21%) because mpv applies the BT.1886 video curve instead of the desktop's sRGB curve: this is standard behavior and was left as is. With HDR disabled they match within 0.1%. The display connection is 8-bit (DXGI: "3840x2160 @ 8 bits"), so libplacebo uses 8-bit dithering on the 10-bit swapchain. `hdr-reference-white` adjusts SDR white if needed in the future.
- [x] Choose the Windows technology and record the decision here with the numbers

- Measurements (ms from process creation, median of 7 runs after the first):

| Prototype | File | Window | File loaded | First frame |
|---|---|---|---|---|
| Win32 + DComp (Rust) | H.264 1080p | 50 | 161 | 433 |
| WinUI 3 AOT (C#) | H.264 1080p | 100 | 193 | 522 |
| Win32 + DComp (Rust) | HEVC 10-bit HDR 4K | 66 | 156 | 590 |
| WinUI 3 AOT (C#) | HEVC 10-bit HDR 4K | 102 | 168 | 606 |

- Sizes: Win32 exe 236 KB; WinUI 3 publish folder 265 MB (exe 4.9 MB, WinAppSDK runtime included). libmpv alone is 123 MB in both.
- Between file loaded and first frame, mpv spends 250–450 ms (gpu-next initialization and shader compilation): that is where the greatest room for improvement lies, for both technologies.
- Decision: Windows interface in **Rust with Win32 + DirectComposition**. It is faster (window in half the time, first frame ~90 ms earlier at 1080p), much smaller and uses the same language as the core. WinUI 3 works but requires fragile tricks (transparent backdrop, z-order, cursor). The cost: controls must be drawn by hand, including DPI and accessibility (UI Automation).
- Prototypes in `prototypes/` (do not reuse as production code).

### 1.4 Optimizations to try immediately

- [x] mpv shader cache: first frame from ~385 to ~208 ms (1080p) and from ~533 to ~190 ms (4K HDR) with a warm cache. mpv does not create the folder itself: the application creates it. Enabled by default in the prototype and core
- [x] Compare `vo=gpu` / `vo=gpu-next`: no difference with the cache enabled, keep `gpu-next`. `hwdec=d3d11va`, `d3d11-flip=no` and `video-sync` do not change results beyond measurement noise; `hwdec=no` is noticeably worse at 4K
- [x] Subtitle selection criteria: moved to the core (`tracks` module, preferred languages)
- First startup with an empty cache remains ~420–490 ms: this is the shader compilation cost, paid once per GPU/driver.

## Phase 2 — Rust core (`core/`)

- Full specification in [docs/core-spec.md](../core-spec.md). Dependencies in `core/.cargo-home/vendor` (not versioned): use `CARGO_HOME=core/.cargo-home` to build offline.

- [x] Library crate for controlling libmpv (opening, playback, events, properties)
- [x] Audio and subtitle tracks, speed, chapters, screenshots
- [x] Automatic track selection based on preferred languages (solves the problem of subtitles without a "default" flag)
- [x] Resume from the last position
- [x] Automatic playlist of files in the folder
- [x] Automatic loading of external subtitles
- [x] Settings (TOML file in the user folder)
- [x] Default audio and subtitle languages taken from the Windows language on first launch (`["it", "en"]` on Windows in Italian)
- [x] Preview thumbnails for the seek bar (second mpv instance with `vo=image`, 0.15–0.5 s per thumbnail)
- [x] Test the core with real rendering (`wid` + `gpu-next` + d3d11): `core/tests/rendering.rs` (1080p and 4K HDR10 with d3d11va, 0–1 dropped frames, pause/seeking/frame stepping, 360° with the shader, window released in ~0.2 s)
- [ ] UniFFI bindings for Swift (Windows uses the core directly in Rust)
- [x] Automated core tests (28 unit + 17 integration with real libmpv, clippy without warnings)

## Phase 3 — Complete Windows interface (`windows/`)

- Specification in [docs/windows-app-spec.md](../windows-app-spec.md).

### 3.A App foundation

- [x] Cargo workspace at the root (`core` + `windows`) and `lanterna` crate with manifest, icon and libmpv copy
- [x] Fast startup: libmpv loaded in parallel, black window without flashes, dark title bar; timings no worse than the prototype
- [x] UI layer on DirectComposition (panels, widgets, animations only when needed, icons from system font)
- [x] Main window and final controls: bottom bar, top bar with title, OSD, centered play/pause symbol
- [x] Seek bar with chapters, time tooltip and preview thumbnail
- [x] Per-monitor DPI scaling (verified at 150%)
- [x] Verify other DPI scales and moving between monitors with different DPI (96, 120, 144, 192 DPI and simulated `WM_DPICHANGED`: everything proportional and sharp; with the settings panel open the bar now shrinks to fit the available space)
- [x] Keyboard shortcuts and mouse wheel (table in the specification)
- [x] Empty screen, open file (Ctrl+O) and file drag-and-drop
- [x] Move the window by dragging the video; window size and volume remembered
- [x] Verification with real input, captures and startup measurements
- Measurements 2026-12-16 (median of 7, warm cache): app 226 ms (1080p) and 290 ms (4K HDR) to first frame, prototype 235 and 252 ms. 4K is ~40 ms slower: investigate in 3.B.
- DPI scales and monitor changes verified below.

- [x] Real file drag-and-drop (OLE, CF_HDROP, `windows/tools/check-drop.ps1`): works on the empty screen and over a playing video

### 3.B Windows integrations and menus

- [x] Native dark context menu (tracks, subtitles, speed, aspect ratio, always on top)
- [x] Single instance: double-clicking another file opens it in the existing window
- [x] Media keys and Windows "in riproduzione" panel (SMTC)
- [x] Buttons in the taskbar preview (work; icon appearance not visually verified)
- [x] Playback progress on the taskbar button (green while playing, yellow when paused, none without a duration; updated at most every 500 ms)
- [ ] Visually check the preview button icons and progress on the button (the taskbar is hidden on this PC; script ready: `windows/tools/check-taskbar.ps1`)
- [x] Picture-in-Picture (always-on-top window, I key)
- [x] Essential settings panel (Ctrl+,)
- [x] Accessibility of hand-drawn controls (UI Automation, verified with `windows/tools/verify-uia.ps1`)
- [x] Error message visible for 4 s
- [x] Core: apply settings without restarting (`Player::update_settings`; audio language applies from the next video)
- [x] Core: update the track list after loading an external subtitle (`on_tracks_changed`)
- [x] Core: tracks selected in mpv's `on_preloaded` hook, resume with `start=` on load (no subsequent jump), immediate notification to the interface
- [x] Core: subtitles above the control bar (`Player::set_subtitle_bottom_inset`, the Windows function: moves mpv's `sub-pos`; ASS signs positioned with `\pos` stay in place; the Mac-only function `set_subtitle_bottom_reserve` was removed in step 27)
- [x] Subtitles above the bar: call `Player::set_subtitle_bottom_inset(inset_px, altezza_finestra_px)` when the bar appears or disappears (following its animation) and on resize; inset = bar height + bottom margin + a small gap, in backing pixels, `nil` when hidden
- [x] App name in the "in riproduzione" panel (AppUserModelID `Lanterna.Player` in the program and shortcut)
- [x] Reduced the 4K HDR delay relative to the prototype from ~43 to ~12 ms
- [x] Startup difference relative to the prototype: with LGPL libmpv the app is at 180 ms (1080p) and 185 ms (4K HDR) versus 172 and 178 for the prototype; the 7–10 ms comes from the window adapting to the video size (without adaptation 164 versus 168), not from the interface. Left as is: it is a feature
- [x] Subtitles above the control bar when visible (`sub-pos`, also moves ASS subtitles), return to the bottom when it disappears; `windows/tools/check-subs.ps1`

- [x] Appearance inspired by Liquid Glass (GPT-6.3 Astra): layered translucent glass, edge highlights, precomputed shadows, capsules, amber accent; no video blur (impossible without copying frames); startup unchanged (1080p 209 ms versus 203 for the prototype, 4K 236 versus 218)

### 3.D 360° video

- Request from 2026-12-16. Detection and rendering in the core (shared with macOS), interaction in the interfaces.
- GPU rendering with an mpv GLSL shader (equirectangular → perspective), parameters updated live; no CPU `v360` filter.

- [x] Core: detect spherical metadata (MP4 `sv3d`/`st3d`, MKV Projection/StereoMode, Google XMP) and stereo layout
- [x] Core: projection shader, view state (direction, tilt, field of view) and API to change it; manual activation for files without metadata
- [x] 360° test videos (equirectangular, mono and top-bottom) generated by `tools/make-samples.sh`, with metadata
- [x] Windows: drag to look around with inertia, Ctrl+wheel and Ctrl+plus/minus for zoom (the wheel remains volume), Ctrl+arrows, R to reset, compass, menu item, accessibility
- [x] Verification: smooth 4K dragging (0 dropped frames in 3 s of dragging), unchanged startup times for normal videos (197 versus 196 ms)
- [x] Investigate player freeze when an accessibility client reads the context menu: does not reproduce (player remains responsive, even with UIA events subscribed); native menu is read correctly via MSAA (11 items), the managed .NET UIA client sees it only as an empty pane

### 3.C Distribution

- Choice: Inno Setup 6, per-user installation without administrator privileges (`%LOCALAPPDATA%\Programs\Lanterna`), like the VS Code user installer. Code signing deferred: a paid certificate is required.

- [x] Inno Setup script in `installer/` with LZMA2 compression, version taken from `windows/Cargo.toml`, icon and program information (34.7 MB installer)
- [x] Start menu shortcut with AppUserModelID `Lanterna.Player`, also set by the program (correct name in the "in riproduzione" panel)
- [x] Registration as a video player (ProgID, `Applications\lanterna.exe`, `RegisteredApplications`, "Apri con") without changing the user's default apps (verified: UserChoice unchanged)
- [x] Clean uninstall (files and registry keys; user settings retained by choice)
- [x] Installer build script (`installer/build.ps1`) and version in file properties
- [x] Automated test (`installer/test-install.ps1`): installation, launch with the registered command, update over the running app, uninstall
- [x] Test the interactive wizard (text, desktop shortcut, "Avvia Lanterna", question about data on uninstall with Yes and No)
- [x] Optional signing in `installer/build.ps1` (`-CertThumbprint` or `-PfxPath`; signs program, setup and uninstaller with timestamp), tested with a temporary certificate
- [x] Purchase a code-signing certificate and sign the first public release (Certum Open Source Code Signing in the Cloud, valid until 2027-12-19; v0.7.1 setup replaced with a signed rebuild of the tag on 2026-12-19)

### 3.E Audio and other formats

- Request from 2026-12-17: recognize all video formats that the bundled libmpv already reads, add audio with a compact music player window, without degrading video playback. Then update the website.
- The type (audio or video) is determined once on load, from the tracks: it is audio when there is no real video track (`albumart` cover art does not count). The extension is used only for the playlist, "Apri" dialog and installer (`.ogg` and `.mka` can contain video).
- Cover art drawn by the interface (Direct2D), not by mpv: `audio-display=no` in the main instance, so mpv does not start graphics for audio. The thumbnail generator extracts the cover art.
- Audio window: 440 × 160 DIP client area, adjustable width (minimum 360), fixed height; stays in place and only changes size; width remembered separately. Square cover art on the left (Lanterna symbol if missing), title, "Artista · Album", seek bar with times, controls (previous, play/pause, next, volume) on the right. Controls always visible, no title bar at the top, cursor never hidden.
- Fullscreen in audio mode: large centered cover art with title and artist below, normal bar always visible.
- Disabled in audio mode: PiP, 360° view, seek bar previews, aspect ratio, screenshots (menu items disabled, keys have no effect).
- Audio resumes only when duration is at least 20 minutes; below that, no resume and no saved position.
- Folder playlist: same type as the open file (unknown extension: videos, as today).
- Core interfaces (new `core/src/formats.rs` module):
  - `pub enum MediaKind { Video, Audio }`, `VIDEO_EXTENSIONS`, `AUDIO_EXTENSIONS`, `kind_of_path(&Path) -> Option<MediaKind>`, `is_media_file(&Path) -> bool`; `is_video_file` remains, moved here.
  - Video added: 3gpp, 3gp2, m1v, mpe, m2p, tod, tp, trp, evo, wtv, dvr-ms, ivf, nut, y4m, amv, bik, mj2, dav, nsv, nuv, gxf, lrv, vro (52 total).
  - Audio: mp3, m4a, m4b, aac, flac, wav, w64, aif, aiff, aifc, caf, au, ogg, oga, opus, spx, wma, ape, wv, tta, tak, mpc, shn, mka, ac3, eac3, dts, thd, mlp, mp2, mpa, amr, awb, ra, dsf, dff, mp1, weba, 3ga, m4r, ec3, dtshd, bwf, gsm, voc, vqf, snd, mpga (48).
  - `Track.albumart: bool`; `MediaInfo.kind: MediaKind`, `MediaInfo.artist: Option<String>`, `MediaInfo.album: Option<String>` (from mpv's `metadata`, case-insensitive keys; `artist`, then `album_artist`).
  - `ResumeRules.min_duration: f64` (0 for video, 1200 for audio).
  - `ThumbnailGenerator::cover_art(&self, path: &Path) -> Result<Option<PathBuf>>`: embedded cover art; otherwise an adjacent file named cover, folder, front or albumart (jpg, jpeg, png, case-insensitive); `None` if absent.
- Windows interfaces: `BarMode::Audio`; `Smtc::set_metadata(kind, title, artist, album)` and `Smtc::set_thumbnail(Option<&Path>)` (Music type for audio, Video for video).
- macOS: the core applies there too; the compact Mac window will be implemented on its branch.

- [x] Core: `formats` module, extensions, same-type playlist, unit tests
- [x] Core: `albumart`, `kind`, artist and album in `MediaInfo`, `audio-display=no`, audio resume rule, tests
- [x] Core: `cover_art` in the thumbnail generator, tests with embedded cover art, adjacent file and no cover art
- [x] Audio test files in `tools/make-samples.sh`: mp3 with embedded cover art, flac with adjacent `cover.jpg`, opus without cover art, silent 25-minute m4b
- [x] Integration tests: bundled libmpv has demuxers and decoders for all declared extensions (`demuxer-lavf-list`, `decoder-list`)
- [x] Windows: compact window (size, minimum and maximum in `WM_GETMINMAXINFO`, remembered width, audio↔video transition in the same window)
- [x] Windows: `BarMode::Audio` layout with cover art, title, artist and album, controls always visible; audio fullscreen
- [x] Windows: PiP, 360°, previews, aspect ratio and screenshots disabled in audio mode; accessibility of new elements
- [x] Windows: SMTC with Music type, artist, album and cover art
- [x] Windows: "Apri" dialog filters (All media files, Video, Audio, All files)
- [x] Installer: second ProgID `Lanterna.AudioFile` for audio, new video extensions, `test-install.ps1`, `docs/core-spec.md` and `docs/windows-app-spec.md`
- [x] Verification: tests and clippy without warnings; video startup unchanged (1080p and 4K HDR, median of 7 before and after); startup time and CPU/GPU usage for an audio file
- [x] Verification with real input and captures: mp3 with cover art, flac with cover.jpg, opus without cover art, resumed m4b, audio→video→audio transition, fullscreen, adjusted width
- [x] Website: format counts, main text "video e musica", FAQ and demo window
- Measurements from 2026-12-17 (release, median of 7, before → after): first frame 1080p 189 → 185 ms, 4K HDR 194 → 196 ms (unchanged). Audio: mp3 with cover art 110 → 59 MB of memory (mpv no longer starts graphics), CPU from ~0.4% to ~0.5–1.1% of one core (time and bar always visible; the bar redraws only when the cursor moves at least 0.25 DIP).
- SMTC verified with `windows/tools/Smtc.ps1`: Music type, title, artist and cover art.
- Second pass on formats (2026-12-17): mpv's default lists (`video-exts`, `audio-exts`) had only mj2 and mp1 in addition; also added dav, nsv, nuv, gxf, lrv, vro, weba, 3ga, m4r, ec3, dtshd, bwf, gsm, voc, vqf, snd and mpga, all read by the bundled libmpv (test files or demuxers and decoders in the integration test). Excluded: MIDI and tracker modules (would require libopenmpt), raw streams (h264, hevc), protected files (m4p, aax), playlists and cue sheets.
- Review: fixed video area remaining at its old size after audio → fullscreen → video; compact height no longer imposed on a maximized window; audio width is not saved when dragging a maximized window out of maximized state.
- Website: copy-lint without errors; the website gate and automated checks do not start on this PC (headless Chrome and Edge close immediately); FAQ checked manually in Chrome at 2560 px.

### 3.F Automatic updates and default apps

- Request from 2026-12-17: automatic updates enabled by default but unobtrusive (unlike VLC, which opens a window over the video), and an installation that offers Lanterna as the default player.
- "Aggiornamenti automatici" option enabled by default: checkbox in the installer (`autoupdate` task, checked) and toggle in the settings panel. The installer writes `HKCU\Software\Lanterna\AutoUpdate` (DWORD 1/0); the app uses it until the user changes the toggle (`Settings.auto_update: Option<bool>`, `None` = installer's choice, if that is also missing: enabled).
- Check at most once every 24 hours, on a separate thread, only after the first frame (or 10 s after startup if nothing is opened): `GET https://api.github.com/repos/Franz-89/lanterna-player/releases/latest`, User-Agent `Lanterna/<versione>`, no other data. Windows WinHTTP and BCrypt, no new network or cryptography dependencies.
- If the version is newer: download `Lanterna-Setup-<versione>-x64.exe` to `%LOCALAPPDATA%\Lanterna\updates\` (first `.part`), verify SHA-256 against the API's `digest`, keep only the latest. Network errors or incorrect hash: log only, no message.
- Install when Lanterna closes: reverify the hash and launch the installer with `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-`; no window.
- On first launch after an update: show "Aggiornato alla <versione>" for 4 s in the top-right OSD pill (the same one used for volume), never in the center of the video, never in a window. With the option off: no checks, no connections, no installation.
- Default apps: Windows does not allow an installer to set itself as default (since 2024 the UCPD driver blocks writes to UserChoice). The installer's last page has a checked "Scegli Lanterna come lettore predefinito" checkbox that opens `ms-settings:defaultapps?registeredAppUser=Lanterna` (Lanterna's page on Windows 11; to be verified on Windows 10). It does not open during silent updates.
- macOS: outside this phase (updates use a different system, on its branch).
- After review: a failed check (no network, incorrect hash) is retried after about 1 hour, not 24; a pending update is canceled only if the installer started or the file is invalid; leftover installers and `.part` files are deleted on the next check; downloads are accepted only from `https://github.com/Franz-89/lanterna-player/releases/download/`; test variables `LANTERNA_UPDATE_FEED` and `LANTERNA_UPDATE_VERSION` work only in debug builds.
- Verification (2026-12-17): complete flow with local feed and fake installer (verified download, silent launch on close, exit in ~150 ms, notice shown once, incorrect hash rejected, option off with no connections, offline retry after 1 h); video startup unchanged (~3 ms difference, within noise); default apps link on Windows 10 opens the general "App predefinite" page.

- [x] Core: `Settings.auto_update: Option<bool>` with read and write tests
- [x] Windows: `update` module (version comparison, release reading, installer selection, SHA-256, disk state) with unit tests
- [x] Windows: background check after the first frame, verified download, installation on close
- [x] Windows: toggle in settings panel and "Aggiornato alla <versione>" notice
- [x] Installer: `autoupdate` task, `AutoUpdate` registry value, default apps checkbox on the last page
- [x] Verification: tests and clippy; video startup unchanged; complete flow with a fake release served locally (check, download, verification, installation on close, notice); default apps deep link on Windows 10

### 3.G Release 0.2.0

- Contents: music with compact window, 100 formats (52 video, 48 audio), automatic updates, default apps step in the installer.
- 0.1.0 does not have automatic updates: users upgrade to 0.2.0 manually; from 0.2.0 onward updates are automatic.
- For future releases: asset name `Lanterna-Setup-<x.y.z>-x64.exe`, release must not be a draft or pre-release, tag `v<x.y.z>`; the app finds it within a day.

- [x] Version 0.2.0 in `windows/Cargo.toml` and `core/Cargo.toml`
- [x] Installer built with `installer/build.ps1` and tested with `installer/test-install.ps1` (53 checks passed)
- [x] Release `v0.2.0` published on GitHub with the installer; API SHA-256 hash matches the local one
- [x] App 0.2.0 against the real feed: "nessun aggiornamento"; fake 0.1.0 debug build: downloads and verifies the real 0.2.0 from GitHub
- [x] Website updated (automatic updates in the Windows section and FAQ) and verified online

### 3.H Window size when opening a video

- Request from 2026-12-17: currently, if the window has been resized, a new video does not resize it. A setting is needed; the default is the video's original size, without ever extending beyond the screen.
- "Dimensione finestra" setting (`Settings.window_size`, core, values `half`, `original`, `double`, `custom`; missing = `original`). In the panel: selector with Metà · Originale · Doppia · Personalizzata.
- Original = 1 video pixel per 1 screen pixel (physical pixels, not DIP); Half and Double = 0.5× and 2×. Always limited to the monitor's work area (excluding the taskbar) minus the frame, maintaining aspect ratio; never below the minimum window size.
- Applies to every opened video (including the next one in the playlist): the window keeps its center and is brought back inside the work area if it would extend beyond it; without a saved position (first launch) it is centered on the monitor.
- Custom = current behavior: the window stays as the user left it (saved size and position), new videos do not change it.
- Maximized window, fullscreen or picture-in-picture: no change. Audio mode remains as is; the setting applies when returning to video.
- No additional delay before the first frame.
- Verification (2026-12-17): on this display (work area 3840×2100, 144 DPI) Half, Original, Double and Custom give the expected sizes with 720p, 4K and a small video, including after audio → fullscreen and changing the setting during playback. Resizing happens before the first frame (no visible jump) and costs about 10 ms, within measurement noise.

- [x] Core: `WindowSize` in `Settings` with read, write and tests
- [x] Windows: size calculation (scale, screen limit, minimum, retained center) with unit tests
- [x] Windows: apply to every opened video according to the setting; Custom unchanged
- [x] Windows: selector in the settings panel
- [x] Verification: tests and clippy; real test with 1080p, 4K and a small video on this display for each choice, with captures

### 3.I Interface languages

- Request from 2026-12-17: currently only the installer has a language (Italian or English, chosen by Windows); the app is entirely in Italian. Need 10 languages, selected in the installer and changeable in the app.
- Languages: Italian, English, Spanish, French, German, Portuguese (Brazil), Russian, Simplified Chinese, Japanese, Korean. No right-to-left languages (Arabic, Hebrew, Urdu): they would require mirroring the entire layout. Hindi deferred.
- Text: one file per language in `windows/i18n/<codice>.toml` (key = text, placeholder `{n}`); `build.rs` converts them into static tables, so there is no startup cost. If a key is missing or a placeholder does not match, the build fails. Italian remains the source language; English is used for unsupported languages.
- `strings.rs` becomes a module that returns text in the active language; functions with embedded values (speed, volume, resume, chapter, etc.) use placeholders and the language's decimal separator.
- Language names in the audio and subtitle selectors (`settings_panel.rs:116`, `strings::language_name`): translated into the interface language. In the interface language selector each language appears in its own name (Deutsch, 日本語, ...).
- Language selection, in order: app setting (`Settings.ui_language: Option<String>`, core), then `HKCU\Software\Lanterna\Language` written by the installer, then Windows language (`util::os_language`).
- Change in the app: "Lingua" item in the settings panel, immediate effect without restart (panels redrawn, menus, taskbar buttons and accessibility names rebuilt). The app also updates file type names in File Explorer (`Lanterna.VideoFile`, `Lanterna.AudioFile`, `Capabilities`); the registry's `Language` value remains the installer's value, so "Automatica" always returns to the installer or Windows choice.
- Translations done by Codex (global rules), starting from the Italian file; the term "Lanterna" and format names are not translated.
- Estimated size: a few dozen KB in the executable, no measurable startup difference.
- Order changed: translations before startup selection, because selection tests use the real languages.
- Verification (2026-12-17): tests and clippy without warnings; real captures of all 10 languages (empty window, playback with bar, context menu, settings scrolled to the bottom, About): no missing glyphs in Russian, Chinese, Japanese and Korean, no Italian text remaining, correct decimal separator (0.75× in German and Russian, 0.75× in English). Two adjustments: German "Setzt an der letzten Position fort" (the long text was truncated) and Russian "Авто" in the subtitle selector ("Автоматически" filled the entire segment). Startup unchanged: first frame 176 ms (1080p) and 212 ms (4K HDR), median of 9 after the first run, versus 185 and 196 ms before languages.

- [x] Core: `Settings.ui_language` with read, write and tests
- [x] Windows: `i18n/it.toml` file with all text from `strings.rs` and the few scattered strings (`settings_panel.rs`, `menu.rs`), `build.rs` with key and placeholder checks, `strings.rs` rewritten on top of the tables; app identical to the current Italian version
- [x] Translations: the other 9 languages with Codex; build and tests that verify keys and placeholders
- [x] Windows: language selection at startup (setting, registry, Windows, English) with unit tests
- [x] Windows: "Lingua" item in settings with immediate change (panels, menus, taskbar, accessibility) and registry and file type updates (messages produced in the background are translated when displayed, not when started)
- [x] Verification: tests and clippy; real test of each language with captures (clipped or overlapping text, Chinese, Japanese and Korean characters); language change with a video open; startup unchanged
### 3.J New Rust installer

- Request of 2026-12-17: the installer must have the same appearance as the app. User’s choice: replace Inno Setup with an installer written in Rust, including uninstallation (custom Inno styling and a Rust interface over Inno were rejected).
- Shared graphics: `theme.rs`, `gfx.rs`, `anim.rs`, `widgets.rs` and the language tables move to a shared library crate (`windows-kit/`), used by the app, installer and uninstaller. Same dark glass, amber accents, fonts, animations, keyboard support and accessibility as the app.
- Two new executables in the workspace: `lanterna-setup` (installer, with the app files embedded as a compressed LZMA2 resource, so it can be signed normally) and `lanterna-uninstall` (small, copied to the app folder). Goal: installer no larger than today (18.7 MB) and window open in under 1 s.
- Installer screens: welcome with language selector (Windows language preselected) and options (desktop shortcut off, automatic updates on); progress; finish with "Avvia Lanterna" and "Scegli Lanterna come lettore predefinito" (both checked, as today). Uninstallation: confirmation, "Rimuovi anche le impostazioni" checkbox (off), finish.
- Must do everything Inno does today (`installer/lanterna.iss`): per-user installation in `%LOCALAPPDATA%\Programs\Lanterna` without administrator permissions; `lanterna.exe`, `libmpv-2.dll`, `licenses\`, `THIRD-PARTY-NOTICES.txt`; Start menu shortcuts (always) and desktop shortcut (optional) with AppUserModelID `Lanterna.Player`; all registry keys in HKCU (ProgID `Lanterna.VideoFile` and `Lanterna.AudioFile`, `OpenWithProgids` for the 100 formats, `Applications\lanterna.exe` with `SupportedTypes`, `Capabilities` and `FileAssociations`, `RegisteredApplications`, `AutoUpdate`, `Language`); entry in "App installate" with version and icon; notify Windows Explorer of association changes; no writes to `UserChoice`.
- Format list taken from `core/src/formats.rs` instead of written by hand (currently duplicated in the `.iss`).
- Updating an open installation: closes Lanterna with Windows Restart Manager as Inno does, installs in a temporary folder and then replaces the old version, so an error leaves it working. User data is always preserved.
- Migration from Inno: if it finds an Inno installation (key `Uninstall\{3F807093-0794-4001-88B8-4DE4A6C9125B}_is1`), it replaces it and removes `unins000.exe`, `unins000.dat` and the old uninstall entry.
- Silent updates: 0.2.0 apps start the installer with `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-` (`update.rs:670`), so the new installer accepts these parameters (and ignores other Inno parameters). In silent mode, no window, and the chosen language, automatic updates and desktop shortcut settings are preserved (Inno currently overwrites `AutoUpdate` with the default value: verify and do not repeat). Attachment name unchanged: `Lanterna-Setup-<x.y.z>-x64.exe`. The language to preserve is read from `ui_language` in the app settings (via `lanterna-core`), then from the `Language` value.
- Uninstallation: removes files, shortcuts and keys as today (`.ext` keys remain; only Lanterna values are removed); with the checkbox checked, also deletes `%APPDATA%\Lanterna` and `%LOCALAPPDATA%\Lanterna`; in silent mode, preserves data. The uninstaller deletes itself when finished.
- `installer/build.ps1` builds and signs (when requested) the app, uninstaller and installer; Inno Setup is no longer needed. `lanterna.iss` and `gui-lib.ps1` are removed when the new installer passes all tests.

- Compression (step 2): single solid XZ/LZMA2 stream (extended preset 9, `nice_len` 273, x86 BCJ filter), pure Rust `lzma-rust2` crate (no C compiler). Measured on `lanterna.exe`, current `libmpv-2.dll`, licenses and notices (53.7 MB): payload 16.6 MB versus 18,749,306 bytes for the Inno installer; `lanterna-setup.exe` 17.3 MB. Extraction and SHA-256 verification in about 3 s. Zstd not adopted: XZ is already smaller than Inno and no speed gain was measured that would justify larger files.
- Test mode: a single `Environment` (folders + registry prefix) selected at startup. Without options it uses real values; with `--test-root <cartella>` (hidden), installation, Start menu, desktop, data, temp, log and registry (`HKCU\Software\LanternaSetupTest\<id>`, id saved in the test folder) all go into the sandbox, and `/DIR` must stay inside it. Automated and manual tests use only this mode; `SHChangeNotify` is not sent in the sandbox.
- Uninstaller self-deletion (without PowerShell or cmd): started from the installation folder, `lanterna-uninstall.exe` copies itself to `%TEMP%\Lanterna-uninstall-<id>` (under the test root in the sandbox) and relaunches the hidden copy with `--wait-handle=<n>`, an inheritable handle (SYNCHRONIZE only) to the original process. The copy waits for it with `WaitForSingleObject` (no PID polling), then uninstalls natively and removes the entire folder, including the original uninstaller. The running temporary copy cannot delete itself (as with Inno): it remains in `%TEMP%` and each subsequent installation or uninstallation removes leftover `Lanterna-uninstall-*` folders. The current directory changes to `%TEMP%` before renaming the folder.
- Shared folders (`/DIR`): the installer writes `install-manifest.json` with all installed files. A folder is replaced or removed in full only if every entry is in the previous manifest (or, for an Inno installation without a manifest, in the known set: `lanterna.exe`, `libmpv-2.dll`, `licenses\**`, `THIRD-PARTY-NOTICES.txt`, `unins000.exe`, `unins000.dat`); otherwise only known files are moved to a backup folder, new files are copied and empty folders are removed, without touching other files. A new file that would overwrite an unrelated file blocks installation. Rollback on error: the partially installed folder is renamed to `.failed-<id>`, the old one is restored and the failed one is deleted.
- User data (removal option) is deleted last, only after files, shortcuts and registry entries; an error is logged without rolling anything back. In the sandbox, every path read from the registry (`InstallLocation`) must be inside the test root, `\\?\` and `\\?\UNC\` prefixes are normalized before comparison, and device paths (`\\.\`) are rejected. The log never leaves the sandbox and, if it cannot be opened, installation continues without a log file.

- [x] `windows-kit/` crate with shared graphics, animations, controls and languages; app unchanged (tests and screenshot comparison)
- [x] `lanterna-setup`: compressed resource with app files and SHA-256 verification, installation in a temporary folder and replacement, registry entries and shortcuts generated from `core/src/formats.rs`, entry in "App installate"
- [x] `lanterna-setup`: screens (welcome with language and options, progress, finish) with the app’s appearance, keyboard support and accessibility
- [x] `lanterna-setup`: update while the app is open (Restart Manager), migration from an Inno installation, silent mode compatible with Inno parameters
- Closing the app during an update: Restart Manager only on exe/dll files in the installation folder, `RmShutdown` without forcing (maximum wait 15 s, then a clear error and no replacement). The app closed by Restart Manager exits through `WM_CLOSE` (saves settings and resume position). `WM_QUERYENDSESSION`/`WM_ENDSESSION` are now handled (`App::end_session`): on Windows shutdown, restart or logoff, the app saves the resume position and settings synchronously.
- Real-world verification (17 December 2026, Windows 10 19045, on the installed Lanterna 0.2.0 Inno): signed `lanterna.exe`, `lanterna-uninstall.exe` and the installer with a test certificate (17.8 MB signed, versus 18.7 MB for Inno); migration from Inno with a single entry in "App installate" and choices preserved; default player unchanged; update while the app was open and silent update; update actually started by the 0.2.0 app on exit; screens in Italian and English; uninstallation. Restored 0.2.0 without differences.
- Real-world tests must be run outside the Claude app: its processes can write to `%APPDATA%` (including the Start menu) through MSIX virtualization, and the results are not faithful. The script run from a normal PowerShell session (two rounds of migration from Inno, update and uninstallation, 50 checks) found no leftover `Lanterna.old-*` folders or reappeared Inno shortcuts.
- [x] `lanterna-uninstall`: screens, complete removal, settings checkbox, self-deletion, silent mode
- [x] `installer/build.ps1` without Inno, with signing of all executables; installer size no larger than today
- [x] `installer/test-install.ps1` rewritten for the new installer: the same 53 checks plus migration from Inno 0.2.0, silent update started by a real 0.2.0 app and preservation of choices
- [x] Verification: real installation, update and uninstallation test in Italian and another language, with screenshots; Windows 10 and default player
- [x] Cleanup: removed `lanterna.iss` and `gui-lib.ps1`, updated the installer README

### 3.K Release 0.3.0

- [x] Version 0.3.0, installer built and tested, release `v0.3.0` on GitHub; a 0.2.0 app updates itself to 0.3.0
  - Updater requirements (0.2.0 and current, identical): "latest" release, not draft or prerelease, tag `vX.Y.Z`; only one asset required, `Lanterna-Setup-0.3.0-x64.exe`, with `digest` field `sha256:<hex>` (generated by GitHub when the asset is uploaded), URL under `https://github.com/Franz-89/lanterna-player/releases/download/`, maximum 200 MiB. No `.sha256` file or signature. Build: `powershell -File installer\build.ps1` (unsigned).
- [x] Site: available languages and installer size updated, verified online
- Release `v0.3.0` published on 17 December 2026 (unsigned installer, 17.8 MB, GitHub SHA-256 digest verified). The real Inno 0.2.0 installation updated itself to 0.3.0 when the app closed. Site verified online: v0.3.0 · 17.8 MB, link to the v0.3.0 asset, 10-language row.
- Defect found in the real automatic update: the installer inherited the installation folder from the 0.2.0 app as its working directory and could not delete `Lanterna.old-<id>` (the folder remains until a subsequent installation or uninstallation removes it). Fixed after 0.3.0 (#75): the installer leaves the folder before replacing it and the app starts the installer from the updates folder.

### 3.L Casting to TV: shared foundation and DLNA

- Request of 2026-12-17: cast video to TVs. Goal: do better than VLC in every respect (seeking, subtitles, PC load, quality).
- Order decided with the user: DLNA first, tested on their LG TV (webOS, which does not have Google Cast but supports DLNA); then Google Cast (3.N). LG and Samsung, the most common brands, both support DLNA and neither has Google Cast.
- AirPlay will not be implemented on Windows: Apple does not publish the sending protocol or license it to Windows apps; existing implementations are reverse-engineered and break with tvOS updates. It will be implemented on Mac with system APIs (Phase 4).
- How VLC 3.0 works (read in the source, `modules/stream_out/chromecast`): always remuxes everything into a continuous MKV/WebM stream from its own server; passes through H.264, VP8, VP9, HEVC (not on the first Chromecast), MP3, Opus, Vorbis, AAC up to 2 channels; converts the rest with x264 on the CPU only (1080p or 720p) and audio to MP3; no subtitles; "consuma batteria" warning before conversion.
- Foundation shared by DLNA and Google Cast:
  - Three cases for each file, decided by a compatibility table in the core (container, video and audio codec, profile, 10-bit, HDR, channels) and device capabilities (for DLNA, the TV’s `GetProtocolInfo` list plus a table by brand; for Google Cast, the mDNS TXT records `md` and `ca`): direct (original file as is, no PC load); remuxing (video copied, audio converted if the TV cannot play it); transcoding (video re-encoded on the GPU, 1080p by default, 720p by choice or on a weak network, 4K only if the file is already 4K and the TV supports it; HDR to SDR TVs with tone mapping).
  - GPU only where needed: D3D11VA decoding, GPU scaling and tone mapping, NVENC (NVIDIA), AMF (AMD) or QSV (Intel) encoding; fallback to the Windows encoder (`h264_mf`) at 720p. Audio is converted on the CPU (negligible cost). Generous bitrate (about 8–12 Mbit/s at 1080p): on a local network this compensates for the lower efficiency of GPU encoders. x264 excluded (GPL); OpenH264 excluded (patents if built by us).
  - FFmpeg rebuilt as shared libraries used by libmpv and a small `ffmpeg.exe` that prepares the stream in a separate process (if it hangs, the player does not crash). Only add: mpegts, mp4, hls and webvtt muxers; aac, ac3, webvtt and GPU encoders; required filters. Everything remains LGPL. Goal: installer no more than 4 MB larger.
  - Keyframe index: not needed for DLNA byte seeking, because `ffmpeg -ss` already uses the file index; needed only for Google Cast HLS segments (3.N).
  - Own HTTP server, only on the local network interface, with a random path per session: serves only the file being cast, its subtitles and cover art. `Range` requests for direct files.
  - Firewall: the TV must download from the PC and respond to discovery. Installation is per-user and without administrator permissions, so the rule (HTTP and SSDP/mDNS) is added on first use, with one UAC prompt and an explanation. On "Pubbliche" networks a message explains how to proceed.
  - Interface: cast button in the control bar, visible only if a device is present; device list; during casting the window becomes a remote control (cover art or frame, progress, play/pause, seeking, TV volume, tracks). At the end of casting, playback resumes on the PC from the same point. The PC does not sleep during casting. Quality setting (Auto, 1080p, 720p). New strings in `i18n/` files, translated by Codex.
- DLNA (UPnP AV):
  - Discovery with SSDP (`M-SEARCH` for `urn:schemas-upnp-org:device:MediaRenderer:1`), device description, SOAP commands to AVTransport services (`SetAVTransportURI` with DIDL-Lite metadata, `Play`, `Pause`, `Seek`, `Stop`, `GetPositionInfo`), RenderingControl (volume) and ConnectionManager (`GetProtocolInfo`). State polled at regular intervals; GENA events only if needed.
  - Direct: original file with DLNA headers (`contentFeatures.dlna.org` with `DLNA.ORG_OP=01`); the TV seeks on its own, including from its remote. On a recent LG most files fall into this case (MKV, MP4, H.264, HEVC, VP9, AV1 on recent models, AC3, E-AC3; DTS depends on the year).
  - Remuxing and transcoding (decided in the preliminary test): continuous MPEG-TS stream with estimated length and byte seeking (`DLNA.ORG_OP=01`, estimated `Content-Length`, 206 responses). The TV requests a byte position proportional to time; Lanterna converts it to the corresponding time and restarts `ffmpeg` from there with `-copyts`, so the TV shows the correct time. Also works when seeking from the TV remote.
    - Accuracy: with the estimate, the landing point can be off by a few seconds. If the seek starts from Lanterna, the requested time is used instead of converting from bytes. Length is estimated from the output bitrate (copied video: file bitrate; transcoding: chosen bitrate plus audio).
    - On startup the TV also requests the end of the stream: respond without starting transcoding.
    - Rejected: HLS playlist (the LG does not advertise it; it downloads the segments but does not start) and time seeking with `TimeSeekRange.dlna.org` (`DLNA.ORG_OP=10`: the LG requests the time, then closes after 0.2 s and remains stopped, even with `-copyts`). Fallback for other TVs, if needed: seek controlled by Lanterna with a new `SetAVTransportURI` from the new point.
  - In a continuous stream, data is sent to the TV as soon as it is produced, so the first send after a seek is already small; the time that matters is the time to reopen the file and prepare the encoder, which must be kept low.
  - Subtitles: the TV displays those embedded in a direct file; external text subtitles (SRT) passed with `CaptionInfo.sec` and DIDL-Lite metadata (verified on the LG); ASS or image subtitles (PGS, VobSub) converted to SRT when possible, otherwise burned into the video during transcoding.
- Preliminary test on 2026-12-17 on the user’s TV, LG OLED55C31LA (2023 OLED C3, webOS), with the Python test tool and development `ffmpeg`:
  - On the first cast from a new PC, the TV asks on screen to allow the connection; until accepted, `Play` does not respond and the state remains `TRANSITIONING`. The interface must say to accept on the TV.
  - `GetProtocolInfo`: 68 entries (MP4, MKV, AVI, MPEG-TS, WMV/ASF, MPEG, many audio formats); no HLS playlist.
  - Played without transcoding: MP4 H.264 1080p, MKV H.264 with DTS 5.1 (audio heard), HEVC 10-bit HDR10 4K. External SRT displayed.
  - Startup: about 7 s with the TV player closed, 2.5–4 s with the player already open. `Play` waits until playback starts (up to 7.6 s): commands must be sent without blocking the interface.
  - Seeking in direct files: the `Seek` command responds in 130–500 ms and playback resumes after 0.7–1.3 s, from the keyframe before the requested point.
  - Seeking with a continuous stream and byte seeking: copied video with converted audio about 1.1 s; transcoding with AMF or Media Foundation 1–1.7 s.
  - First byte from `ffmpeg` (warm): copied video about 50 ms, AMF 180–240 ms, Media Foundation 150–220 ms. On this PC (Radeon RX 6700 XT) `h264_mf` is as fast as AMF.
  - Network: the 24 MB file was downloaded by the TV in about 2 s (about 100 Mbit/s over Wi-Fi).
  - VLC does not cast over DLNA on Windows (Chromecast only), so there is no direct DLNA comparison.
- Test devices: the user’s LG TV.
- Goals measured on the LG: picture on the TV after a seek (direct and remuxing about 1 s, transcoding under 1.5 s), CPU and GPU load, quality.

- [x] Preliminary test with the development `ffmpeg` and the LG: list of accepted formats (`GetProtocolInfo` and real tests), seeking in direct files, methods for transcoded streams, external subtitles; startup and seek times measured. Decisions recorded here
- Build made on 2026-12-17 (`windows/tools/build-libmpv.sh`): shared LGPL FFmpeg 9.1 (`avcodec-63`, `avformat-63`, `avutil-61`, `avfilter-12`, `swscale-10`, `swresample-7`), libmpv linked to those libraries, 0.5 MB `ffmpeg.exe`. Added mpegts, mp4, hls, webvtt, srt, adts muxers; aac, ac3, webvtt, srt, h264/hevc AMF, NVENC and Media Foundation encoders; AMF 1.5.3 headers and nv-codec-headers 13.1.15.0 (MIT). `scale_d3d11` available.
  - Measurements: installed files 58.7 MB (+7.1 MB), installer 19.51 MB (+0.74 MB); startup unchanged (1080p 171–183 ms, 4K HDR 256–260 ms, same as the old build in the same tests). Workspace tests and clippy pass; streaming and seeking on the LG repeated with the new `ffmpeg.exe` (copied video and AMF).
  - QSV (Intel) not included: libvpl 2.17 does not build with mingw without patches. Intel GPUs remain covered by Media Foundation.
  - AMF does not accept 10-bit H.264 video: transcoding requires `format=nv12` (or `scale_d3d11`) before the encoder.
  - `core/src/mpv.rs` loads libmpv with `LOAD_WITH_ALTERED_SEARCH_PATH`, so FFmpeg DLLs are found next to libmpv in tests too.
  - Reminder: if the FFmpeg version changes, DLL names change, and the installer must remove the old ones. Done in the merge with 3.J (2026-12-17): `installer/build.ps1` puts the six FFmpeg DLLs and `ffmpeg.exe` in the package, `test-install.ps1` checks them, and the installation manifest removes old names on every update. The AMD notice in the AMF headers (no license for H.264/HEVC/AAC patents) must be assessed alongside the Phase 5 obligations.
- [x] Build: FFmpeg as shared libraries, libmpv linked to them, small `ffmpeg.exe` with muxers, AAC/AC3/WebVTT/GPU encoders and filters; licenses and notices updated; app unchanged (tests, startup and size measured)
- Compatibility table completed on 2026-12-17 in `core/src/cast/` (`media.rs`, `device.rs`, `plan.rs`): `Player::cast_media()` reads the file from mpv (`file-format`, `track-list` with `codec-profile`, `video-params`; with hardware decoding the actual format is `hw-pixelformat`); `DeviceProfile::for_model` applies the LG webOS profile (year from model name, no DTS for 2020–2021) on top of `GetProtocolInfo`, other TVs have a conservative profile (H.264 up to 1080p, AAC/AC3/MP3); `decide()` returns mode, actions for video, audio and subtitles, and reasons.
  - An audio track other than the default forces remuxing (with DLNA the TV does not select tracks). VP9, AV1 and VC-1 cannot go into MPEG-TS: if the file cannot be sent as is, the video is transcoded.
  - Dolby Vision read from the track’s `dolby-vision-profile`: unverified, no DV sample available.
- [x] Core: compatibility table (direct, remuxing, transcoding) for file and device, with sample tests
- Server and firewall completed on 2026-12-17. The server is in the core (`core/src/cast/http.rs`, standard library only), so it can also be used on Mac: free port on the interface toward the TV (`local_ip_towards`), responds only to allowed addresses (403 to others), path with a random token, maximum 8 connections; file with `Range`, SRT subtitles with `CaptionInfo.sec`, cover art, continuous stream with estimated length and byte seeking (`LiveSource`), `seek_hint` to use the exact time when seeking starts from Lanterna. The firewall is in `windows/src/firewall.rs`: read-only `status()` (rule present, public network), `request_allow()` with one UAC prompt (`netsh`, inbound rule "Lanterna (trasmissione alla TV)", private and domain networks). Test tool: `cargo run -p lanterna-core --example cast_serve`.
  - Tested on the LG with the real server: MKV with DTS and SRT as is (accurate seek to 1:30) and stream with copied video (seek to 2:00 in about 1.2 s, landing at 1:58).
  - At startup the LG requests the stream from about 90%, not the last 1%: the "ultimo 1 %" rule does not trigger and `ffmpeg` starts briefly from there. Low cost; revisit in the transcoding step.
  - A new program opening a port triggers the Windows firewall warning; if canceled, Windows creates blocking rules. Lanterna must therefore check `status()` and request the rule before starting the server.
  - If the TV cannot reach the server, it remains in `LG_TRANSITIONING` and the subsequent `Stop` takes about 4.6 s: always send `Stop` before a new `SetAVTransportURI` and warn if the first HTTP request does not arrive within a few seconds.
- [x] Windows: HTTP server with `Range` and DLNA headers, random path and local network only; firewall rule on first use (functions ready; user prompt to be connected in the interface)
- DLNA completed on 2026-12-17, in the core (`core/src/cast/dlna/`, standard library only) instead of `windows/`, so it can also be used on Mac: SSDP discovery from interfaces specified by the caller (not the default route, which is the VPN on the user’s PC), MediaRenderer responses only (the Hue bridge responds to everything), device description, SOAP with typed UPnP errors, DIDL-Lite metadata (subtitles and cover art), `Renderer` with blocking commands and `CastSession` with a command queue on a thread (stop before each load, consecutive seeks coalesced) and state and position polling every 0.5 s. `dlna_cast` example with the full chain.
  - Tested on the LG with `dlna_cast`: MKV with DTS and SRT as is (startup 1.7 s, accurate seek to 1:30) and stream with copied video (seek to 2:00: `ffmpeg` restarts exactly at 120 s thanks to `seek_hint`, TV playing again after 0.3 s). No `ffmpeg` process left running.
  - Every new executable that opens a port triggers the Windows firewall warning: for `lanterna.exe` the rule must be requested first (see above).
  - Windows side missing: list of local network interfaces to pass to discovery (to be done with the interface).
- [x] DLNA: SSDP discovery, device description, AVTransport, RenderingControl, ConnectionManager, periodic state polling
- Controller completed on 2026-12-17: `CastController` (`core/src/cast/controller.rs`) connects the table, server and DLNA session. `connect()` reads the TV’s formats and starts the server and session; `cast()` decides, serves the file with the correct MIME type (including audio-only files), title, duration and cover art in metadata, and starts it from the position reached on the PC; `stop()` returns the last position for resuming on the PC. Subtitles: external SRT (UTF-8, otherwise Latin-1), external ASS/SSA/VTT converted to SRT with `ffmpeg.exe`, internal text tracks extracted to SRT (mpv’s `ff-index`, maximum 30 s; if it fails, casting continues without subtitles and reports it). `no_connection()` alert if the TV requests nothing within 8 s of loading.
  - `cast()` blocks during subtitle extraction: the interface calls it from a worker thread.
  - Added audio containers (MP3, FLAC, WAV, AAC; M4A/M4B as MP4, Opus and Vorbis as Ogg, WMA as ASF), with the names actually reported by mpv 0.42. Opus is unverified on the LG, so `.opus` files must be remuxed with AAC audio.
  - Tested on the LG with `dlna_cast --controller`: `multi-audio-subs.mkv` with the first audio track as is (startup 2.5 s, seek served with `Range`), MP3 as is (startup 3.3 s). With the second audio track the table correctly selects remuxing (next step). Internal ASS subtitles left to the TV: rendering to be checked visually in the final test.
- [x] Direct casting of compatible files, with subtitles
- Remuxing and transcoding completed on 2026-12-17 (`core/src/cast/transcode.rs`): `EncoderCaps::probe` tests encoders in 0.4 s (AMF, NVENC, Media Foundation; QSV not built); `FfmpegArgs` builds the command (`d3d11va` decoding, `scale` and `format=nv12`/`p010le`, capped constant bitrate, 2 s GOP, AAC or AC-3, subtitles burned in with `subtitles=` or `overlay`); `FfmpegSource` starts `ffmpeg` and closes it when the TV closes the connection. Full GPU path (`vpp_amf`) for AMF without burned-in subtitles, otherwise safe path, and automatic fallback if the first does not start.
  - Estimated length always rounded up: remuxing (file + audio) × 1.08, transcoding bitrate × duration × 1.15 (AMF at 8 Mbit/s produced 1.003 times the estimate with 1.08).
  - LG reading the end (at 85–90%): the request is held for 400 ms and `ffmpeg` starts only if the TV does not close it; it does not consume the seek hint.
  - HDR: without `zscale`/`libplacebo` in the build, tone mapping uses `vpp_amf` (on AMD: actually converts but clips highlights, `Reason::HdrToneMapClipped`); with other encoders only a matrix change (`Reason::HdrToneMapFlat`, muted colors). If better is needed: add zimg to the FFmpeg build.
  - Measurements on this PC: remuxing first byte 26–46 ms, 67× real time; 4K HEVC 10-bit → 1080p AMF first byte 0.2–0.5 s (1.4–1.6 s from the middle of the file), 3.6–4.2×, `ffmpeg` uses about 11% of one thread. `-fflags +nobuffer` makes it worse, not used.
  - Tested on the LG: MKV with the second audio track remuxed (startup 3.2 s, seek ok); MJPEG 1080p with AC-3 transcoded with AMF (startup 3.5 s, seek to 1:40 resumed in 0.3 s). No `ffmpeg` process left running.
  - Fixed in the meantime: videos without audio were remuxed instead of sent as is; the server’s 403/503 sometimes got lost (Windows reset when closing with unread data).
  - To verify in the final test: NVENC (no NVIDIA here), burned-in PGS/DVD subtitles (no test file available), 4K output, tone mapping on a real HDR film; h264_mf produces Baseline. The question about AMF and HDR10 metadata was resolved on 2026-12-18: with FFmpeg 9.1 `hevc_amf` writes mastering display, light level and BT.2020/PQ colors on both paths (test `kept_hdr10_carries_mastering_metadata_and_colour_tags_on_both_pipelines`).
- [x] GPU remuxing and transcoding (NVENC, AMF, QSV, `h264_mf` fallback) at 1080p, 720p or 4K, HDR tone mapping, subtitles burned into video; byte seeking on the continuous stream with estimated length
- [x] Interface: button, device list, firewall rule request before starting the server (with public network warning), prompt to accept the connection on the TV, remote control, resume on PC at the end, no sleep, quality setting, strings in all languages
- Interface completed (`windows/src/cast.rs`, `windows/src/app/cast_ui.rs`): discovery 3 s after startup and then every 5 minutes, only on Ethernet and Wi-Fi interfaces with a private address; button in the bar visible only with a TV; "Trasmetti alla TV" submenu in the context menu (with 3.O it becomes the twelfth top-level entry: fix there); Auto/1080p/720p/4K setting; 32 new strings in all languages (Codex translations).
- The LG sometimes stops responding to SSDP discovery (including unicast) while the DLNA renderer continues to work: Lanterna remembers the last 8 TVs found (`cast_known_tvs` in settings) and reads their descriptions directly on each discovery.
- Code review: fixed 11 edge cases (stuck "in attesa" state, out-of-order restarts, firewall request after cancellation, closing during a stop, pause state) and rapid track changes (now only one restart after 400 ms; failure of a load that has already been superseded no longer ends casting).
- [x] Verification: tests and clippy; real test on the LG from the app with MP4 H.264, MKV H.264 + DTS, AVI, WMV, 4K HDR, SRT subtitles; repeated seeking, track changes; time and load measured
- Test from the app (17 December 2026): firewall request with explanation and UAC (rule only for private and domain networks); direct MP4 starts in 2.5 s, pause, resume, seeking and volume from the PC; transcoded WMV with seek to the middle; MKV with two audio tracks, track change (including three in a row) restarts with the correct track; direct 4K HDR10 starts in 3 s and the end of the video ends casting; Interrompi resumes on the PC from the TV’s position; closing Lanterna stops the TV, no ffmpeg left running, sleep blocked only during casting. `cargo test --workspace` and clippy clean.
- [x] Remaining verification: ASS subtitles viewed on the TV, PGS, network loss during casting, first save of a TV found with SSDP inside the app
- The LG over DLNA does not show subtitles embedded in the file (ASS in MKV) and offers no tracks to enable, while it displays separate SRT with accents: internal text subtitles are now extracted to SRT with ffmpeg (in memory, once per file and track) and sent separately, with the video always direct; ASS styling is lost. Confirmed on the TV. Since 2026-12-18, with an ASS selected, the Sottotitoli menu during casting offers "Mantieni lo stile dei sottotitoli (li stampa nell'immagine)": off by default because it requires video transcoding; when on, it burns in the ASS with fonts attached to the file (libass `subtitles` filter) and restarts from the current position. Tested with ffmpeg and AMF on an MKV with an attached font; the TV test is in `docs/user-checks.md`.
- PGS: burned into the video during transcoding (test file generated with 12 subtitles), viewed on the TV.
- Network loss (TV disconnected): Lanterna previously never ended casting because the connection reported the error only once; it now reports it every 3 failed polls and after about 15-30 s casting ends with a warning and the video paused on the PC at the TV’s position.
- The LG changes port after a restart (from 1819 to 1212): discovery updates the saved address.

### 3.M Release 0.4.0

- [x] Version 0.4.0, installer built and tested, release `v0.4.0` on GitHub; automatic update from 0.3.0
- [x] Site: casting to TV described, installer size updated, verified online

- Release `v0.4.0` published as Latest: `Lanterna-Setup-0.4.0-x64.exe`, 18.8 MB (about 1 MB more than 0.3.0), SHA-256 `1426fe1d…5a01` matching the locally built one; notes in `docs/release-notes/v0.4.0.md`.
- `installer\test-install.ps1` in the sandbox: 92/92 checks passed. All workspace tests pass and clippy is clean.
- The `running_uninstaller_removes_everything_including_itself` test failed after merging 4e0ef0c: the test process had its current directory inside the sandbox’s temporary folder. Only the test was fixed; the uninstaller was correct.
- Automatic update tested on the user’s installed Lanterna: from 0.3.0 to 0.4.0 on its own, on exit.
- Site online: "Cast to your TV" and "TV quality" cards, TV question, 18.8 MB 0.4.0 download read from the release; also checked at 390 px width, nothing overflows.

### 3.N Google Cast

- To confirm with the user after 3.M: testing requires a Google device (Chromecast with Google TV or similar), because the LG does not have Google Cast.
- Reuses the shared foundation from 3.L (compatibility table, HTTP server, GPU transcoding, interface).
- Cast protocol (CASTV2: TLS + protobuf on port 8009) with Google’s default receiver (no registration); TLS through Windows SChannel to avoid adding size. Device discovery with mDNS (`_googlecast._tcp`), using the Windows API if available from 1809, otherwise in Rust.
- Direct: the original file; the TV seeks on its own with `Range` requests.
- Remuxing and transcoding with on-demand HLS segments (like Plex and Jellyfin): the complete movie playlist is generated immediately from the keyframe index, so the TV knows the duration and controls seeking. The requested segment is prepared on demand; when a request arrives far from the current position, the work in progress is canceled and restarts there. A few segments are prepared ahead and old ones are deleted.
  - With copied video: boundaries at file keyframes, grouped up to about 4 s. A file with keyframes every 10 s produces 10 s segments: unavoidable without re-encoding.
  - With transcoding: fixed 2 s segments, each starting with a keyframe.
  - Progressive delivery: each segment is produced in fMP4 fragments of about 0.5 s, always the same duration, which are sent to the TV while the segment is still being prepared (HTTP chunked). Fragments do not require keyframes and add a few hundred bytes each, so they do not affect quality or performance: making them grow after a seek would offer no advantage.
  - Early start: if seeking starts from Lanterna, preparation of the destination segment starts immediately, in parallel with the command to the TV, instead of waiting for its request.
- Subtitles: text (SRT, ASS, WebVTT, those inside the file) converted to WebVTT and sent as tracks (ASS loses styling); image-based (PGS, VobSub) burned into the video during transcoding.
- Test devices: to be decided with the user. Research on 2026-12-17: the Android Studio Android TV emulator and Android inside Docker on Windows do not appear usable as Cast receivers (Google’s guides assume a physical device; the emulator and Docker Desktop are behind a virtual network that does not pass mDNS discovery). There is no complete open-source Cast receiver. A real device on the same network is required.

- [ ] Preliminary test with the development `ffmpeg` and a Google device: handwritten HLS playlist, 2, 4 and 6 s segments, progressive delivery in 0.5 s fragments; startup and seek times measured, including with VLC. Decisions recorded here
- [x] Core: keyframe index (MKV Cues, MP4 `stss`, no decoding) and HLS playlist (copied video and transcoding), with tests
- [ ] Windows: mDNS discovery and Cast protocol (connection, startup, play/pause, seeking, volume, state, tracks, disconnection)
- [ ] Direct casting, with WebVTT subtitles
- [ ] On-demand segments with remuxing and transcoding: cancellation and restart on seeks, prefetching, cleanup, progressive delivery, early start
- [ ] Verification: tests and clippy; real test with the three cases and subtitles; repeated seeking, track changes, network loss; time and load compared with VLC
- [ ] Release and site updated

### 3.O Clear interface with more features: rules, menus and keys

- Request of 2026-12-17, after comparison with VLC (`docs/vlc-comparison.md`): add the most-used VLC features (3.P), some useful to a subset of users (3.Q), and locally generated subtitles (3.R). User’s condition: the interface must remain clear and easy to navigate even with many more options. This section sets the rules and reorganizes the menu before adding the features; 3.P, 3.Q and 3.R follow them.
- Interface rules:
  - The control bar does not change: no new buttons for these features. Only what is needed for watching remains on screen.
  - Each new feature goes in its topic’s submenu (Audio, Subtitles, Playback, Video), not at the top level. The menu’s top level does not exceed today’s entries (11 entries and submenus); each submenu has at most 8 entries in addition to the track list.
  - An entry that is not currently applicable is disabled (for example Rotate with an audio file, Shuffle with one file), never hidden in a different place depending on the case.
  - Step adjustments (delays, subtitle size) use keys and an on-screen message ("Sottotitoli +300 ms"); the menu shows the current value in the label and "Azzera", not a control for each step.
  - Every state other than normal (repeat, A-B, delays, clearer dialogue, rotation) is visible: checkmark or value in the menu, on-screen message when it changes, and for A-B repeat the highlighted section on the progress bar. Return to normal with one action.
  - Settings contain only choices that apply to all files (subtitle size and background, recent files, clearer dialogue, audio device); per-file adjustments remain in the menu. If the panel exceeds one screen, divide it into titled groups (Playback, Audio, Subtitles, Window).
  - Every menu entry with a shortcut shows it alongside, as today; new shortcuts follow VLC when the letter is available.
  - No new feature slows startup or the first frame.
- Reorganized context menu (11 top-level entries, as today):
  - Audio: tracks · Delay (value) · Reset delay · Device ▸ · Clearer dialogue
  - Subtitles: tracks · Load subtitles… · Delay (value) · Reset delay · Size ▸ · Dark background · Generate subtitles… (3.R)
  - Playback: Speed ▸ · Repeat ▸ (Off, File, Folder) · Repeat from A to B · Shuffle · Playlist
  - Video: Aspect ratio ▸ · Fill screen · Rotate ▸ · 360° ▸ · Snapshot
  - Always on top · Picture-in-Picture
  - Open file… · Open recent ▸ · Settings · About
  - Snapshot moved to the Video submenu (decision of 2026-12-17): with Cast to TV the top level would have reached 12 entries; this way there are 10 today and 11 with Open recent.
- New shortcuts (currently available; to be confirmed in usability testing):
  - G / H: subtitle delay −/+ 100 ms (like VLC)
  - Shift+G / Shift+H: audio delay −/+ 50 ms (VLC’s J and K are already pause and seek)
  - D: clearer dialogue
  - Ctrl+R: repeat (off, file, folder)
  - B: A-B repeat (point A, point B, off)
  - Z: fill screen
  - Ctrl+P: playlist panel
  - F1: panel with the shortcut list, grouped by topic, closed with Esc or F1
- Usability test at the end of 3.P and 3.Q: for each new feature, starting from a playing video, reach the entry in at most two menu levels; menus and panels fit on screen at 1366×768 and 200% scaling; before and after screenshots.

- [x] Context menu reorganized as above (Playback and Video as submenus, Speed, Aspect ratio and 360° moved inside), with `menu::build` tests; strings in all languages
- [x] Shortcuts panel (F1) generated from the same table as `input.rs`, with keyboard support and accessibility; strings in all languages
- [x] Verification: tests and clippy; before and after screenshots of the menu and panel, at 1366×768 and 200%
- [x] Confirmation windows (firewall and public network in casting) dark like the app instead of the light system dialog

- Menu: top level Audio track, Subtitles, Playback ▸ (Speed), Video ▸ (Aspect ratio, 360°, Save screenshot), Always on top, Picture-in-Picture, Cast to TV, Open file, Settings, About: 10 entries. Checked on screen with submenus open.
- F1: single `BINDINGS` table in `input.rs` (48 rows) generates both shortcuts and the panel; `map_key` behaves as before (unchanged tests). Panel with descriptions on the left and keys on the right, measured with DirectWrite; balanced columns, scrolling with wheel and keys when it does not fit. Checked in Italian and German at 1920×1080, 1366×768 and 700×420 (at 150% equivalent to about 470×280 DIP, smaller than 1366×768 at 200%).
- The settings panel does not change in 3.O: new entries arrive with 3.P, which checks whether it needs to be divided into groups.
- Confirmation window: custom window with the app theme (dark frame, amber primary button), keyboard support (Tab, arrows, Enter, Esc), real buttons for Narrator, per-monitor DPI; test with `lanterna.exe --debug-ask [--debug-lang xx]` only in debug builds.

### 3.P Common features

- Gaps compared with VLC that affect most users. libmpv can already do almost all of them: add commands and entries, not libraries, so the installer does not grow.
- Subtitle delay: `sub-delay` property, 100 ms steps. Audio delay: `audio-delay`, 50 ms steps (Bluetooth headphones and speakers).
- Delays and tracks remembered per file: `ResumeEntry` (currently position, duration, date) gains subtitle delay, audio delay and selected tracks, optional (`#[serde(default)]`, so old files can still be read). They are also saved when the position is not to be resumed; remembered tracks take precedence over automatic language selection.
- Recent files: the resume table stores only a hash, so a separate list is needed in the core (`recent.json`, last 20 paths with position and duration; missing files are removed when displayed). Empty screen: "Continua a guardare" with up to 5 files, thumbnail (`thumbnails` module) and progress; menu: "Apri recenti ▸" with up to 10 files and "Cancella elenco". "Ricorda i file recenti" setting (on), which clears the list when turned off.
- Subtitle size: Small, Normal, Large, Very large (`sub-scale` 0.75 · 1 · 1.25 · 1.5), in the menu and as a default in settings. Dark background: `sub-border-style=background-box` for text subtitles (SRT, WebVTT); ASS retains its style and only changes size. Moving above the bar (`sub-pos`) must continue to work at every size.
- Repeat: Off, File (`loop-file`), Folder. The folder playlist belongs to the core (`playlist.rs`, currently without looping), so "Cartella" is implemented there: after the last file it returns to the first.
- Output device: list from `audio-device-list`, first entry "Predefinito di Windows" (`auto`, follows Windows changes). The selection is remembered by name; if the device is no longer available, the default is used with a message.
- Clearer dialogue: an FFmpeg audio filter (`af`) that compresses dynamic range and, when output is stereo and the track is multichannel, boosts the center channel in the downmix. Exact filter to be selected through listening tests on samples and a real film; choice remembered in settings. CPU load measured.
- Multiple files together: currently dragging opens only the first file (`wndproc.rs`, `DragQueryFileW` with index 0) and the second instance passes only one file. Multiple files dragged or selected in Windows Explorer become the playlist, in received order, replacing the folder playlist.

- [x] Core: delays and tracks in `ResumeEntry` with old-file compatibility; recent list; folder repeat in `playlist.rs`; playlist from a file list; new settings (subtitle size and background, recent files, clearer dialogue, audio device); all with tests
- [x] Windows: subtitle and audio delay (shortcuts, menu, messages), saved and restored per file
- [x] Windows: subtitle size and background in the menu and settings, including with the bar visible
- [x] Windows: repeat (file and folder) and audio output device
- [x] Windows: clearer dialogue, with a provisional filter; listening test is in `docs/user-checks.md`
- [x] Windows: recent files on the empty screen and in the menu, with a setting to turn them off
- [x] Windows: multiple files dragged or passed from Windows Explorer become the playlist
- [x] Settings panel divided into titled groups (Playback, Audio, Subtitles, Window) if new entries make it exceed one screen
- [x] New strings in all languages
- [x] Verification: tests and clippy; real test of each feature with screenshots; delays and tracks restored after closing; 3.O usability test; startup unchanged (Bluetooth headphones and HDMI output in `docs/user-checks.md`)
- [x] Release and site updated (0.5.0, 2026-12-18)

- Menu (11 top-level entries): Audio track ▸ (tracks, Delay: value, Reset delay, Output device ▸, Clearer dialogue), Subtitles ▸ (tracks, Load, Delay: value, Reset, Size ▸, Dark background), Playback ▸ (Speed ▸, Repeat ▸), Video ▸, Open recent ▸ (up to 10 files and Clear list).
- Shortcuts: G/H subtitle delay ±100 ms, Shift+G/Shift+H audio delay ±50 ms, D clearer dialogue, Ctrl+R repeat; on-screen message for every change; listed in the F1 panel.
- Clearer dialogue filters (provisional): compressor and limiter; with a multichannel track and stereo output, also a downmix that boosts the center channel (`pan=stereo|FL=FC+0.30*FL+0.30*BL+0.30*SL|…`).
- Output device read from the player’s mpv when the menu opens; if the remembered device is missing, Windows’ device is used with a warning, without forgetting the selection.
- Empty screen: title, Open file, then "Continua a guardare" with up to 5 unfinished files (thumbnail and progress), as many rows as fit in the window. Recent files are saved every 30 s during playback.
- Multiple files from Windows Explorer: Windows starts one process per file; requests arriving within 1.5 s of each other are combined into one playlist in name order (tested with 4 processes started together). `MultiSelectModel=Player` rejected: with a simple command Windows does not pass all files.
- Startup measured with `--measure` (release, median of 7 tests): 1080p 199-203 ms versus 189-211 before, HEVC 2160p 234-236 versus 226-227: within the noise.


### 3.Q Video, A-B repeat and playlist

- Features useful to a subset of users, chosen by the user on 2026-12-17. Excluded for now: open address, go to a time, subtitles from OpenSubtitles, YouTube.
- Fill screen: `panscan=1` crops the black bars until the window is filled (21:9 screens, letterboxed films); combines with the chosen aspect ratio; does not apply to 360° videos.
- A-B repeat: `ab-loop-a` and `ab-loop-b`. B first sets A, then B, then clears it; the section is visible on the progress bar; clears automatically when changing files.
- Rotate: 0°, 90°, 180°, 270° (`video-rotate`), added to the metadata rotation. The window adapts to the new dimensions according to 3.H; rotation is remembered per file like delays.
- Automatic deinterlacing, without an interface: for TV recordings (`.ts`, copied DVDs). Verify whether mpv 0.42 accepts `deinterlace=auto`; otherwise enable it only for tracks declared interlaced by the file. No cost on progressive video.
- Shuffle: random playlist order without repeats, the current file remains first; when off, returns to natural order from the current file. Combines with folder repeat (new order on each loop).
- Playlist panel: side panel with the app’s glass appearance, list of playlist files (folder or files opened together) with the current file highlighted; click or Enter to jump to a file; Ctrl+P or menu to open it, Esc or click on the video to close it; keyboard support and accessibility like the other panels. No playlist reordering or saving.

- [x] Core: rotation in the resume entry; shuffle order in `playlist.rs`; with tests (done with the 3.P core)
- [x] Windows: fill screen and rotation (with window adaptation)
- [x] Windows: A-B repeat with the section on the progress bar
- [x] Windows: automatic deinterlacing, verified on an interlaced sample and a progressive sample
- [x] Windows: shuffle and playlist panel
- [x] New strings in all languages
- [x] Verification: tests and clippy; real test of each feature with screenshots; 3.O usability test; startup unchanged
- [x] Release and site updated (0.6.0, 2026-12-18)

- Video menu: Fill screen (Z; `panscan`, disabled for 360° videos), Rotate ▸ 0°/90°/180°/270° (added to file rotation, remembered per file; the window adapts as when opening a file, including in Picture-in-Picture and when restored from maximized).
- Playback menu: Repeat A-B (B: first point, second point, clear; orange section on the bar, cleared on file change), Shuffle (disabled with one file), Playlist (Ctrl+P: side panel with current file highlighted, click or Enter to jump, Esc to close; Space and Enter activate the row only when the focus ring is visible).
- Deinterlacing: mpv 0.42 `deinterlace=auto` at startup; active on the interlaced MPEG-2 sample, off on progressive samples (integration test).
- New samples in `tools/make-samples.sh`: `mpeg2-interlaced.ts` and `rotated-90.mp4` (rotation in metadata).
- Startup (`--measure`, release, median of 7 tests): 1080p 156 ms versus 157 for 0.5.0; HEVC 2160p 208-247 versus 209-213, within the noise.
- Codex ran out of quota halfway through the work (2026-12-18): a Claude agent completed the rest.
### 3.R Locally generated and translated subtitles

- Request from 2026-12-17: generate subtitles from audio and translate them on the PC, without online services. VLC demonstrated this in January 2025 but has not released it yet (stable 3.0.24): this would be the feature with the clearest advantage.
- Speech recognition with whisper.cpp (MIT license) on the GPU (Vulkan, which works with AMD, NVIDIA and Intel), falling back to the processor. Audio extracted with libmpv or the included `ffmpeg.exe`.
- Size: nothing in the installer. The engine and model are downloaded on first request, with the size shown before download and SHA-256 verification, to `%LOCALAPPDATA%\Lanterna\models`; settings show the space used and allow deletion.
- Usage: Subtitles ▸ Generate subtitles… Generation starts at the current position and stays ahead of playback, so viewing can start immediately; subtitles appear as an additional track and are cached so the file can be reopened without regenerating them. Spoken language detected automatically and editable.
- Translation: whisper only translates into English; other languages need a translation model. Check licenses: NLLB is for non-commercial use only and must be excluded; compare MADLAD-400 (Apache 2.0), Opus-MT models (CC-BY 4.0, one per language pair) and a small language model with an open license.
- Translation with external models, in addition to local translation (which remains the default): consider.
  - Via API, with the user's key: Gemini, Claude, OpenAI, using only fast, inexpensive models (Flash, Haiku, mini tiers). Only subtitle text leaves the PC, not audio, and only after an explicit notice. Key stored in Windows Credential Manager, not in the settings file.
  - With models installed through apps on the PC: the ChatGPT and Claude desktop apps do not provide an interface for other programs; Ollama and LM Studio do (local server compatible with the OpenAI API), so one integration would cover both.
- Before building, run a test to decide the model, speed and feasibility; without a good result, stop this section there.

- [x] Preliminary test: whisper.cpp with Vulkan on the RX 6700 XT and on the processor alone, models of several sizes, on Italian and English speech (LibriVox readings of Pinocchio, about 10 minutes each: clean audio, quality will be lower in films); speed relative to real time, quality and memory measured; translation models compared for quality, size and license. Decisions recorded here

- Recognition results (2026-12-18), speed as a multiple of real time, word error rate in Italian:
  - GPU (Vulkan): large-v3-turbo q5_0 12-16× and 6.9% (574 MB, about 1 GB of VRAM); small q5_1 17× and 13%; medium q5_0 10× and 8%.
  - Processor only (Ryzen 5 3600, 6 threads): small q5_1 3× and 12-13% (190 MB); base 8-11× but 19-23%; turbo 1× (too slow).
  - All models detected the language correctly with `-l auto` (the whisper-cli default is `-l en`, do not use it). `--translate` into English: good with medium, turbo does not translate.
  - Turbo sometimes writes English in uppercase and skips the beginning: try `-mc 0` and VAD.
- Recognition decisions:
  - whisper.cpp as an external process (`whisper-cli`), downloaded on first request with SHA-256 verification; no added installer size and no conflict with other components' ggml.
  - whisper.cpp does not publish Windows binaries with Vulkan: build it in the project's CI (CMake and Vulkan SDK on the Windows runner) and publish it as an attachment to a service release (prerelease, never "Latest", so the automatic updater and website do not see it). Fallback: the official CPU build.
  - Model: large-v3-turbo q5_0 with a GPU, small q5_1 without one; a 30 s micro-test selects the smaller model if the first stays below 2× real time.
- Translation results (30 book lines and 30 film dialogue lines per direction):
  - Qwen2.5-1.5B, Qwen3-1.7B and Qwen3-4B (Apache 2.0): poor from English to Italian (2 out of 3 lines with errors for 4B).
  - Gemma 3 4B QAT q4_0 (Gemma terms of use, 2.5 GB, about 3.4 GB of VRAM, 5-12 s per 30 lines on the GPU): the best, handles idioms well, but about 1 line in 4-6 has an error and some invented words; also good into German and Japanese.
  - Opus-MT with CTranslate2 (86 MB per pair, processor only, 2-5 s per 30 lines): decent but literal with idioms, sometimes skips half a sentence; one language pair per model, almost always from or into English.
  - MADLAD-400: the official GGUF does not load in the current llama.cpp. NLLB excluded (non-commercial).
- Translation decisions:
  - Local: Gemma 3 4B via `llama-server` (Vulkan), downloaded only on request with the terms of use shown before download, in groups of 10 lines with 2 lines of context. Presented as approximate machine translation. Local translation is not offered without a suitable GPU (a 4B model takes minutes for 30 lines on the processor).
  - External, optional: one OpenAI API-compatible client covers Gemini, Claude and OpenAI (fast models: Flash, Haiku, mini tiers) with the user's key in Credential Manager, and Ollama or LM Studio locally. Only subtitle text leaves the PC, after an explicit notice.
- Architecture (decided on 2026-12-18):
  - External processes, children of Lanterna in a Job object (they close with it): `whisper-server.exe` keeps the model loaded and receives one chunk at a time via HTTP on 127.0.0.1; `ffmpeg.exe` (already included) extracts 30 s chunks at 16 kHz mono from the active audio track; `llama-server.exe` for local translation.
  - Files downloaded to `%LOCALAPPDATA%\Lanterna\models`, zip archives extracted with Windows `tar.exe` (available since Windows 10 1809). Subtitles generated in `%LOCALAPPDATA%\Lanterna\subtitles`, one per file, language and audio track, with a list of completed ranges.
  - Fixed catalog in code: URL, size and SHA-256 for each component. whisper engine from the project's service release; models from Hugging Face `ggerganov/whisper.cpp` and `ggml-org/gemma-3-4b-it-qat-GGUF` at a pinned revision; `llama-server` from the official llama.cpp Vulkan release.
  - No download without confirmation: the confirmation window says what will be downloaded, its size and where it will go.
- [x] Engine: Vulkan build of whisper.cpp in CI (tag `whisper-runtime-*`, service release not "Latest"), tested here on the GPU and processor only
  - `whisper-runtime-2` (whisper.cpp v1.9.6, Vulkan SDK 1.4.370.0, static MSVC runtime, backends loaded on demand): 19.5 MB. On the RX 6700 XT turbo q5_0 11.6× real time (including loading); processor only (`-ng`) small q5_1 2.4×; without the Vulkan backend it falls back to the processor. `whisper-runtime-1` (required the Visual C++ runtime) was deleted on 2026-12-18 along with its tag.
  - whisper-server: `POST /inference` multipart (`file`, `response_format=verbose_json`, `language`, `temperature`); the default language is `en`, so always send `auto` or the code. `POST /load` with `model=<percorso>` changes the model without restarting.
- [x] Core: component catalog, generated subtitle cache with completed ranges, selection of the next chunk ahead of playback, whisper-server and translation server clients (OpenAI-compatible API), with tests
- [x] Windows: generation ahead of playback, additional track, visible progress, cancellation
- [x] Translation into the preferred subtitle language
- [x] Settings: selected model, space used, deletion; text in all languages
- [x] Verification: tests and clippy; real test on Italian and English readings (real films, with music and noise, are in `docs/user-checks.md`); startup unchanged; no download without confirmation

- Subtitles menu: Generate subtitles… (then "Interrompi (NN%)" or "Annulla download (NN%)"), Spoken language ▸ (Automatic and the languages), Translate to <lingua> (preferred subtitle language, otherwise interface language; disabled if the language is already the target or if the subtitles are images).
- Download: confirmation with what, how much and where; 20 MB engine plus 574 MB accurate model with a dedicated graphics card (detected with Vulkan), otherwise 190 MB fast model; for local translation llama-server 31 MB plus Gemma 2.5 GB, with a link to the Gemma terms of use. `.part` for each download, size and SHA-256 verification, zips extracted with `tar.exe`.
- Times on this PC: from click to first line 6.2 s with the accurate model (then 22× real time), 5.3 s with the fast model; local translation ready in 5.2 s, first translated lines in 3.4 s. At the end of the ahead-of-playback window, generation completes the rest of the file in the background.
- Online translation: OpenAI, Google Gemini, Anthropic Claude, Ollama and LM Studio on the PC, or another OpenAI-compatible service. Key in Windows Credential Manager per service and address, never in `settings.toml` or logs; notice before the first submission (subtitle text only); `http://` to another computer rejected if there is a key; no redirects followed.
- ffmpeg.exe rebuilt with the PCM encoder and WAV muxer for audio chunks (+11 KB, startup unchanged: 1080p 160 ms, HEVC 2160p 198 ms).
- Code review: cache writes with unique temporary names and one writer per entry, translation tied to the generation that produced it, cancellation also stops ffmpeg and HTTP requests, processes in the Job object created suspended, casting stops generation and translation, Cyrillic text subtitles decoded in cp1251.
- [x] Release and website updated (0.7.0, 2026-12-18)

### 3.S Insta360 video (.insv)

- Request from 2026-12-18: open `.insv` videos from Insta360 360 cameras and watch them as normal 360° video, with dragging, zoom and the compass from 3.D.
- What an `.insv` is: a normal MP4 (H.265, sometimes H.264, AAC audio) with a proprietary block at the end. The block ends with the signature `8db42d694ccc418790edff439fe026bf` and contains the model, lens calibration (`offset_v3`, `offset_v6`, `offset_v8`), gyroscope, exposure and GPS. libmpv already opens it, but shows only one lens as a fisheye circle, and `.insv` is not among the recognized extensions.
- Layouts to recognize on load:
  - one file with two video tracks, one per lens (X4, X4 Air, X5, X6);
  - two files per recording, `_00_` and `_10_` (ONE X, X2, X3 at 5.7K and above);
  - a single file (X2, X3 below 5.7K): layout to verify with a real file;
  - `.lrv`: low-resolution preview with the two circles side by side in the same frame (reversed order on X4).
- Long recordings are split into parts, linked by a reference to the "prima parte" in the final block.
- Proposal: combine the two lenses into one image with mpv's `lavfi-complex` (`hstack` of the two tracks, or of the track from the `_10_` file loaded as an `external-file`), then render with a "doppio fisheye → prospettica" GLSL shader on the GPU, alongside the equirectangular shader from 3.D. No intermediate conversion to equirectangular or CPU `v360` filter.
- Main risk: `hstack` runs on the CPU, so hardware-decoded frames must be copied to memory (`hwdec=auto-copy`). With two 3840×3840 streams at 30 fps that is about 1.3 GB/s. Measure this first. If it is too slow: combine on the GPU if the FFmpeg build has a suitable filter (Vulkan), otherwise `LRV` preview or notice (see the decision below).
- Calibration: without it, fixed field of view of about 200–205° per lens and a visible seam. With `offset_v3` (k1 k2 k3 p1 p2 ξ per lens), the seam improves. Reference for reading the final block: `telemetry-parser` by AdrianEddy (author of Gyroflow); check its license before using it as a dependency.
- Outside this phase: FlowState stabilization and horizon leveling with the gyroscope, equirectangular export, `.insp` photos, stitching while casting to TV (the file is cast as is). macOS reuses core detection and shader.
- Information about models other than the ONE X2 comes from web research, not real files.
- User's files (`C:\Users\frazz\Desktop\360\INSV`, do not modify or copy into the repo): 13 recordings from an Insta360 ONE X2 in 5.7K mode, all in `_00_`/`_10_` pairs, plus `LRV_..._11_...insv` previews.
  - Each file: one H.264 Main 2880×2880 video track at 25 fps (`yuvj420p`) and one AAC 128 kb/s audio track; `_10_` also has audio. Durations differ by less than 40 ms. No rotation in metadata.
  - The final block (version 3) is present only in `_00_` and the preview: `_10_` does not have it, so model and calibration are always read from the `_00_` file.
  - Text calibration in the final block, for example `2_1482.470_1513.140_1518.280_0.492_-1.413_-178.142_1482.010_4550.000_1515.690_-0.543_-1.860_-0.179_6080_3040_...`: radius, x center, y center and three angles for each lens, plus the calibration space dimensions (6080×3040). The third angle minus 90° is the lens rotation; the second lens center is offset in x in sensor space. The roll of about −178° explains the upside-down image.
  - `LRV` preview: 736×368, the two circles side by side in the same frame, upside down.
  - Recordings over 4 GB (up to 5 GB) are not split into parts: joining parts is not needed for this camera.
  - Estimated CPU stitching load: two 2880×2880 streams at 25 fps, about 0.6 GB/s of copies, much less than the 3840×3840 case.
- Calibration in other models (same final block, version 3, signature written in ASCII at the end of the file): `Insta360 X5` `v0.8.50_build1*p2_2646.039_2688.390_2703.290_0.372_-0.441_90.142_2651.758_8078.340_2692.770_-0.361_-0.363_89.439_10752_5376_...`; `Insta360 OneRS` `...*o2_1632.300_1605.970_1629.610_-0.045_-0.138_179.385_..._6528_3264_...`; `Insta360 X3` `...*p2_2886.200_2971.070_3001.140_0.050_-0.146_90.082_..._11904_5952_...`. Six values per lens (radius, x center, y center and three angles) plus the calibration space dimensions; the initial letter (`o`, `p`, `q`) does not depend on the model: it is the protobuf field length byte. Extended `2_...` variants with additional distortion coefficients follow.
- DJI Osmo 360 `.osv`: no Insta360 block. Metadata is protobuf (`dvtm_oq101.proto`, "Osmo 360") in `djmd` data tracks: lens calibration is in the first sample, orientation (quaternions at 1 kHz) in every sample (see 3.T).

- [x] Analyze the user's files (ONE X2): tracks, resolutions, audio, final block, calibration, preview
- [x] Obtain a two-track `.insv` in a single file (X5, in `C:\WebDev\campioni-360`) and record the same details
- [ ] Obtain an Insta360 recording split into parts, if one exists
  - One real part is available (X3, Zenodo): its `file_group` numbering confirms the rule used for joining; a complete set of parts is still missing
- [x] Short, small versions of the test files in `samples/insta360/` using `tools/make-samples.sh` and `tools/inject-insta360.py`, generated from scratch (pair, two tracks, side-by-side preview, missing companion)
- [x] Disposable feasibility test at 5.7K (ONE X2, file pair): `external-files` with the `_10_` file and `lavfi-complex=[vid1][vid2]hstack[vo];[aid1]anull[ao]` produce a smooth 5760×2880 frame. Result: CPU stitching with `hwdec=d3d11va-copy`
  - Without stitching (`_00_` only, d3d11va): first frame 0.12 s, 0 dropped, CPU 1.4% of one core, 280 MB
  - Stitching with `d3d11va-copy`: first frame 0.43 s, 0 frames dropped in 30 s, A/V aligned, CPU 53% of one core (4.4% of the machine), 734 MB; video seeks in 0.2–0.4 s
  - Stitching with software decoding: 0 dropped but 2.4 cores and 1 GB; with `auto-safe` mpv falls back to `d3d11va-copy` on its own (hardware frames cannot enter `hstack`)
  - With the graph active `hwdec-current`, `decoder-frame-drop-count` and `container-fps` are unavailable: the code must not rely on them
  - The circles come out rotated by about 90° and the `_00_` lens is on the left: the shader must apply the calibration angles
- [x] Repeat the test on the samples downloaded to `C:\WebDev\campioni-360` (outside the repo, sources and licenses in `SOURCES.md`)
  - Smooth, 0 frames dropped: ONE RS 1-inch (3072² H.264 24 fps pair, 51% of one core, 821 MB), X3 (2880² H.264 30 fps pair, 57%, 746 MB), GoPro MAX `.360` (two 4096×1344 HEVC tracks joined with `vstack`, 32%, 410 MB)
  - Not smooth: X5 and DJI Osmo 360 (two 3840×3840 HEVC 25 fps tracks in one file): about 200–270 frames dropped in 24 s and audio up to 6 s ahead, with or without hardware decoding. None of the attempted remedies help (downscaling to 2880, decoder threads, `d3d11va` without copying)
  - Cause: on this PC (Radeon RX 6700 XT) the graphics card decodes the two tracks at about 1.2 times real time even without copying frames (8.2 s for 10 s of video with `ffmpeg -hwaccel_output_format d3d11`). The margin is too small for copying, stitching and rendering
  - A single X5 lens (`vid=1`) is smooth
- Lowering resolution according to PC capability does not reduce decoding load: H.265 is always decoded at full resolution (downscaling to 2880 after decoding did not help) and X5 has only I and P frames (2 I frames per 100), so frames cannot be skipped without losing all frames up to the next keyframe (keyframes only: 0.5 fps)
- User decision (2026-12-18): no lightweight version prepared in the background and no single-lens view. Every `.insv` is always shown as a 360° panorama, never as two circles side by side, including `LRV` previews.
- [x] Two-track 8K video (X5, Osmo 360) when decoding cannot keep up: check throughout playback whether it keeps pace (progress and A/V delay over the last 3 s, ignoring startup, seeks, pauses and speed changes; X5 keeps up for 3–16 s and then slows down). If it cannot keep up and an `LRV` preview is alongside it, switch to that in 360° with a notice, at the same position and with the same view; otherwise the full file remains at 360° with a notice that it may be slow on the PC
- [x] Investigate GPU stitching without copies (FFmpeg with Vulkan and Vulkan filters, or a second texture in a libplacebo shader): useful only if decoding itself keeps up; also test on NVIDIA and Intel cards
  - Result: the limit was not copying but libmpv's `d3d11va-copy` path, which drops to about 0.4× after 3–16 s even with `vo=null`. FFmpeg alone decodes, copies and stitches X5 on the CPU at 1.37× for the entire file; everything on the GPU with Vulkan (decoding and stitching with the `libplacebo` filter) achieves 1.30×, the same decoding limit
  - Fix: stitched files use `hwdec=d3d12va-copy,auto-copy-safe`. X5 with libmpv and `gpu-next`: 1.00×, 0 frames dropped, A/V aligned, and no slowness notice in the app; X3, ONE RS and ONE X2 unchanged (1.00×, 0 dropped). Without D3D12 video (and on macOS) it falls back to `auto-copy-safe`
  - Second texture in the shader: impossible without modifying mpv (hooks see only the planes of the current frame). Vulkan: FFmpeg 9 has no `hstack_vulkan`, d3d11→Vulkan mapping does not exist and all rendering would have to move to `gpu-api=vulkan`; no gain on X5. D3D11: no filter for placing frames side by side, would need our own FFmpeg filter
  - DJI Osmo 360 remains slow (two 10-bit 3840² HEVC streams): decoding 1.6× but CPU copying and stitching 0.8×. Only for 10-bit files like this, stitching without copies would be needed (our own d3d11 filter); not tested on NVIDIA and Intel cards
- [x] Compare with Insta360 Studio 6.1.2 on the same PC: Studio does not play the 8K X5 file smoothly either. It decodes both tracks at full resolution on the graphics card (video decoder at 83% average, peaks at 100%) and runs in slow motion, about 0.5 times real time (~12 fps); it creates no previews or cache files. The limit is this card's decoding, not Lanterna: a clear notice and a smooth reduced view would already be better than Studio
- [x] Core: read the Insta360 final block (signature, record index, model, text calibration), with tests on samples and truncated or damaged files; an unreadable block never prevents opening (`core/src/insta360.rs`)
- [x] Core: also read first part, `pano_record_type` and `offset_v3` distortion coefficients — `TrailerInfo` now holds `file_group` (field 26), `fov_type` (47), `offset_v3` (54), `focus_sensor` (57), `expect_output_type` (58); verified on real ONE X2, X3 (incl. split-recording `file_group` kind 12 index 20 `identify` on Zenodo), X4, X5 and ONE RS 1-inch files. Seam overlap MAE (all / sharp frames) across `(a) current`, `(b) best hfov`, `(c) offset_v3 + window_crop_info`, `(d) offset_v3 alone`: ONE X2 (13 clips, 65 frames) 20.98/28.56, 19.74/27.27 (92.0°), 19.46/27.10, 25.18/35.10; X3 (2 clips, 12 frames) 36.21/42.06, 36.21/42.06 (95.0°), 36.00/41.99, 46.68/53.92; X4 (7 frames) 33.11/39.37, 24.73/30.12 (92.0°), 23.31/28.39, 39.30/46.59; X5 (7 frames) 28.91/31.47, 28.04/30.54 (95.5°), 33.93/35.86, 36.21/38.57 (far sky/horizon 7.69 vs 7.46, NCC 0.890 vs 0.905); ONE RS 1-inch (7 frames) 36.71/37.96, 32.06/32.92 (94.5°), 32.14/33.33, 48.05/48.70. Code and shaders left unchanged: `(c)` does not consistently beat `(a)` and `(b)` across all cameras (ties `(b)` on ONE X2/X3/ONE RS, regresses on X5), and `(b)`'s gain cannot be fixed in the equidistant model by `window_crop_info` with one shared `half_fov` (optimal cropped `half_fov` varies from 96.4° on ONE RS to 98.2° on X3).
- [x] Core: recognize the layout (two tracks, file pair, side-by-side preview), find the `_10_` companion file from `_00_` and vice versa, new "doppio fisheye" projection type in `projection.rs`
- [x] Core: configure mpv to combine the two lenses (tracks or companion file) and return to normal settings for the next file; opening `_10_` opens the pair as `_00_`
- [x] Core: dual fisheye → perspective shader with field of view, order and rotation per lens and soft blending in the overlap area, from text calibration (equidistant lens), otherwise defaults
- [x] Core: join the parts of a long recording into a single timeline (mpv EDL playlist), shared with GoPro and DJI chapters from 3.T
- [x] Formats: `insv` among video extensions (`core/src/formats.rs` and count tests), Open dialog, installer associations, `setup/testdata/inno-registry.txt`, `docs/core-spec.md` and count on the website
- [x] Folder playlist: a recording appears only once (hide `_10_` when `_00_` exists, and the `LRV_..._11_...insv` or `.lrv` preview when the original exists; a preview on its own still opens, at 360° like the original)
- [x] Seek bar thumbnails: straight crop of one lens, not the two circles
- [x] Windows: dragging, zoom, compass and menu item from 3.D also for dual fisheye; clear notice if the companion file is missing (the panorama shows only half from the available lens, the rest black)
- [x] Verification: tests and clippy; test in the app with real files (ONE X2, X3, ONE RS, X5, LRV preview) and normal videos after an `.insv`; X3 and ONE X2 at full speed without dropped frames, X5 with notice after slowdown
- [x] Fix remaining minor points from the final review (LRV preview not opening, delayed notice on the next file, file reads on the event thread, casting during preview, two-track files with one unusable lens, duplicate calculations in the shader, camera adjustments also tied to the model, deterministic samples, X5 read-ahead)
- [x] Notices with icons: yellow triangle for warnings, red circle for errors (file that does not open, etc.); warnings and errors remain for 8 s. X5 test: no cache or read-ahead option helps, the limit is copying frames from the graphics card (one track: 0.46× with copying, 1.0× without)
- [x] Level the horizon with fixed correction from the accelerometer (first 10 s), "Raddrizza orizzonte" item in the 360 menu, enabled by default: verified on X5, ONE X2 and ONE RS 1 inch (including LRV preview)
- [x] Leveling for X3 and X4: sensor axes verified on tilted videos (X3: forward and right reversed relative to X5; X4 same as X5), also corrected X4 lens positions (calibration in 8000×6000 space)
- [x] Continuous leveling for videos in motion (motorcycle, bicycle, handheld): frame-by-frame orientation from gyroscope and accelerometer; the fixed correction from the first 10 s is insufficient and is not enabled on these videos. Done for X3, X4 and ONE RS 1 inch (gyroscope verified on real videos); ONE X2 added later (2026-12-18): gyroscope in rad/s on the accelerometer axes, tested on five of the user's handheld recordings (the native axes beat all 48 permutations, with a margin of 1.58–2.25 on four and 1.24 on one; best scale exactly rad/s on all; 1.7 to 3.6 times better than without gyroscope) and verified in the app against leveling turned off. X5 keeps fixed leveling: no original handheld or tilted X5 footage found online (searched Gyroflow, telemetry-parser, 360rumors, Bennetts, mirame360, Zenodo, archive.org)
- [x] Instead of the compass, a small sphere with three axes in 360° videos (red right, green up, blue forward with the N) showing the viewing direction
- [x] Low-resolution preview opened by the user (double click, Open, drop, recents) while both full-resolution lens files are next to it: Windows asks whether to play at full resolution; with one file missing the preview plays without asking. macOS and Linux recorded as a gap in the parity matrix
- [ ] Release and website updated (website and release-notes draft updated; split-recording and full-resolution prompt await the next published release)

### 3.T Other camera formats

- Request from 2026-12-18: evaluate the most common "strani" formats beyond Insta360 (GoPro, RED and similar). The items below are ordered by how many people encounter them; decide with the user which to implement and in what order before starting.
- Already covered: many extensions are already recognized (`.mts`, `.m2ts`, `.tod`, `.mxf`, `.wtv`, `.dvr-ms`, `.dav`, `.lrv`, `.vob`), and mpv's gpu-next already handles HDR, HLG and the Dolby Vision base layer. DJI `.osv` is supported and GoPro MAX `.360` opens and joins chapters. GoPro MAX panorama rendering, DJI `.lrf` and JVC `.mod` remain open.
- Excluded for a free player for everyone: RED `.r3d`, ARRIRAW `.ari`, Canon `.crm`, Sony X-OCN. They require proprietary SDKs with unclear redistribution licenses, and their users work with professional software. Blackmagic `.braw` only if the free SDK can be redistributed. ProRes RAW is read by FFmpeg 8: check the included version.
- Items marked "da verificare" come from quick web searches, not tests.
- Test files downloaded on 2026-12-18 to `C:\WebDev\campioni-formati` (outside the repo, sources in `SOURCES.md`): AVCHD `.mts` (Canon and Sony), JVC `.mod`, RED `.r3d`, individual GoPro files with GPMF (HERO5, HERO8, HERO10, MAX). Not found online without an account: GoPro and DJI split into chapters, log video, motion photos, iPhone spatial video, `.braw`, ARRIRAW, Canon `.crm`

- [x] Decide with the user which items to implement and in what order
  - decided: split recordings, AVCHD + `.mod` + RAW notice, GoPro MAX `.360`, Log video + iPhone spatial video; `.braw` playback excluded
- [x] Recordings split into chapters (GoPro `GX01xxxx`/`GX02xxxx`, DJI `_001`/`_002`, Insta360): recognize them in the folder and play them as one video with a single timeline (mpv EDL)
  - Verified with synthetic libmpv fixtures for GoPro, explicitly numbered DJI and paired Insta360 using trailer group IDs, including starts and seeks across the shared timeline. Joined 360 recordings use fixed levelling from the first part where supported.
- [x] GoPro MAX `.360`: two tracks in EAC projection (equi-angular cubemap), EAC shader with the same track stitching as 3.S; orientation from the GPMF track (to verify)
  - Verified on the real 5.6K file (Windows): faces, stitch lines and borders render straight, real time with 0 dropped frames. Not done: GPMF levelling, 3K mode, macOS and Linux cubemap pass.
- [x] Log video (DJI D-Log and D-Log M, Sony S-Log, Panasonic V-Log, Apple Log): option to correct colors to Rec.709 with a LUT; manufacturer LUT licenses to verify
  - Video > Log colors on all three apps: S-Log3 (S-Gamut3 and Cine), V-Log, D-Log, Apple Log from the published formulas, plus the user's `.cube`; D-Log M only through a `.cube` (no published curve). Verified on Windows with the real S-Log3 file; the macOS and Linux render-API path and Swift/GTK code were not run.
- [x] AVCHD: open the `BDMV` folder and join split clips; add `.mod`
- Motion photos (iPhone Live Photo, Samsung and Google photos with embedded video) moved to phase 7 (image viewer).
- [x] DJI Osmo 360 `.osv` at 360°: the two tracks (10-bit 3840² HEVC, one per lens, no Insta360 block) are combined like a two-track `.insv` and viewed with the dual fisheye shader from 3.S, with nominal lenses (200°), without horizon leveling; `osv` among video extensions, installer and `docs/core-spec.md`; synthetic sample `samples/insta360/CAM_20990101000000_0001_D.OSV` and tests. Verified in the app on the real file: stitched panorama, initial view on the lens from track 0 (toward the driver, in the sample)
  - On this PC the Osmo 360 cannot keep up: mpv keeps the clock and audio on pace by dropping frames (about 11 per second), so progress and A/V delay were not enough to detect it. The speed check from 3.S now also counts dropped frames (`frame-drop-count`, too slow if frames are dropped in more than half the intervals over the last 3 s): the notice appears after about 6 s; X5 and ONE X2 without notices
- [x] DJI Osmo 360: stitching with actual calibration and "davanti" lens
  - Calibration is in the first sample of the `djmd` data track (protobuf `dvtm_oq101`, `StreamMeta` field 6 `PanoDewarpParams`): focal length, center, polynomial in θ (k1–k5) and three angles per lens. Reference for field names: telemetry-parser by AdrianEddy (MIT/Apache), our own code (`core/src/dji.rs`)
  - The shader now accepts a polynomial in θ per lens (all zeros = equidistant as before). The direction of DJI angles was found by measuring the seam on the real file: error in the overlap area from 22.0 (nominal lenses) to 14.1, and ±0.75° on yaw or roll of the rear lens brings it back to 16–19
  - The "davanti" lens (yaw ≈ 0°) is on track 1: the view starts there, and the thumbnail crops that lens. Verified in the app and with the actual shader while viewing the seam from the side
- [x] DJI Osmo 360 II (and Osmo 360 Air, Avata 360, same `wa530` schema): calibration in field 5 of `StreamMeta`, front lens on track 0; verified in the app on a real file (`campioni-360/dji-osmo360-ii`)
- [ ] DJI Osmo 360 and 360 II: horizon leveling. The 360 II also saves raw gyroscope (rad/s) and accelerometer (g) readings, already read by `dji::read_motion`; the only 360 II file found is a motorcycle riding straight on a level road (gravity always on the sensor's z axis), so the horizontal axes cannot be verified. Motion data is read (`dji::read_motion`: about 40 orientation quaternions per frame at 1 kHz, already fused by the camera, and angular velocity derived from them; the Osmo 360 does not save raw gyroscope and accelerometer readings, and `camera_acc` is acceleration without gravity). Not enabled: in the sample, orientation in the first 4 s indicates a 20° tilt that the image does not show, and afterward gives about 5° versus the roughly 2° visible on poles, so the mapping between sensor axes and view cannot be verified. A clearly tilted Osmo 360 video is needed
- [ ] DJI `.lrf` previews (extension, layout and switching to the preview when the `.osv` cannot keep up): a real file is needed. No public `.lrf` found on 2026-12-18 (Gyroflow, telemetry-parser, DJI pages, mirame360, Zenodo, archive.org, Reddit)
- [x] iPhone spatial video (MV-HEVC): at least the base view; stereo view if FFmpeg decodes it (to verify)
  - The base view plays flat at its own size and no 360 or side-by-side misreading (checked on two sample files, not a real iPhone file); no stereo viewing.
  - Hardware decoders (d3d11va, d3d11va-copy, d3d12va-copy) give a mostly green, torn picture for `pico-mv-hevc.mp4` (the same size of ordinary HEVC decodes correctly in hardware; `multiview.mov` is fine in every mode). Files whose sample entry has an `lhvC` box therefore open with `hwdec=no` for that file only: measured cost about 0.25 of a core at 1080p30 and about one core at 2048x1536 at 60 fps, with no dropped frames. The rendering test compares pixels with software decoding.
- Blackmagic `.braw` playback is excluded by choice.
- [x] Clear notice for unsupported RAW formats (`.r3d`, `.ari`, `.crm`) instead of a generic error
- [ ] Check with real files not found so far: a complete AVCHD card, complete split sets from DJI and Insta360, V-Log, D-Log and Apple Log clips, an iPhone spatial video, a GoPro MAX 3K recording

### 3.U Automatic subtitle translation

- Request from 2026-12-18: if the displayed subtitles are in a language other than the selected one, Lanterna offers AI translation; with the option enabled it translates automatically and shows the translated track, while the original remains selectable.
- Approved design: `docs/superpowers/specs/2026-12-18-auto-translate-subtitles-design.md` (read it before each step; decisions made after review are in the "Calls made after the builder check" section).
- Architecture: decisions are in pure functions in `windows/src/speech/auto.rs` with tests; per-file state and flow in `windows/src/app/auto_translate_ui.rs`; blocking dialogs run on a thread and respond with events, as today.
- User choices are explicitly signaled: `Action::Subtitle` menu (`menu_ui.rs`), `S` key (`cycle_subtitles` in `app.rs`) and subtitle mode in settings call `auto_user_chose_subtitle()`; Lanterna's selections go through `swap_track`, which does not write `FilePrefs`.
- Verification commands: `cargo test --workspace` and `cargo clippy --all-targets` without warnings; interface tests send messages to the window and capture it, without global input.
- New text (it.toml is the reference; Codex translates the other nine languages): `translate_ask_text` with `{source}` and `{target}`, `translate_ask_yes`, `translate_ask_no`, `translate_ask_never`, `setting_translate_auto`, `setting_translate_auto_hint` (warns about online service credit), `translate_working` ("Traduzione dei sottotitoli…").

- [x] Pure logic in `windows/src/speech/auto.rs`, with tests
  - `known_language(tag: Option<&str>) -> Option<&str>`: `None` for a missing or empty tag, `und`, `mis`, `mul`, `zxx`.
  - `needs_translation(&Need) -> bool` with `Need { selected_lang: Option<String>, selected_is_text: bool, other_langs: Vec<Option<String>>, target: String, available: bool }` (`available` = local file and no TV): true only with the four conditions from the design.
  - `decide(&Inputs) -> AutoAction` with `AutoAction { Nothing, Ask, Start }` and `Inputs { needed, option_on, never_ask, engine_ready, dialog_open, file: FileState }`, `FileState { asked, declined, took_over, started }`: Ask only with the option off, never twice per file, never with an open dialog; Start only with the option on and engine ready; nothing after `took_over`.
  - `position_covered(covered: &[(f64, f64)], position: f64) -> bool` with `planner::GAP_EPS` tolerance.
  - Tests: unknown tags, same language with different codes (`eng`/`en`), track in target language already present, image subtitles, "No" and "Non chiedere più", engine not ready with option on (no Ask), position at the edge of a range.
- [x] Core settings: `translate_auto: bool` and `translate_never_ask: bool` in `core/src/settings.rs`, both `false` in `for_language`; test that the saved and reloaded file preserves them and that an old file without the fields loads with `false`
- [x] Confirmation window with "Non chiedere più" checkbox
  - `confirm::show_with_check(owner, text, buttons, check: &str) -> windows::core::Result<(bool, bool)>` (answer, checkbox) and `dialogs::ask_with_check(...) -> (bool, bool)` with fallback without a checkbox on `MessageBoxW`; new `Buttons::Translate` with `translate_ask_yes` / `translate_ask_no` labels.
  - The checkbox is between the text and buttons in `Layout`; Tab cycles through three stops; Space toggles the checkbox.
  - Layout test (checkbox below text, above buttons, window taller by `BUTTON_H` plus the checkbox); visual test by capturing the window.
- [x] Engine ready without dialogs
  - `engine_ready(engine, gpu: Option<Gpu>, missing_local: bool, online_usable: bool, notice_ok: bool) -> bool` in `auto.rs`, with tests; the GPU is detected once per session on a thread (`TranslateEvent::Gpu(Gpu)`), until it is known the local engine is not ready.
  - Automatic start does not go through the `translate_launch` branch that opens `translation_setup`.
- [x] Prompt and start flow in `windows/src/app/auto_translate_ui.rs`
  - `auto_check()` called from `on_loaded`, from `on_state` (after `translate_state`) and when the generated track gets its language (`SpeechEvent::Track` and `Cached`); applies `decide`.
  - Ask: thread with `dialogs::ask_with_check`, answer as `TranslateEvent::AutoAnswer { path, yes, never }`. No: `declined` for the file; checkbox checked: `translate_never_ask = true` saved.
  - Yes (and enabling from settings): `translate_auto = true` saved and start with the `enabling` flag. `Finished` with `Declined`, `Cancelled` or `Failed(Download)` for an `enabling` run, or `SetupDone(None)` while `enabling`, reset `translate_auto = false` and save. Local engine without a dedicated card: `translation_setup` opens and, if completed, the engine becomes `Online`.
  - Manually stopping an automatic translation (Translate menu) marks `took_over` for the file: nothing restarts or is reselected until the next load.
  - Tests for per-file state transitions that do not require the window (functions in `auto.rs`).
- [x] Hide the original while waiting
  - `Player::set_subtitle_visibility(&self, visible: bool) -> Result<()>` in `core/src/player.rs` (`sub-visibility` property, no write to `FilePrefs`), made visible again on every file load; integration test that reads the property.
  - On automatic start: hidden; on `TrackAdded` with the translated track id: selected via `swap_track` and visible again; on unsuccessful `Finished`, cancellation or `auto_user_chose_subtitle()`: visible immediately, `took_over` for the file, the translated track arrives without being selected.
- [x] Translations already saved on opening
  - `translate::check_cache(dirs, media, target, source_tag) -> Option<PathBuf>` on a thread, event `TranslateEvent::Cached { path, srt, target }`; for video tracks the tag is derived as in `translate_resolve_source` (`e<ff_index>` or `file_tag`), for generated tracks from the generated entry key when it appears.
  - The track is always added, selected only with the option on (and then translation of what is missing resumes); it counts as a track in the target language for the prompt.
  - Test with a fake cache in a temporary folder, as in `translate.rs`.
- [x] "Traduzione dei sottotitoli…" indicator
  - The worker sends `TranslateEvent::Covered { session, ranges }` at each step; the indicator is visible if an automatic translation is in progress and `position_covered` is false.
  - New `Glass` in `ui/scene.rs` with a spinning ring and `translate_working` text, driven by `Ui::set_working(Option<&str>) -> bool`; its own timer (about 30 fps) only while visible.
  - Position: bottom center, above the subtitle area (`bar_top_inset_px` when controls are visible), away from compass and OSD; in Picture-in-Picture only if there is enough room. Decide by looking at captures.
- [x] Settings: `RowId::TranslateAuto = 20`, toggle after `TranslationService` with the credit hint (verify that toggle rows render the hint, otherwise add it); enabling it with the engine not ready starts the same flow as "Sì"; update `rows_for` test lists
- [x] Text in ten languages (Codex, then `cargo build` which checks keys and placeholders)
- [x] Verification: tests and clippy; real tests with a video with embedded English subtitles, one with generated English subtitles and one already in Italian (no prompt); prompt, "No", "Non chiedere più", "Sì" with setup canceled (option off again); no original subtitles visible while waiting; indicator after a seek forward; reopening with translation already saved
  - Tests from 2026-12-18 on the first 30 minutes of 21, 300 and 1917 (local copies, NAS remains untouched): all passed. Download of 2.5 GB translation models in 52 s; from "Sì" to first Italian line about 83 s including download, 7.5 s with the model already present; 30 minutes of film translated in about 100 s; subtitles generated and then translated: first Italian line at 9.8 s. `FilePrefs` untouched by automatic selections.
  - Watch: with each translated group the track is removed and re-added (already the case for manual translation), for about 5 ms no subtitle is selected; not visible in captures.
- [x] Documentation: `docs/windows-app-spec.md` (automatic translation) and `docs/user-checks.md` for tests on real films
- Note from 2026-12-18: 3.V replaces everything in 3.U concerning online services, the key, credit and the switch to `Online` on a PC without a dedicated card; the checked steps above describe the state at that time.

### 3.V Hy-MT3 translation models, PC checks and local-only translation

- Request from 2026-12-18: translation becomes entirely local and adapts to the PC. Lanterna reads the graphics card (name, type, memory) and processor, chooses the best model, allows selection from a closed list and never sends text outside the PC; online services (OpenAI, Gemini, Claude, Ollama, LM Studio, other) are removed.
- Approved design: `docs/superpowers/specs/2026-12-18-translation-models-design.md` (read it before each step; decisions after review are in "Calls made after the builder check"). `translate_auto` and `translate_never_ask` are from 3.U and have never been released (0.7.1 does not have them): no migration for "vecchi utenti online"; old files only need to load, ignoring online fields.
- Decision from 2026-12-18 (user): online services, `TranslationEngine` and the Gemma entry are also removed from the core. The unpublished `linux-development` branch still uses them (`linux/src/speech/form.rs`, `linux/src/speech/translate.rs`): it will need adapting when the branches are merged.
- Architecture: pure, tested decisions in a new `windows/src/speech/models.rs` (`choose`, processor requirements, calibration); hardware detection in `windows/src/speech/gpu.rs` with pure parts separated from system calls; flow in `app/auto_translate_ui.rs` and `speech/translate.rs`.
- Device: the device selected by detection is used by `llama-server` (b13435) and `whisper-server` (v1.9.6) with the variable `GGML_VK_VISIBLE_DEVICES=<indice Vulkan>` (present in both `ggml-vulkan.dll` files; whisper's `-dev N` and llama's `--device Vulkan<N>` use ggml numbering, which may differ). Processor path: `llama-server` with `-ngl 0 --device none`, `whisper-server` with `-ng`, and the variable removed from the child's environment (otherwise it inherits the parent's).
- Heap: no Vulkan crate; `gpu.rs` loads `vulkan-1.dll` with `libloading` and declares types by hand. Add `vkGetPhysicalDeviceMemoryProperties` (520 bytes, `memoryHeapCount` at 260, `memoryHeaps[16]` at 264, 16 bytes each, `size: u64` + `flags: u32`, `VK_MEMORY_HEAP_DEVICE_LOCAL_BIT = 1`) and `deviceName` (256 bytes at offset 20). Win32 (features already enabled): `GlobalMemoryStatusEx`, `IsProcessorFeaturePresent(PF_AVX2_INSTRUCTIONS_AVAILABLE)`, `std::thread::available_parallelism`, CPU name from `HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0\ProcessorNameString`.
- Design values: Accurate (7B) selectable with a dedicated card ≥ 7.5 GiB; Light (1.8B) on a dedicated card ≥ 2 GiB, otherwise on the processor if the check passes; Auto = 7B on GPU with heap ≥ 10 GiB, then 1.8B on GPU, then 1.8B on CPU, then unavailable; integrated = "nessuna scheda" for translation; "Generati: Accurato" not selectable without a card or with heap < 2 GiB. Requirements before download (CPU only): AVX2, ≥ 4 logical processors, ≥ 4 GiB RAM, ≥ 2 GiB available. Calibration (CPU only): 10 fixed English lines, ≤ 20 s.
- Verification: `cargo test --workspace` and `cargo clippy --all-targets` without warnings; interface tests with messages to the window and capture, without global input. Every step leaves the area buildable and tests green; visible behavior changes only from step 6 (step 8 enables the rest).
- Text: `windows-kit/build.rs` rejects languages with keys, placeholders or number of `?` different from `it.toml`. Each step that adds, removes or changes keys does so in all ten languages together (temporarily in English in the eight other than it/en; step 9 translates them). New keys (indicative names): `setting_graphics_card`, `graphics_card_value` (`{name}`, `{size}`), `graphics_card_none`, `graphics_card_reading`, `setting_translation_model`, `translation_model_auto/_light/_accurate`, `translation_model_hint_*`, `translation_needs_gpu` (`{size}`), `setting_processor_check`, `processor_check_value` (`{secs}`, `{result}`), `processor_check_ok/_slow/_never/_run`, `translation_cpu_no_avx2/_few_processors/_little_ram/_low_free_ram`, `translation_unavailable` (`{reason}`), `translation_too_slow_reason`, `translation_calibration_slow` (`{secs}`, `{limit}`, `{size}`), `translation_delete_model`, `translation_keep_model`, `translation_confirm_delete_old` (`{size}`), `translation_component_model_light/_accurate`, `speech_accurate_needs_gpu`.

- [x] Hardware detection in `windows/src/speech/gpu.rs`, with tests for pure parts
  - Types (`Debug, Clone, PartialEq`): `GpuInfo { kind: Gpu, name: String, vram: u64, index: u32 }` (`index` = position in `vkEnumeratePhysicalDevices`), `CpuInfo { name: String, logical: u32, avx2: bool, ram_total: u64 }`, `Hardware { gpu: GpuInfo, cpu: CpuInfo }`. `Gpu` remains in `logic.rs`.
  - `pub fn hardware() -> &'static Hardware` (once per session, `OnceLock`, worker thread); `pub fn detect() -> Gpu` remains and returns `hardware().gpu.kind`; `pub fn available_ram() -> u64` (read again at each decision). CPU data is read separately: a missing `vulkan-1.dll` gives `GpuInfo` with `Gpu::None` but valid `CpuInfo`, so processor translation remains possible.
  - Aligned memory: Vulkan output buffers are `#[repr(C)]` structs (not `[u8; N]`, which does not guarantee 8-byte alignment of `size: u64`); size and offset assertions (520, 260, 264, 16 and 20) with `const _: () = assert!(…)`. Enumeration retries on `VK_INCOMPLETE` until complete, before publishing indices.
  - Pure parts: `struct DeviceInfo { kind: Gpu, name: String, vram: u64, index: u32 }`; `fn parse_heaps(&MemoryProperties) -> u64` (largest `DEVICE_LOCAL` heap; 0 if `memoryHeapCount` > 16); `fn parse_name(&[u8]) -> String`; `fn pick_device(&[DeviceInfo]) -> Option<&DeviceInfo>` (dedicated with most memory, lowest index on a tie; otherwise integrated with most memory; otherwise `None`). `GIB: u64 = 1 << 30`.
  - Tests: `heap_is_the_largest_device_local_one` (16 GiB host heap, 12 GiB `DEVICE_LOCAL` and 256 MiB BAR → 12 GiB), `heap_ignores_host_only_heaps`, `garbled_heap_count_gives_zero`, `device_name_stops_at_the_nul`, `pick_prefers_discrete_then_memory_then_lowest_index`, `integrated_is_picked_only_without_a_discrete_card`, `software_devices_are_never_picked`, `struct_layout_matches_the_vulkan_abi` (sizes, alignment, offsets), `missing_vulkan_still_gives_cpu_facts`, `detecting_never_panics_and_is_stable`.
  - Review 1: `hybrid_laptop_keeps_the_discrete_cards_own_index` (`[integrata(0), dedicata(1)]` → `index == 1`).
- [x] Hy-MT3 catalog entries, choice types and `choose` (`core/src/speech/catalog.rs`, new `windows/src/speech/models.rs` with `pub mod models;` in `speech/mod.rs`)
  - Catalog, complete entries (`zip: false`, `marker: None`, `subdir: "translation"`, `kind: ComponentKind::TranslationModel`): `HY_MT3_LIGHT` (`id: "hy-mt3-1.8b-q4_k_m"`, `file_name: "Hy-MT3-1.8B-Q4_K_M.gguf"`, `url: "https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/resolve/02969629feae5b30a9c084179517a5de188f8862/Hy-MT3-1.8B-Q4_K_M.gguf"`, `size: 1_348_432_160`, `sha256: "bae6e591103654ff43ef0de7d1492f6e6df1f955505f6bb2cc52e86fc399a942"`) and `HY_MT3_ACCURATE` (`id: "hy-mt3-7b-q4_k_m"`, `file_name: "Hy-MT3-7B-Q4_K_M.gguf"`, `url: "https://huggingface.co/tencent/Hy-MT3-7B-GGUF/resolve/4447cb3fa166b0a9b7219fe942a7fa979ac46423/Hy-MT3-7B-Q4_K_M.gguf"`, `size: 5_145_531_232`, `sha256: "e08a5098918c6615e1a84fbe714637237bfdc832e17761bdde4bb65878eb17c9"`). SHA-256 from `lfs.oid` in the `https://huggingface.co/api/models/tencent/Hy-MT3-{1.8B,7B}-GGUF/tree/main` API. `COMPONENTS: [Component; 7]`, the two entries at the end (indices 1 and 2 of `WhisperModel::component` do not change); Gemma remains until step 7 (the pinned revision test and count are updated there).
  - Types: `TranslationModel { Light, Accurate }` with `pub fn component(self) -> &'static Component` and `pub fn id(self) -> &'static str`; `TranslationChoice { Auto, Light, Accurate }` (`Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize`, `rename_all = "lowercase"`, default `Auto`).
  - `models.rs`: `Placement { Gpu, Cpu }`; `Plan { model, placement }`; `CpuReason { NoAvx2, FewProcessors, LittleRam, LowFreeRam }`; `CpuState { Unfit(CpuReason), Untested, Passed, TooSlow }` with `usable()` (`Untested` or `Passed`); `Capacity { gpu: Gpu, vram: u64, cpu: CpuState }`; `Why { NeedsGpu { gib_needed: f32 }, Cpu(CpuReason), TooSlow }` (the actual cause, not a generic "nessun posto"); `choose(choice: TranslationChoice, cap: &Capacity) -> Option<Plan>`; `availability(model: TranslationModel, cap: &Capacity) -> Result<Placement, Why>`; `effective_choice(saved, cap) -> TranslationChoice`; `speech_accurate_fits(gpu: Gpu, vram: u64) -> bool`; `effective_speech_choice(choice: ModelChoice, gpu: Gpu, vram: u64) -> ModelChoice`. Constants: `ACCURATE_MIN_VRAM = 7 * GIB + GIB / 2`, `LIGHT_MIN_VRAM = 2 * GIB`, `AUTO_ACCURATE_VRAM = 10 * GIB`, `SPEECH_ACCURATE_MIN_VRAM = 2 * GIB`. Integrated = no card for translation; for `speech_accurate_fits` heap ≥ 2 GiB is sufficient. `availability` for Light without a sufficient card returns the processor cause (`Cpu(reason)` or `TooSlow`), for Accurate `NeedsGpu { 7.5 }`.
  - Tests at every boundary: `accurate_needs_a_discrete_card_with_7_5_gib` (−1 byte no, exact yes, integrated 16 GiB no, never on CPU), `light_needs_2_gib_on_a_discrete_card` (−1 byte → CPU if `usable`, otherwise `None`; 2 GiB → GPU), `auto_takes_the_7b_only_from_10_gib` (10 GiB −1 → 1.8B; 10 → 7B; "8 GB" card at 7.9 GiB → 1.8B but manually selected Accurate available), `auto_falls_back_to_the_processor_then_to_nothing`, `unavailable_reasons_carry_the_real_cause` (AVX2, RAM, too slow, 7.5 GiB), `speech_accurate_is_blocked_without_a_card_or_under_2_gib`, `a_saved_choice_that_no_longer_fits_acts_as_auto`.
  - Review 3: `an_unavailable_saved_choice_is_not_overwritten` (`effective_choice` returns `Auto` for Accurate on 6 GiB and `Accurato` again on 12 GiB: pure function).
- [x] Processor check: requirements and calibration (pure parts in `models.rs`, result type in core)
  - Core (`catalog.rs`): `CpuCheck { cpu: String, model: String, secs: f64, limit: f64 }` (`Serialize, Deserialize, Clone, PartialEq, Debug`): the verdict is stored with the limit used, so a different limit does not reverse it when read.
  - `models.rs`: `CpuFacts { logical: u32, avx2: bool, ram_total: u64, ram_available: u64 }`; `cpu_requirements(&CpuFacts) -> Result<(), CpuReason>` (order: AVX2, logical ≥ 4, RAM ≥ 4 GiB, available ≥ 2 GiB; boundaries inclusive); `CpuReason::is_temporary()` (only `LowFreeRam`); `CALIBRATION_MAX_SECS = 20.0`; `CALIBRATION_LINES: [&str; 10]`; `calibration_passes(secs: f64, limit: f64) -> bool`; `cpu_state(req: Result<(), CpuReason>, saved: Option<&CpuCheck>, cpu: &str, model_id: &str) -> CpuState` (compares `secs` with the saved `limit`); `CalibrationOutcome { Passed(f64), TooSlow(f64), Aborted }`; `classify(elapsed: Duration, limit: f64) -> CalibrationOutcome` (pure: actual time is measured elsewhere and injected here); `pub fn to_save(o: CalibrationOutcome, cpu: &str, model: &str, limit: f64, overridden: bool) -> Option<CpuCheck>` (`None` for `Aborted` and when the limit or hardware are overridden in debug); `DebugOverrides { no_gpu, vram_gib, calibration_max_secs }` read from `LANTERNA_DEBUG_NO_GPU`, `LANTERNA_DEBUG_VRAM_GIB`, `LANTERNA_DEBUG_CALIBRATION_SECS` only with `cfg!(debug_assertions)`, with `parse(get)` for tests, `calibration_limit(&DebugOverrides) -> f64` and `apply(&DebugOverrides, &Hardware) -> Hardware`.
  - Tests: one test for each requirements boundary (3 logical processors, 4 GiB −1, 2 GiB −1, without AVX2), `the_first_missing_requirement_is_reported`, `calibration_passes_at_20_s_and_fails_above` (20.0 yes; 20.01, NaN, infinity no), `a_saved_result_counts_only_for_the_same_cpu_and_model`, `a_saved_verdict_is_read_with_its_own_limit`, `debug_overrides_never_persist`, `debug_overrides_are_ignored_in_release`, `the_calibration_batch_has_ten_lines`.
  - Review 2: `low_free_ram_is_temporary_and_never_saved`. Review 4: `an_interrupted_calibration_saves_nothing` (`Aborted` → `None`).
- [x] Server arguments and environment: `windows/src/speech/logic.rs`, `procs.rs`, `worker.rs`, `translate.rs`
  - `logic::llama_args(model: &Path, port: u16, placement: Placement, threads: u32) -> Vec<OsString>`: GPU as today (`-ngl 99 -c 4096 --no-webui`); CPU `-ngl 0 --device none -t <threads>`. `logic::thread_count(logical: usize)` remains (`usize` is passed). `llama-server.exe --help` confirms `-dev, --device <dev1,dev2,..>` ("none = don't offload") and `--list-devices`.
  - `logic::server_env(gpu: &GpuInfo, placement: Placement) -> Vec<(OsString, Option<OsString>)>`: GPU = `GGML_VK_VISIBLE_DEVICES=<index>`; CPU = the same variable with `None` (removed from the child's environment). `Server::start(exe, args, envs: &[(OsString, Option<OsString>)], log)` applies `env`/`env_remove`; update `worker.rs`, `translate.rs::start_llama` (temporarily GPU and previous model) and the two `procs.rs` tests.
  - `worker::start_server` selects `Placement::Cpu` if `gpu == Gpu::None`; the block on "Accurato" recognition is not enabled here (step 8).
  - Tests: `llama_args_for_the_gpu_keep_ngl_99`, `llama_args_for_the_processor_have_ngl_0_device_none_and_threads`, `server_env_pins_the_chosen_index`, `server_env_removes_the_variable_on_the_processor_path`, `a_started_server_sees_the_given_environment_and_not_the_parents` (in `procs.rs`, with the variable set in the parent), `whisper_args_are_unchanged_for_the_gpu`.
  - Review 1: `hybrid_laptop_pins_the_discrete_index_and_the_cpu_path_hides_every_gpu`.
- [x] Core settings and saved key cleanup (code only: startup is connected in step 6)
  - `Settings` and `for_language`: `translation_choice: TranslationChoice` (`#[serde(default)]`, new name: `translation_model` is not reused), `translation_cpu_check: Option<CpuCheck>` (`skip_serializing_if = "Option::is_none"`), `credentials_cleaned: bool` (default `false`). No migration.
  - `windows/src/credential.rs`: `delete_legacy_credentials(prefix: &str) -> Result<usize, u32>`: deletes the exact generic entry `<prefisso>` and, with `CredEnumerateW` filter `<prefisso>/*`, every generic entry under it; frees the enumeration buffer (`CredFree`); `ERROR_NOT_FOUND` means 0 entries; `Err` if a deletion fails. `pub fn legacy_prefix() -> String` returns `Lanterna/translation`, and only in debug builds `LANTERNA_DEBUG_CREDENTIAL_PREFIX` overrides it, so no test or real trial touches actual credentials. A `Lanterna/translation*` filter is not used (it would capture entries that are not ours).
  - Tests: `new_fields_default_and_round_trip`, `an_old_file_with_the_removed_fields_still_loads` (all online fields, `translate_auto`, `[window]` at the end: other values preserved), `credentials_cleanup_deletes_only_the_exact_target_and_children` (prefix `Lanterna/test-cleanup-<pid>`: exact entry and two children deleted, an entry `<prefisso>-other` and one under another prefix remain), `credentials_cleanup_reports_a_failed_deletion` (the function returns `Err`, so the caller does not set the flag), `the_real_prefix_is_used_in_release`.
- [x] Remove online services and connect cleanup (same behavior, engine always local)
  - Core: remove `core/src/speech/service.rs` and its `pub mod`; `TranslationEngine` and its `pub use` from `speech/mod.rs`; in `core/src/speech/translate.rs` remove `ChatClient.api_key`, `tuned`, `chat_body_with` (write the local `chat_body` body in full, with token limit and temperature 0.1) and the `/openai` branch of `chat_url`, with header and body tests; from `Settings` remove fields `translation_engine`, `translation_service`, `translation_address`, `translation_model`, `translation_notice` (old files ignore them).
  - `windows/src/speech/logic.rs`: `TranslateFail` loses `KeyRefused`, `Forbidden`, `NoModel`, `Limit`, `Address`; rewrite `translate_failure`, `describe_failure` and the log test (only 307, 400, 500, timeout; lines 422-429).
  - `windows/src/speech/mod.rs`: remove `TFail::Setup`, `TranslateEvent::NoticeAccepted` and `SetupDone`, `Form` from `Readiness`. `translate.rs`: remove `Backend::Online`, `Config.engine/online/ask_about`, the online branch of `run`; `Backend` = `port: Option<u16>`. `failure_text` moves from `translation_dialog.rs` to `app/translate_ui.rs`. `translate_ui.rs`/`auto_translate_ui.rs`: remove `online_form`, `translation_setup/save`, `setting_up`, `auto_setup_done`, `AutoUi.online`, `online` parameter of `translate_begin`; delete `translation_dialog.rs` and `credential.rs` (except step 5).
  - Interim result without a dedicated card (previously `EnableAction::Setup` to `Online`): `EnableAction { Wait, Unavailable, Start }`, `Unavailable` when hardware is known and the card is not dedicated; the handler in `auto_check` shows `translation_no_gpu` (rewritten without online service) and calls `auto_disable()`; `engine_ready(gpu, missing_local)` and their tests (`auto.rs` lines 273, 292, 508) are adapted. `TOutcome::Declined` remains for refusal.
  - `download.rs`: remove `WinHttpTransport::post_json`/`post_json_inner`, the `HttpTransport` branch for POST and tests through line 894; verified downloads (GET) and `LocalHttp` for loopback remain. The `translate.rs` tests (lines 527-787: full path, cache, cancellation, feeding generated subtitles) are not removed: they use the fake loopback server already present on the local path.
  - Connection: in `main.rs`, if `!credentials_cleaned`, a thread calls `delete_legacy_credentials(&legacy_prefix())`, logs the count with `log::info!` and sends `CoreEvent::CredentialsCleaned`; the handler sets the flag and saves only if everything succeeded (on error it retries at the next startup).
  - Text (ten languages together, including placeholders and `?`): remove `translation_notice_online`, `translation_error_setup`, `translation_continue` (with `Buttons::Continue` in `dialogs.rs` and `label_keys` in `confirm.rs`), `translation_dialog_title`, `translation_service_*`, `translation_address_label`, `translation_model_label`, `translation_key_label`, `translation_test*`, `translation_save`, `translation_reason_key/_forbidden/_model/_limit/_address`, `translation_engine_*`, `setting_translation_engine(_hint)`, `setting_translation_service`, `translation_key_elsewhere`, `translation_error_http_key` and those the compiler reports as unused; rewrite `translation_no_gpu` and `setting_translate_auto_hint` ("Tutto resta su questo PC"). `translation_confirm_download` and `{terms}` remain until step 7 (Gemma is still downloadable).
  - Settings: remove `RowId::TranslationEngine = 17` and `TranslationService = 18` (ids not reused), `TRANSLATION_ENGINES`, the `settings_outcome` branch; update the `rows_for` list and the test `i == row_index(TranslationService) + 1` (the `TranslateAuto` row now follows `SpeechModel`).
  - Tests: `cargo test --workspace` and `cargo clippy --all-targets`; search with no results for `openai`, `anthropic`, `api_key`, `translation_dialog`, `TranslationEngine` outside `docs/`; `an_old_file_with_the_removed_fields_still_loads` still green.
- [x] Flow: plan, hardware, cache before requirements, calibration, Gemma deletion (`windows/src/speech/{auto,translate,logic}.rs`, `app/{auto_translate_ui,translate_ui}.rs`, `confirm.rs`, `dialogs.rs`, `download`/`install`)
  - Hardware: `TranslateEvent::Gpu(Gpu)` → `TranslateEvent::Hardware(Arc<Hardware>)`; `App::hardware_probe()` starts a single background detection (with `models::apply(&DebugOverrides::from_env(), …)`), called by `auto_check`, `translate_launch` and (step 8) when settings open. A manual request arriving with unknown hardware is queued (`translate.pending`) and reevaluated when the result arrives; automatic offers wait. Never "ignoto = non disponibile".
  - Readiness: `Readiness { request: u64, model: TranslationModel, missing: bool }` (the check covers model and `llama-server`), tied to the generation and the plan's model; invalidated when the effective plan changes, on downloads and deletions; old results are ignored. `auto::engine_ready(plan: Option<Plan>, missing: bool, cpu: CpuState) -> bool`: true with a plan, installed model and, on CPU, `Passed`. `auto::enable_action(hardware_known: bool, plan: Option<Plan>) -> EnableAction`; `Unavailable` shows `translation_unavailable` with the actual cause and calls `auto_disable()`. `Inputs.unavailable: bool`: `decide` returns neither `Ask` nor `Start`.
  - Cache before requirements: `run` first resolves the source/target cache (`check_cache`); a complete result is served even with the model missing or an unsuitable PC (only new work requires a plan, model and calibration). When writing new lines `cache.set_info(Some(&cfg.target), model.id())`; the cache key does not contain the model. `Config`: `choice`, `hardware: Arc<Hardware>`, `cpu_check: Option<CpuCheck>`, `force_calibration: bool`; the client uses the model id instead of `"gemma"`.
  - Download: `missing_translation_components(root, model)` (model plus `llama-server`); `confirm_text` names the model and adds `translation_confirm_delete_old` only if Gemma exists; `translation_confirm_download` rewritten without Google or `{terms}`; `GEMMA_TRANSLATION`, `GEMMA_TERMS_URL` and the pinned revision test leave the catalog (`COMPONENTS` returns to 6; constant `LEGACY_TRANSLATION_FILES`).
  - Calibration: one `llama-server` on the processor (`start_llama` with `Placement::Cpu`), time the actual 10-line request with the actual prompt, `models::classify` decides; if it passes the same server serves translation. `Aborted` (cancellation, failed startup, invalid response) is not `TooSlow` and is not saved. `TOutcome::TooSlow`: asks with `Buttons::DeleteKeep` (`translation_delete_model` default, `translation_keep_model`); to delete, stop the server and wait for it to exit, then remove the file (not the engine). `TranslateEvent::Calibrated { session, check: Option<CpuCheck> }` applies only to the active session and saves with `to_save`; the exhaustive `Finished` `match` in `translate_ui.rs` covers `TooSlow`; `enable_result`: `TooSlow` → `Disable`.
  - Gemma: `logic::legacy_translation_files(root) -> Vec<PathBuf>` and `cleanup_legacy(root, verified: bool) -> u64`: delete only after successful SHA-256 verification of the new model (verified download result, or verification of the existing file on the worker), never with a size check alone; a locked file is not an error; update `speech_space()` after deletion.
  - Tests: `engine_ready_needs_plan_installed_model_and_passed_calibration`, `readiness_of_another_model_is_ignored`, `enable_action_waits_for_hardware_and_stops_when_nothing_fits`, `decide_never_asks_when_unavailable`, `a_pending_manual_request_is_reevaluated_when_the_hardware_arrives`, `a_complete_cache_hit_is_served_without_the_model` (model missing and PC unsuitable), `new_cues_record_the_model_id_in_the_sidecar`, `the_confirmation_names_the_old_model_only_when_it_exists`, `enable_result_turns_the_option_off_when_too_slow`, `calibrated_from_an_old_session_is_ignored`, `a_two_button_dialog_has_the_delete_button_as_default` (`confirm.rs` layout), `calibration_reuses_the_server_on_success`, `the_model_is_deleted_only_after_the_server_has_stopped`.
  - Review 5: `legacy_model_is_deleted_only_after_the_new_one_is_verified` (new model with the correct size but different SHA-256 → Gemma remains; canceled download → remains; successful verification → disappears and returns its size; locked file does not fail).
- [x] Settings rows, UIA, recognition restriction (`windows/src/ui/settings_panel.rs`, `windows/src/uia.rs`, `app/uia_bridge.rs`, `app/settings_ui.rs`, `app/speech_ui.rs`)
  - Segments: `Control::Segmented { options, selected, disabled: Vec<bool> }` with safe accessor `is_disabled(j)` (empty = none; never direct `disabled[j]`); a disabled segment does not change selection or focus or trigger an action (click, arrows, `Activate`, UIA), text dimmed, and is never `selected`.
  - Rows: `Row.detail: Option<String>` with `Row::hint_text() -> Option<&str>` (detail, otherwise `hint`) used for measurement, wrapped rendering (height no longer fixed at 18 px, including multiple reasons on the same row) and UIA help; `Control::Info { value: String }` without clickable parts and skipped by `stops()`. `RowId`: `TranslationModel = 21`, `GraphicsCard = 22`, `ProcessorCheck = 23` (17 and 18 not reused). Order: `SpeechModel`, `GraphicsCard`, `TranslationModel`, `ProcessorCheck` (if CPU eligibility allows it), `TranslateAuto`, `SpeechSpace`.
  - `rows_with(s, auto_update, speech_bytes, update_check, models: &ModelsView)` with `ModelsView { hardware: Option<Arc<Hardware>>, cpu: CpuState, cpu_secs: Option<f64>, cpu_eligible: bool }`; `rows_for` uses `ModelsView::unknown()` (no disabled segments, "Controllo del PC…" row); update every caller, including the four-argument test. `ProcessorCheck` depends on eligibility (requirements), not the executable plan: after `TooSlow` it remains visible with the result and "Ripeti", even without an open film and with automatic translation off. "Ripeti" starts `translate_begin` with `force_calibration` (does not go through `auto_start`, which requires `enabling`) and replaces the saved result only when measurement completes.
  - Actual reasons in disabled options ("richiede una scheda grafica con 7,5 GB", "il processore non ha AVX2", "troppo lento"); slowdown note for Accurate below 10 GiB. `apply_change` handles `TranslationModel` (ignores `GraphicsCard`/`ProcessorCheck`). `open_settings` starts `hardware_probe()`; `Hardware` and `Calibrated` events rebuild the open panel (`commit_settings(false)` alone is not enough) and focus is restored by `RowId` or to a valid stop. The `speech_accurate_fits` restriction is enabled here: `worker::run` calls `models::effective_speech_choice` before `pick_model`.
  - UIA: settings elements are identified by `RowId` and segment number (`ElemId::SettingRow(RowId)`, `ElemId::SettingSegment(RowId, u8)`, with runtime identifier derived from these), resolved to the current index at the time of use; an element from a removed row is unavailable, rather than referring to another row. `settings_info` marks disabled segments and `Info` rows as not focusable; `settings_click` does not report success for `Outcome::None`; enabled = `!is_disabled(j)`.
  - Tests: `a_disabled_segment_ignores_click_keys_and_activation`, `disabled_accessor_is_bounds_safe`, `focus_skips_the_info_row`, `rows_follow_the_hardware` (12/8/6 GiB, no card with CPU ok, unsuitable CPU), `processor_check_row_survives_a_failed_calibration_and_needs_no_film`, `row_order_in_the_subtitles_section`, `removed_row_ids_are_not_reused`, `long_localized_hints_wrap_and_show_every_reason` (de and ja with multiple reasons), `uia_providers_survive_a_row_rebuild` (inserting/removing `ProcessorCheck` does not shift identities), `a_disabled_segment_is_reported_not_enabled_nor_focusable`, `a_saved_choice_that_no_longer_fits_shows_auto`, `focus_is_restored_by_row_id_after_a_rebuild`.
- [x] Text in ten languages (it and en by hand, the other eight with Codex/Gemini, then `cargo build` which checks keys, placeholders and `?`)
  - `it.toml` reference: actual text for all new keys, `translation_confirm_download`, `translation_component_model_*`, `setting_speech_model_hint`; the eight languages start from temporary English, translated while preserving placeholders (`{name}`, `{size}`, `{secs}`, `{limit}`, `{result}`, `{reason}`) and without translating "Hy-MT3". Verification: no new key identical to English in the eight languages (except naturally identical text); capture settings in German and Japanese with long hints.
- [x] Documentation: `docs/windows-app-spec.md`, `docs/user-checks.md`, `installer/THIRD-PARTY-NOTICES.txt`
  - Spec: remove "Online translation uses service credit"; new "Translation models" section (hardware, Auto/Light/Accurate and thresholds, disabled options with reasons, processor check and 20 s calibration, cache before requirements, 127.0.0.1 addresses only). `docs/core-spec.md` does not describe translation: no change.
  - `user-checks.md`: remove the line "Se hai una chiave di un servizio online"; new section "Modelli di traduzione (3.V)" with tests only the user can perform (8 GB card, integrated or absent card on another PC, hybrid laptop with comparison between the selected card and the one reported by each server, missing requirement message).
  - `THIRD-PARTY-NOTICES.txt`: remove the "Gemma 3 4B" entry (lines 103-109); add "Hy-MT3 1.8B" and "Hy-MT3 7B" (Apache-2.0, "no additional restrictions", `Tencent-Hunyuan/Hy-MT3/LICENSE.txt`, `https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF` and `…-7B-GGUF`, downloaded to the user's PC, not redistributed). Past release notes are untouched.
- Real tests (step 11): on the user's PC (Ryzen 5 3600, 12 logical processors; RX 6700 XT with 12 GiB), outside the Claude container with a `--profile-dir` profile and automatic updates off (memories `msix-container-real-tests`, `test-profile-auto-update`); films in `target/real-tests/films` (21, 300, 1917); models from `C:\WebDev\lanterna-models\candidates` copied to the profile's `translation\` folder (or `--models-dir`). `LANTERNA_DEBUG_*` variables exist only in debug builds; test credentials use `LANTERNA_DEBUG_CREDENTIAL_PREFIX`, never the real ones.
- [x] Real test: GPU path with Light (1.8B selected manually). The log shows `GGML_VK_VISIBLE_DEVICES=0`, all layers on the GPU, the `llama-server` device name matching `GpuInfo.name`; first 30 minutes of 21 translated, about 1.75 s per 10 lines
- [x] Real test: GPU path with Accurate (7B). With Auto (12 GiB ≥ 10) it selects 7B; about 3.5 s per 10 lines; generated and then translated together without dropping below real-time recognition
- [x] Real test: forced processor path (`LANTERNA_DEBUG_NO_GPU=1`). The log shows `-ngl 0 --device none -t 6` and no device variable even with the variable set in the parent; requirements pass, calibration with 1.8B measures about 11 s and passes and is not repeated on reopening; "Ripeti" reruns it
- [x] Real test: failed calibration (`LANTERNA_DEBUG_CALIBRATION_SECS=5`). "Elimina il modello" / "Tieni" dialog with "Elimina" as default; result not saved (debug); processor check row remains visible with "Ripeti"; with "Elimina" the file disappears only after the server stops and the engine remains
- [x] Real test: simulated thresholds (`LANTERNA_DEBUG_VRAM_GIB=8`, `6`, `1`). With 8 Auto selects 1.8B and Accurate is selectable with the note; with 6 Accurate is disabled with the reason; with 1 Light moves to the processor; disabled options do not respond and are not focusable by UIA (capture and UIA client, without global input)
- [x] Real test: credential and Gemma cleanup. With a test `LANTERNA_DEBUG_CREDENTIAL_PREFIX`, entries created under the prefix (and one outside): at first startup only those are removed, the log gives the count, the flag is saved only after successful deletion; Gemma disappears only after the verified download of the new model and the confirmation said so
- [x] Real test: no text leaves the PC. Models already installed, source and target not cached; observe connections from both Lanterna and `llama-server` (`netstat` or Resource Monitor): only 127.0.0.1 during a new translation; with the external network disabled, new lines are still translated
- [x] Record actual times and test notes below, as in 3.U, and check off the items in `docs/user-checks.md` that the user performs

- Points to check in review (five failure modes not covered by the named tests in the steps, each with a test added to its owning step)
  - 1. Hybrid laptop: Vulkan index of the selected card and processor path that hides every GPU (including with an inherited variable). Tests: step 1 `hybrid_laptop_keeps_the_discrete_cards_own_index`, step 4 `hybrid_laptop_pins_the_discrete_index_and_the_cpu_path_hides_every_gpu`.
  - 2. Temporarily low free RAM: does not mark the PC as unsuitable forever and is not saved (free RAM is reread at every decision, an intentional deviation from the "una volta per sessione" design). Test: step 3 `low_free_ram_is_temporary_and_never_saved`.
  - 3. Saved choice that no longer fits: acts as Auto without rewriting the file; the row shows "Automatico". Tests: step 2 `an_unavailable_saved_choice_is_not_overwritten`, step 8 `a_saved_choice_that_no_longer_fits_shows_auto`.
  - 4. Calibration interrupted or failed for another reason: it is not `TooSlow`, is not saved and does not offer to delete the model. Test: step 3 `an_interrupted_calibration_saves_nothing`.
  - 5. Gemma deletion: only after SHA-256 verification of the new model, never based on size alone. Test: step 7 `legacy_model_is_deleted_only_after_the_new_one_is_verified`.

- Real test notes (2026-12-18, RX 6700 XT 12 GB, Ryzen 5 3600, films cut to 30 minutes, test profiles, models connected with hard links):
  - Light on the card: first Italian line 15.7 s after track selection (including model verification ~2.7 s and server startup 5.4 s); 1.6 s per 10 lines; 1.6 GB video memory.
  - Auto on 12 GB selects 7B: 3.8 s per 10 lines; 5.4 GB video memory. Generation and translation together: 6.5 GB total, both about 50% slower.
  - Forced processor: processor test 15.8-16.1 s (20 s limit; in the comparative test with an idle PC it was ~11 s), then 7-20 s per 10 lines. The result is saved and not repeated on reopening.
  - Failed test (limit forced to 5 s): dialog with "Elimina il modello" as default; with "Tieni" the model remains, the automatic option turns off and no result is saved, both when answering "Sì" and with the option already on.
  - Simulated 8 / 6 / 1 GB cards: grayed-out options with the correct reason, reported as disabled to UI Automation; with 8 GB Auto uses Light and Accurate remains selectable with the notice.
  - Key cleanup with the test prefix: only the exact entry and children deleted, sibling `Lanterna/test-3vX` remained; without a prefix the development build cleans nothing. Gemma deleted from the test folder, original intact.
  - Connections during a new translation: only 127.0.0.1.
  - Fixed after testing: with the option on and an untested processor, translation did not start; test overrides also prevented saving real measurements; the option remained on after a failed test with an override active.
  - Not verifiable here: the value of `GGML_VK_VISIBLE_DEVICES` in the server environment (not recorded in the log) and a laptop with two cards.
  - Outside this work: the "Spazio usato dai modelli vocali" row also counts translation models; on 1917 with audio changed to English the generated track remained "Italiano" until the spoken language was selected manually.
### Features from the second comparison with VLC and other players (3.V–3.Z)

- Request from 2026-12-18, following the updated comparison (`docs/vlc-comparison.md`): the remaining gaps compared with VLC that matter (subtitles from the internet, open an address, passthrough) and recommended ideas from other players (skip intro, next episode, episode recognition, sleep timer, two subtitles, statistics, remembered speed), plus three user choices: automatic subtitle synchronization and a sharper image, both preceded by a study, and phone remote control.
- The 3.O interface rules apply: no new buttons on the bar (except those that appear only when needed, such as "Salta intro"), no growth in the top-level menu, at most 8 items per submenu in addition to tracks, visible state that can be undone with one action, settings only for choices that apply to all files, usability test with screenshots at 1366×768 and 200% at the end of each section.
- Where the new items go:
  - Playback: Sleep timer ▸ and Phone remote control… (from 5 to 7 items).
  - Subtitles: already close to the limit. Size, Dark background and Keep style move into an Appearance ▸ submenu; this makes room for Search online…, Second subtitle ▸ and Sync with audio.
  - Video: Sharper image ▸ and Statistics.
  - Open: "Apri recenti ▸" becomes "Apri ▸" with Address… at the top followed by recent items; "Apri file…" stays at the top level.
  - Audio: nothing new in the menu; passthrough is in settings.
- Keys: Ctrl+L opens an address and Ctrl+V pastes an address into the window; Ctrl+I opens statistics. The key for "Salta intro" will be chosen from the available keys (C, E, T, U, V, X, Y) during the usability test. All keys go in the `input.rs` table, and therefore also in the F1 panel.
- Each section ends with text in the ten languages (Codex), an updated `docs/windows-app-spec.md`, tests requiring the user in `docs/user-checks.md`, the website and release notes.

### 3.V Series: episodes, skip intro, next episode, timer

- Episode recognition in the core: season and episode read from names (`S01E02`, `s1e2`, `1x02`, "Episodio 2", "Ep. 2", including with the series title in front), with tests using real names and ambiguous cases (years such as 1080 or 2024, resolutions, `x264`). Used for folder ordering when natural sorting gets it wrong, playlist panel labels ("S01E04 · titolo") and the next episode.
- Skip intro, recap and credits, first phase: from chapters. Titles recognized in multiple languages (intro, opening, OP, sigla, recap, previously, riassunto, "nelle puntate precedenti", credits, ending, ED, outro, titoli di coda); list in the core with tests. Within one of these chapters, a "Salta intro" / "Salta riassunto" / "Salta i titoli" button appears at the bottom right, above the bar, even when controls are hidden, for the full duration of the chapter. Setting "Salta intro e titoli": Ask (default, the button) · Automatic (skip after 3 s with a message and Undo) · Never.
- Second phase, for files without chapters: "Segna l'intro" (Playback menu or key) on an episode; Lanterna remembers the audio fingerprint of that segment and looks for it in the first few minutes of the other episodes in the folder, like Jellyfin's Intro Skipper. Implement only after a trial measuring reliability and time, with audio extracted from libmpv or the included `ffmpeg.exe` and without new heavy libraries.
- Next episode: at the start of the credits chapter, or in the last 15 s if there are no chapters, a card with a thumbnail, "Prossimo: S01E05" and a 10 s countdown, with Play now and Cancel; Cancel lets the file finish and then stops. Only if the next file in the playlist is a subsequent episode of the same series; for other files, the playlist continues as it does today. Setting "Prossimo episodio automatico" (on).
- Sleep timer (Playback ▸ Sleep timer ▸): Off · 15 · 30 · 60 · 90 min · At the end of this file · At the end of the playlist; then, a remembered choice: Pause · Close Lanterna · Suspend the PC · Shut down the PC. Volume fades over the last 10 s. For suspend or shutdown, a full-screen 30 s countdown with Cancel. The active timer is visible in the menu with the remaining minutes and in a message at each change; automatic next episode respects the timer.

- [x] Core: episode recognition with tests; use in folder ordering and playlist labels
- [x] Core: chapter titles to skip in multiple languages, with tests; "Salta intro e titoli" and "Prossimo episodio automatico" settings
- [x] Windows: "Salta …" button with three modes, key, accessibility
- [x] Windows: next episode card with countdown
- Skip and next-episode prompts as plain buttons, start on the left and end on the right, at the user's request. A playable next episode takes priority over credits and preview skips. Esc cancels the countdown and restores an eligible skip.
- [x] Windows: sleep timer with four actions, volume fade and cancellable countdown for suspend and shutdown
- Trial of 2026-12-20 (Severance S01, 9 episodes with cold opens of 2–5.8 min and an 80 s intro; The Punisher S01, 13 episodes, 70 s intro; NAS read only): own landmark (peak-pair) audio fingerprint, no Chromaprint code. All 20 present intros found, the Severance pilot (different intro) and cross-series negatives rejected (worst negative 17 votes, lowest positive 919); all-pairs reference test 0 misses, max start error 1.9 s; 1.5–2 s per 15 min in the Python prototype. Neither series has intro or credits chapter titles.
  - Decisions: 16 kHz mono from the bundled ffmpeg on a pipe, first 900 s of the playing track; Hann 1024, hop 512, bins 8–336, 4 peaks per frame at 12 dB over the frame median, pairs with the next 5 peaks 2–64 frames later; accept with votes ≥ max(60, 3% of the mark's hashes) and ≥ 8× the second bin; extent from matched hashes per second (≥ 20% of the median, gaps ≤ 4 s bridged), start −0.5 s; mark stored per series with track language and length, minimum 5 s. Same-source files only (tempo changes of 1% are weak, 4% PAL speed-up fails); recaps stay chapter-only.
- [x] Preliminary trial for "Segna l'intro": audio fingerprinting on a real season (intros in different positions, episodes with and without recaps); reliability and time measured. Decisions recorded here; if the result is not good, this part stops
- [x] Windows: "Segna l'intro" and search in the other episodes in the folder (only if the trial succeeds)
- [x] Text in the ten languages, documentation, user verification
  - Done on 2026-12-20 (Segna l'intro): Shift+X or Playback ▸ Series intro marks the start and the end; own landmark fingerprint in the core, shared ffmpeg PCM pipe with subtitle sync, results cached per file and mark, Forget clears mark and results. Live on the NAS: The Punisher marked on E01 (262.0–332.1 s), found in 12 of 12 other episodes in about 75 s; the pill appears after N/P, on a cold open and while the folder scan is still running; quick N then skip never seeks the wrong episode; quitting during a scan leaves no ffmpeg. Two code reviews applied. Usability test at 1366×768 and 200% and the startup measurement still to do with the verification step.
- [ ] Verification: tests and clippy; real-world test with one series with chapters and one without; timer with pause and close (suspend and shutdown only up to the countdown, then Cancel); 3.O usability test; startup unchanged
- [x] Website and release notes updated

### 3.W Subtitles: from the internet, two at once, automatic synchronization

- Subtitles from the internet with OpenSubtitles (opensubtitles.com REST API). Search by file fingerprint (`moviehash`) and by name, in preferred languages; results with a matching fingerprint go first because they are already in sync. Downloading requires a user account (free, with a daily limit): username and password go in Windows Credential Manager (`credential.rs`), never in the settings file. The app key must be requested from OpenSubtitles: check the terms for an open-source app, which cannot keep it secret.
- Usage: Subtitles ▸ Search online… opens a panel with language, results (name, language, in sync or not, downloads) and Download. The downloaded file goes next to the video if the folder is writable, otherwise in the Lanterna cache, and becomes the selected track. If nothing is found, the panel offers "Genera con l'IA" (3.R). Automatic search when a subtitle in the preferred language is missing: option off by default, because it sends the file fingerprint and name to OpenSubtitles.
- Two subtitles at once: Subtitles ▸ Second subtitle ▸ (None and the tracks, including generated and translated ones), using `secondary-sid`. The second is above the first, smaller, and follows its movement above the bar; it has its own delay and is remembered per file. With an active translation, a "Mostra anche l'originale" item sets the original as the second subtitle: useful for language learners.
- Automatic synchronization with audio, preceded by a study. It must correct a fixed delay, drift (subtitles for 25 fps on a 23.976 fps video) and cuts (versions with ads or different scenes). Approaches to compare:
  - alass as a Rust library (`alass-core`, GPL-3.0 like Lanterna), with the speech recognition it already uses;
  - alignment with speech segments that Lanterna can already find (whisper.cpp VAD) or with text recognized by whisper, without new dependencies;
  - ffsubsync ruled out from the start: it is Python.
- If the study goes well: Subtitles ▸ Sync with audio, with progress and Cancel; the original file is untouched, the synchronized version goes in the cache and is remembered per file; a message reports how much it was shifted, with "Annulla la sincronizzazione".

- [x] Reorganize the Subtitles submenu with Appearance ▸, with `menu::build` tests
- [ ] Core: OpenSubtitles client (search, login, download, limits and errors), file fingerprint, with tests using recorded responses
- [ ] Windows: Search online panel, account in settings with Credential Manager, optional automatic search, fallback to "Genera con l'IA"
- [x] Core and Windows: second subtitle with delay, position, per-file memory and "Mostra anche l'originale"
- Study of 2026-12-20 (first 30 min of 21 and 300, English audio; 7 damaged variants each: +2.5 s, −7 s, 25↔23.976 drift both ways, 30 s inserted, 30 s cut, drift −3 s): `alass-core` 2.0.0 with webrtc VAD on 16 kHz mono gives median error 0.01–0.1 s and p95 ≤ 0.1 s on shifts and drift, about 95% of lines within 0.5 s across cuts; subtitle-to-subtitle sync is exact; 2–3 s and about 150 MB per 30 min. Weak: a subtitle in another language than the audio with cuts, and subtitles covering only part of the film.
  - Decisions: `alass-core` as a Rust library in core (GPL-3.0-or-later compatible) with `webrtc-vad` (MIT); frame-rate guess over the standard ratios; split penalty 7; audio window limited to the subtitle span; implausible results refused with a message and the original kept; undo always available. Whisper anchors only as a possible later second opinion.
- [x] Automatic synchronization study: alass and speech alignment on samples with fixed delay, 25/23.976 drift and cuts, plus two real movies; accuracy, time, memory and size measured. Decisions recorded here; without a good result, synchronization stops here
- [x] Windows: Sync with audio, with cache, per-file memory and undo (only if the study succeeds)
- [ ] Text in the ten languages, documentation, user verification (OpenSubtitles login with the user's account)
- [ ] Verification: tests and clippy; real-world search and download test, two subtitles with a translated file, synchronization on the study samples; 3.O usability test
- [ ] Website and release notes updated (second subtitle and audio sync added to website and release-notes draft; OpenSubtitles still open)
  - Done on 2026-12-20 (submenu, second subtitle, sync): sync tested on real films from the NAS ("300" median error 0.12 s, "21" 0.008 s, for original, +4 s, −7 s and both PAL speed changes; also with Italian audio; about 30 s per film in the release build). Known limit: on a short clip with dense speech a random subtitle can still be accepted (the plausibility check needs enough contrast between speech and silence). OpenSubtitles waits for the user's API key and account.

### 3.X Addresses, passthrough, statistics and speed

- Open an address: Open ▸ Address… (Ctrl+L) with a text box; Ctrl+V in the window or on the empty screen immediately opens a copied address. Only `http` and `https` (including HLS and DASH); other schemes are rejected. YouTube and yt-dlp remain excluded. Addresses appear in recents and resume playback (key = address); no taskbar previews for live streams or streams without a duration. Network errors show a clear message, not an empty window.
- Passthrough: "Audio all'amplificatore (passthrough)" setting off by default, using `audio-spdif` for AC3, E-AC3, DTS, DTS-HD and TrueHD. It only makes sense with an HDMI or S/PDIF output to an amplifier: Lanterna's volume control has no effect in that case, and the menu says so. Testing requires the user's equipment.
- Technical statistics (Video ▸ Statistics, Ctrl+I): a glass-style app panel, not the mpv overlay (it does not depend on Lua or the mpv OSD), with file, container, video and audio codecs, resolution, frames per second, HDR and Dolby Vision, bitrate, hardware decoding in use, lost and dropped frames, audio-video sync, audio output. Updated once per second only while open; a button copies everything to the clipboard for bug reports.
- Remembered speed: first check what Lanterna currently does when changing files and reopening. Goal: within the same playlist, the next file keeps the speed; each file remembers its speed like delays; a new file opened from outside starts at 1×.

- Speed before this section: playlist steps, reopens and unrelated opens all inherited the session speed; a fresh launch started at 1×. Decision: playlist steps carry the current speed; a file reopened on its own restores its remembered speed; a new file from outside starts at 1×.
- Addresses and passthrough need a libmpv with FFmpeg network (SChannel TLS, libxml2 for DASH) and the S/PDIF muxer: the recipe is updated, but the released `libmpv-bin-1` has neither. A `libmpv-bin-2` service build (with matching sources) must be published and pinned in `ci.yml` and `release.yml` before the next release.
- [x] Verify current speed behavior; decision recorded here
- [x] Core: resume playback and recents with addresses; per-file speed; passthrough setting; with tests
- [x] Windows: Open ▸ Address…, Ctrl+L and Ctrl+V, network errors
- [x] Windows: passthrough in settings and volume warning
- [x] Windows: statistics panel with copy to clipboard
- [x] Windows: remembered speed according to the decision
- [x] Text in the ten languages, documentation
- [ ] User verification: passthrough with the user's amplifier
- [x] Publish `libmpv-bin-2` (network, S/PDIF) with its sources and pin it in CI and release (needs the user's OK)
- [x] Verification: tests and clippy; real-world test with an MP4 and an HLS playlist from an address, statistics on a 4K HDR file and a file with software decoding; 3.O usability test; startup unchanged
- [x] Website and release notes updated
  - Done on 2026-12-20: live check with a network-enabled dev libmpv: typed and pasted http/HLS addresses play, `file:`/`ftp:` rejected, refused port gives the message at once; statistics on the 4K HDR sample; copied report without credentials or query; speed rules as decided; startup median about 200 ms (machine busy).

### 3.Y Phone remote control

- Usage: Playback ▸ Phone remote control… opens a panel with a QR code and address; the phone opens it in a browser, with no app. Off until the user opens it; it turns off when Lanterna closes or from the panel, which shows connected phones.
- Reuses the cast HTTP server and firewall rule (3.L), with the same prompt before opening the port and warning about public networks. Local network only; each session has a random code in the address (in the QR code), without which the server does not respond; a new code is generated each time it opens.
- Small page embedded in the executable (HTML, CSS and JavaScript, no external libraries), with the app's visual style and languages: title and thumbnail, play/pause, −10/+10 s, progress bar, volume, previous and next file, audio and subtitle tracks, speed, full screen, "Salta intro" when it appears. State updated from the PC in real time (server events), commands responding in under 200 ms on the local network.
- QR code generated in Rust with a small crate and a compatible license; size measured.

- [x] Core: remote control commands and state on top of the existing HTTP server, session code, with tests
- [ ] Embedded remote control page, with the app's languages; test on an Android phone and an iPhone (user verification)
- [x] Windows: panel with QR code, connected phones, firewall and shutdown
- [x] Text in the ten languages, documentation
  - Done on 2026-12-21: routes on the cast server under `/r/<code>/` with their own connection budget (6), LAN and Host checks, constant-time code check, per-peer wrong-code limit; SSE state, POST commands; own QR encoder with mask selection (+5 KB, decoded with OpenCV). Live from this PC (loopback and Chrome): no port before opening or after turning off, QR equals the link, wrong/missing code 404 then 429, GET on a command 405, foreign Origin/Host 403, every command 14–159 ms, page in Italian follows the PC live, new code after turning on again. The consent dialog leads to the cast firewall rule (UAC). Still open: the page on a real Android phone and iPhone, subtitle switching on a file with subtitles, 3.O usability test.
- [ ] Verification: tests and clippy; real-world test from the user's phone; incorrect code rejected; no port open while the remote control is off; 3.O usability test
- [x] Website and release notes updated

### 3.Z Sharper image

- Goal: sharper low-resolution video (480p, 720p, 1080p) on large or 4K screens, without artifacts or stuttering. Everything will be decided through a study first.
- Approaches to compare:
  - high-quality scalers already in libplacebo (`ewa_lanczossharp`, `high-quality` profile of `gpu-next`): no added size;
  - upscaling shaders loaded with `glsl-shaders`: FSRCNNX, RAVU, Anime4K (animation), AMD FSR 1 and NVIDIA NIS in shader form; licenses to be checked individually.
- Excluded on 2026-12-18: RTX Video Super Resolution (and the Intel equivalent), because the user does not have an NVIDIA GPU to test it.
- Measurements: quality compared using matching screenshots, GPU load, power consumption, dropped frames on the RX 6700 XT and on an integrated GPU; shader compilation time on first opening and with the cache.
- Test PCs: the user's Windows PC (RX 6700 XT) and MacBook Pro. On the Mac, test the same scalers and shaders with mpv for macOS and the same libplacebo options until the macOS app (Phase 4) is ready; it also serves as the battery-powered laptop case (power consumption and automatic disabling). Mac measurements do not replace those from an integrated GPU on Windows.
- If the study goes well: Video ▸ Sharper image ▸ with a few profiles (Off · Natural · Sharp · Animation) and the default in settings; it disables itself on laptop battery power and on GPUs that are too weak, with a message.

- Study of 2026-12-20 (ffmpeg libplacebo with the same `.hook` shaders as gpu-next, PSNR/SSIM against the original; GPU cost from libmpv `vo-passes` on the RX 6700 XT): on real film (John Wick 3836×1600, The Animatrix 1920×802) spline36 and ewa_lanczossharp are within ±0.1 dB of mpv's default lanczos; FSRCNNX x2_16 gains only on ~480p sources (+0.16 dB live action, +0.29 dB animation, best scene +0.58 dB) and is neutral to −0.2 dB at 720p/1080p for 8–14 ms of GPU; Anime4K loses 3–5 dB on every real scene. Licences would allow bundling (MIT, LGPL as separate files).
- Decision: the gain does not justify the feature, so the section stops after the study (as planned for a weak result); mpv's default scaling stays. A possible later opt-in FSRCNNX profile only for very low-resolution sources, after a test on clean modern anime and an integrated GPU.
- [x] Study: compare approaches on 480p, 720p and 1080p video on a 4K screen (movies and animation), with screenshots and measurements; shader licenses verified. Decisions recorded here; without a good result, the section stops here
- Not done (section stopped after the study): Windows: profiles in the Video menu and settings, automatic disabling on battery or a weak GPU (only if the study succeeds)
- Not done (section stopped after the study): Text in the ten languages, documentation, included shader licenses in third-party notices
- Not done (section stopped after the study): Verification: tests and clippy; real-world test of profiles with screenshots; load measured; startup unchanged; 3.O usability test
- Not done (section stopped after the study): Website and release notes updated

### 3.AA Control bar laid out like YouTube's

- Skip and next-episode prompts as plain buttons, start on the left and end on the right, at the user's request. Windows video and audio volume sliders use a separate amber boost segment up to 130 %, with a gap and drag snap at 100 %.

- Request from 2026-12-19: the control bar keeps Lanterna's look (glass, amber accent, shapes) but takes the structure of YouTube's desktop player: same groups, same order, buttons in the same place and icons with similar shapes. An average user then finds everything where they expect it, without learning a new layout.
- Comes before phase 7 (image viewer): the image mode bar is built on this layout.
- This is the one planned exception to the 3.O rule "the control bar does not change". Afterwards the rule applies again to the new layout: new features go in menus; on the bar only the buttons below, plus those that appear only when needed (such as "Salta intro", 3.V).
- Today (single row, same order on Windows, macOS and Linux): Previous · Play/pause · Next · elapsed time · seek bar · total time · Mute · volume slider · Subtitles · Cast (only with a known TV) · Fullscreen. Icons differ by system: Segoe Fluent Icons on Windows, SF Symbols on the Mac, hand-drawn vectors in Segoe style on Linux. Layout code: `windows/src/controls/bottom_bar.rs`, `macos/Sources/Lanterna/controls/BarLayout.swift`, `linux/src/controls/layout.rs`.
- Target layout, single-row bar:
  - Layout changed to one row at the user's request after seeing the two-row bar.
  - One glass pill (`60` DIP high, `12` DIP padding, `960` DIP max width): transport cluster on the left (`Previous · Play/Pause · Next`, always shown, `Previous`/`Next` disabled and dimmed when unavailable, Play `40` with `24` icon vs `36` with `20` icon and `2` DIP gaps), `Mute` (`36`) + collapsible `Volume` slider (`64` DIP, opens on hover/focus), `Elapsed` time (`0:07`), flexible `Seek` bar in the centre (`96` DIP minimum, chapters as segments, hover thickening `4 → 6` DIP, amber knob `6 → 8` DIP, A-B segment, YouTube-style hover preview with thumbnail, chapter name underneath, and hovered time below it), `Total` time (`0:50`, clicking either time switches total ↔ remaining `−1:23`), and right group (`Subtitles` CC underlined in amber when active and disabled without tracks · `Settings` gear opening the glass panel with Speed, Subtitles, Audio when >1 track, Chapters when the file has chapters, and Sleep timer · `Picture-in-Picture` · `Cast` only with a known TV · `Fullscreen`).
  - The right-click menu stays as reorganized in 3.O (with Playback ▸ Chapters); the gear is a quick way to the most used entries, not a replacement.
  - YouTube's theater mode has no equivalent in a desktop player: not added. In 360° videos the orientation sphere stays on the video, outside the bar.
- Narrow window: buttons disappear in a fixed order (`Pip`, `Cast`, `Total`, `Previous`/`Next` together, `Elapsed`), never `Play`, `Mute`, `Seek` (min `96` DIP), `Subtitles`, `Settings` or `Fullscreen`. The Windows compact audio window (3.E) defaults to a 660 DIP client width and keeps at least 432 DIP for the cover and a usable bar. It uses the single-row layout (`Previous · Play · Next · Mute/Volume · Elapsed · Seek · Total` and optional `Cast`, no video-only buttons). Image mode (3.AB) builds on this layout.
- Icons: shapes close to YouTube's (Material style): play triangle, next with a bar, speaker with waves, "CC" box, gear, miniplayer, cast screen, fullscreen corners. YouTube's own artwork is not copied: use an open icon set in the same style, for example Material Symbols (Apache 2.0), bundled and drawn the same on Windows, macOS and Linux. Before choosing: license, added size, drawing cost, sharpness at every DPI. The choice is recorded here.
- Tooltips as on YouTube: name and key ("Schermo intero (f)").
- Keys: Lanterna already has YouTube's K, J, L, M, F, I and arrows. Add YouTube's where the key is free, keeping the current ones: C subtitles on/off (C is among the candidates for "Salta intro" in 3.V: pick another one there), Shift+, and Shift+. for speed (besides [ and ]), 0–9 to jump to 0–90%, , and . frame by frame when paused (besides Shift+arrows). All in the key table, so also in the F1 panel.

- [x] Study: screenshots of YouTube's bar (normal, narrow window, fullscreen) and of today's bar on the three systems; layout specification with DIP sizes, order, hiding order, states; icon set chosen with license and size. Recorded here and in `docs/windows-app-spec.md`
  - **Study choices**: **Material Symbols Rounded** (Apache-2.0, weight 400, grade 0, optical size 24, filled variants for solid glyphs + outlined for stroked shapes) converted at build time (`shared/build/icons.rs`, pure Rust included by `windows/kit/build.rs` with no Python dependency on Windows) from unmodified SVGs in `shared/icons/material/`, drawn with cached Direct2D `ID2D1PathGeometry` (sharp at all DPIs, minimal fill cost). Single-row pill (changed from the two-row draft at the user's request): height `60` DIP, max width `960`, side padding `12`, transport cluster (`Previous` `36`/icon `20` · `PlayPause` `40`/icon `24` · `Next` `36`/icon `20`, `2` DIP gaps, `Previous`/`Next` disabled/dimmed when unavailable), `Mute` (`36`/icon `20`) + collapsible `Volume` (`64` wide, `150` ms hover/focus open, `400` ms collapse delay, reserved before fitting optional controls), clickable `Elapsed` (`0:07`) · flexible `Seek` in the centre (min `96` DIP, `4 → 6` DIP hover track, `6 → 8` DIP amber knob, chapter segments, YouTube-style hover preview with thumbnail, chapter title underneath, and hovered time below it) · clickable `Total` (`0:50` / `−1:23`, clicking either time toggles total ↔ remaining), right group (`Subtitles` normal colour when off, `2 × 16` amber underline when active, `40%` disabled when no tracks · `Settings` gear panel with `Speed`, `Subtitles`, `Audio` when >1 track, `Chapters` when chaptered, `Sleep timer` · `Pip` · optional `Cast` · `Fullscreen`). Greedy hiding order: `Pip` → `Cast` → `Total` → `Previous`/`Next` (together) → `Elapsed`. Keys `,`/`.` (paused frame step) and `<`/`>` (speed step alongside `[`/`]` and `Shift+arrows`) bound by character (`map_char`) so they work across keyboard layouts (US `Shift+,`/`.` and Italian `<`/`Shift+<`), with `<` and `>` shown in F1. Full DIP table and states recorded in `docs/windows-app-spec.md`.
- [x] Windows: single-row bar layout (transport cluster, collapsible volume, elapsed · seek · total, CC, gear and Picture-in-Picture buttons), narrow window, audio window
- [x] Windows: settings gear panel (Speed, Subtitles, Audio, Chapters, and the 3.V and 3.Z rows when they exist), keyboard and accessibility (UI Automation)
- [x] Windows: new icon set on the bar and wherever the same icons appear, tooltips with the key
- [x] Windows: YouTube keys listed above, F1 panel updated
- [x] Text in the ten languages (Codex), `docs/windows-app-spec.md`, `docs/user-checks.md`
  - Done on 2026-12-21 (Windows parts A–C): single-row `60` DIP bar (after the user reviewed the two-row layout), Material Symbols Rounded paths generated in Rust at build time, transport cluster (`Previous` · `PlayPause` · `Next`), collapsible volume, clickable `Elapsed`/`Total` ("0:07" / "0:50" / "−0:43"), centered flexible `Seek` (min `96` DIP) with YouTube-style preview (thumbnail, chapter name underneath, hovered time below it), `CC` toggling both subtitle channels, `320` DIP glass gear panel with Speed, Subtitles, Audio, Chapters (load-guarded seek) and Sleep timer, `PiP` button, and keys by character. The thumbnail toolbar under the taskbar preview does not show on this PC with this build nor with the previous one: a separate, older issue to look into (the new taskbar icons are therefore not seen yet).
- [ ] Verification: tests and clippy; startup unchanged; screenshots before and after, next to YouTube, at 1920×1080, 1366×768 and 200%, narrow window, fullscreen, audio window; 3.O usability test plus: from a playing video, find subtitles, speed, volume, Picture-in-Picture and fullscreen at the first try, where they are on YouTube
- [x] macOS: same layout and icons (Mac-native frame and menus, same values inside the window, as in 4.D)
- [x] Linux: same layout and icons
- [ ] Website (screenshots, demo window) and release notes (demo window, site copy and release-notes draft updated; screenshots and tour video still to be retaken)

### 3.AC AI subtitles saved next to the video

- Generated subtitles (speech to text) and AI translations, once complete, are also written next to the video so Jellyfin, other players and other computers find them; partial ones stay only in Lanterna's cache. Chapters are not touched (they come from the file).
- Name as Jellyfin expects, `<video name>.<language>.srt` (for example `Film.it.srt`); an existing file is never overwritten (a fallback name is used). A folder that cannot be written (read-only share, offline NAS) keeps only the cache copy, without an error dialog.
- Setting "Save generated subtitles next to the video", on by default, on the three apps.

- [x] Core: write a complete generated or translated subtitle next to the video (naming, no overwrite, atomic write, unwritable folder), no duplicate track when the sidecar is also loaded
- [x] Setting in the three apps, text in the ten languages
- [x] Verification: tests; live on Windows with a local folder and a read-only folder
  - Done on 2026-12-21 with generated subtitles: file written only when complete, no duplicate track, existing file untouched, unwritable folder without a dialog, setting off. A translated subtitle was not tried live (it is in `docs/user-checks.md`). No check with Jellyfin: not needed (user, 2026-12-22).

## Phase 4 — macOS interface (`macos/`)

- Requires a Mac to build and test.
- Developed in parallel on a dedicated branch, starting from `initial-development`; Windows work continues on its own branch. The `core/` is shared: core changes made on one branch must be brought to the other.
- Before starting: macOS setup in the README (Rust, ffmpeg, `brew install mpv`, `bash tools/make-samples.sh`, `cargo test -p lanterna-core`).
- Prerequisite from phase 2: UniFFI bindings for Swift. Implemented in 4.A inside `macos/ffi/`, a separate crate that wraps the core without modifying it.
- Specification in [docs/macos-app-spec.md](../macos-app-spec.md). Same layout and features as Windows. Mac window frame and system integration (traffic lights, menu bar, native full screen); inside the window, the same visual design as Windows (colors, shapes, dimensions, animations, amber lantern), so the app is recognizable on both systems (chosen on 2026-12-16).
- Branch `macos-development`; each step has its own `macos-development-stepN-…` branch and a PR to `macos-development`. Updates from `initial-development` are incorporated with a merge (never rebase).
- Mac environment verified on 2026-12-16: macOS 27.2 on Apple Silicon, Xcode with Swift 6.4, Rust 1.100 (Homebrew rustup, `/opt/homebrew/opt/rustup/bin` in PATH), Homebrew mpv 0.42 with `macvk`. The core passes all tests on the Mac (29 unit + 20 integration).
- All Mac code lives in `macos/`: no changes to `core/`, the root `Cargo.toml` or the root `Cargo.lock`, unless necessary (to be noted in the PR).

### 4.0 Video prototype and decision

- [x] Prototype in `prototypes/macos-video/` (Swift + AppKit, libmpv called directly): video with `wid` + `gpu-next` + `macvk` and, for comparison, the OpenGL rendering API in a `CAOpenGLLayer`
- [x] Measure window visible, file loaded and first frame (H.264 1080p and HEVC 4K HDR, first run and median of 7 with a warm cache)
- [x] Verify a blurred bar (`NSVisualEffectView`) over the video, resizing and native full screen
- [x] Verify HDR output on the Mac screen
- [x] Choose the approach and record the decision here with the numbers

- Measurements (2026-12-16, ms from process start, `tools/measure.sh`; first run with an empty cache, then median of 7 with a warm cache; alternating modes). Windows reference (app): first frame with warm cache 226 ms (1080p) and 290 ms (4K HDR).

| Mode | File | Run | Window | File loaded | First frame |
|---|---|---|---|---|---|
| `wid` | H.264 1080p | first | 155 | 182 | 373 |
| `wid` | H.264 1080p | median | 157 | 180 | 349 |
| `render` | H.264 1080p | first | 149 | 193 | 354 |
| `render` | H.264 1080p | median | 144 | 175 | 338 |
| `wid` | HEVC 10 bit HDR 4K | first | 152 | 174 | 409 |
| `wid` | HEVC 10 bit HDR 4K | median | 142 | 163 | 282 |
| `render` | HEVC 10 bit HDR 4K | first | 142 | 172 | 280 |
| `render` | HEVC 10 bit HDR 4K | median | 134 | 163 | 275 |

- Mac with Apple Silicon, macOS 27.2, Homebrew mpv 0.42. The shader cache has little impact: the first run is only slightly slower (on Windows it cost +200 ms). With `ao=null`, the 1080p first frame in `render` drops from ~350 to ~300 ms: opening CoreAudio costs ~50 ms.
- First frame: in `wid` it is the first `PLAYBACK_RESTART` after `FILE_LOADED` (as on Windows); in `render` it is the first `mpv_render_context_render` call that drew a new frame, after `glFlush`.
- **`wid` does not embed the video**: mpv 0.42 on macOS ignores the `wid` option (with both `macvk` and `cocoa`) and opens its own window "<file> - mpv" (960x540); no subview or sublayer appears in our view. The `wid` times are therefore for a separate window, and the "barra sfocata sopra il video" criterion cannot be verified: our window remains black below the bar.
- `render` (OpenGL in `CAOpenGLLayer`): the `NSVisualEffectView` bar (`.hudWindow`, `.withinWindow`) actually blurs the video underneath; real-time resizing (120 steps in 2 s) and native full screen (entering and exiting) without black frames, stretching or crashes. Warnings: deprecated OpenGL APIs (build warnings) and an mpv `INVALID_FRAMEBUFFER_OPERATION` error when creating the first texture, with no visible effect.
- Input: `hitTest` at the center of the window returns the root view and on the bar returns the button; with events injected into `NSWindow.sendEvent`, clicks and keys reach the root view and the window, never mpv (the first click on an inactive window may be absorbed). Real clicks with CGEvent were not tested: Accessibility permission is missing.
- HDR: screen with `maximumPotentialExtendedDynamicRangeColorComponentValue` = 16 (`maximumExtendedDynamicRangeColorComponentValue` = 1.2 at rest). In `wid` the 4K sample is PQ/BT.2020 and with `target-colorspace-hint=yes` mpv outputs PQ/BT.2020 (EDR) in its window; without it, tone mapping to SDR (gamma 2.2/BT.709). EDR activation was not visually verified. In `render` (8-bit OpenGL) output is SDR only with tone mapping.
- Truncated file (`truncated.mp4`): no crash, `END_FILE` event with error -17 (unrecognized format) in both modes.
- Prototype recommendation: rendering API, for the reasons above.
- **Decision (2026-12-16): OpenGL rendering API in a `CAOpenGLLayer`** (the same approach as IINA). In the mpv source (`mpv-player/mpv`), `wid` is handled only on X11, Windows and Android: on macOS there is no other way to put the video inside our window.
- Timing: the prototype links libmpv at launch, so the system loads libmpv and all its libraries before `main`; this is why the window appears at ~140 ms (Windows ~50 ms). In the app, libmpv loads in parallel after the window starts: the 4.A goal remains a first frame in the same range as Windows, to be measured there, also trying to open audio without blocking the first frame.
- HDR: not with 8-bit OpenGL; in 4.B test a `CAOpenGLLayer` with 16-bit floating-point pixels and EDR content (`wantsExtendedDynamicRangeContent`), as IINA does.
- Consequence: a core change is needed (mpv rendering context), the first step of 4.A, in a separate PR to be brought to the Windows branch too.

### 4.A App foundation

- [x] Core: mpv OpenGL rendering context (`mpv_render_context`) in `core/src/mpv.rs` and `Player` "render" mode (`vo=libmpv`), platform-independent and covered by tests; separate PR, to be merged into `initial-development` too
- [x] `macos/ffi` crate (`lanterna-ffi`) with UniFFI bindings for the core, Rust tests and Swift code generation
- [x] Swift package and `macos/build.sh` that produces `Lanterna.app`; a Swift test opens a sample through the bridge
- [x] Fast startup: libmpv loaded in parallel, black window without flashes, `--measure`; times in the same range as Windows
- Times measured in step 4.A (release, median of 7 with a warm cache; window / file loaded / first frame): H.264 1080p 177 / 182 / 360 ms, HEVC 4K HDR 172 / 177 / 291 ms (Windows: first frame 226 / 290 ms). To be reduced in the fast startup step: time between file loaded and first frame (~170 ms with H.264).
- Fast startup (phase 4 step 5, release, median of 7 with a warm cache; window / file loaded / first frame): H.264 1080p 180 / 185 / 360 -> 149 / 115 / 220 ms, HEVC 4K HDR 177 / 181 / 294 -> 138 / 115 / 216 ms (Windows: first frame 226 / 290 ms). First run after rebuilding (cold cache): 1080p 325 / 263 / 433, 4K 113 / 82 / 282. No core changes.
- Where the milliseconds went (before): `main` at ~12 ms; `NSApplication.shared` ~65-90 ms (with libmpv loading in parallel, the dyld loader lock slows it by ~15-25 ms); from there to the window ~55 ms (AppKit startup, menu, window); player creation ~10 ms but on the main thread; then from file loaded to first frame ~170 ms: VideoToolbox startup (~45 ms to open the session and ~50 ms for the first decoded frame), CoreAudio opening (~50 ms, serially after video, blocking) and mpv's first draw (~40 ms for shaders and textures, cannot be brought forward: an empty draw immediately after linking does not reduce it).
- What each change saved: player, renderer connection and file opening on a background thread from the first line of `main` (`Startup`), in parallel with AppKit: ~-65 ms on the first frame; window created before `app.run()` instead of in `applicationDidFinishLaunching`: window -25/-30 ms; early opening of a CoreAudio HAL unit on a thread (`Prewarm`): ~-45 ms; VideoToolbox H.264 and HEVC hardware session created and discarded on a thread: ~-25 ms (1080p) and ~-5 ms (4K, after the first). `GLVideoLayer` is now created when the player is ready (`VideoView.show`), the OpenGL context lives in `GLRenderer`.
- Tried and discarded (no measurable gain, ±10 ms noise): `hwdec=videotoolbox` or `videotoolbox-copy` instead of `auto-safe`, `cache=no`, `vd-lavc-threads`, `initial-audio-sync=no`, `audio-buffer`, `audio-wait-open`, `video-sync`. `hwdec=no` saves ~35 ms on 1080p but would cost much more on 4K HEVC. `ao=null` saves ~50 ms but removes audio: changing the `ao` alternative at runtime (works in mpv 0.42) would require a core change, unnecessary after CoreAudio prewarming.
- Remaining: the window at ~150 ms (Windows ~50): the floor is `NSApplication.shared` (~65 ms alone, ~90 with libmpv in parallel); delaying the player thread would bring it to ~120 ms but cost ~60 ms on the first frame. "Finestra" is measured when `makeKeyAndOrderFront` returns, before the run loop starts.
- Notes for the following steps: the core flips the image only with `fbo == 0`, while the `CAOpenGLLayer` framebuffer is not 0: `VideoView` places `GLVideoLayer` as a sublayer with a scale transform (1, -1). `render_frame` returns `false` without a new frame, so a redraw from resizing while paused does not redraw: the layer retains the last image (the core needs a way to force a redraw, e.g. a parameter). `swift test` requires `macos/ffi/generate-swift.sh --debug` (debug library). The package uses Swift 5 language mode and `unsafeFlags` to link the static library.
- [x] Main window: transparent title bar with traffic lights, video aspect ratio, initial size, native full screen
- [x] `Theme.swift` aligned with `windows/src/theme.rs` and controls with the Windows visual design: bottom bar, title at the top next to the traffic lights, OSD, central play/pause symbol, automatic show and hide
- [x] App icon: the Windows design (amber lantern) redrawn at 1024 px for `Lanterna.icns`
- [x] Progress bar with chapters, time tooltip and preview thumbnail
- [x] Windows "glass" appearance on the bar, messages, central symbol and title
- [x] 360° video: compass, drag to look around, zoom and "Video a 360°" menu as on Windows
- [x] Keyboard shortcuts, scroll wheel and trackpad gestures (horizontal scroll to seek, pinch for full screen)
- [x] Empty screen with the lantern drawn as on Windows, open file (⌘O), drag and drop, opening from Finder and with `open -a`
- [x] Basic menu bar with shortcuts
- [x] Move the window by dragging the video; remembered dimensions and volume
- [ ] Verification with real input, screenshots and startup measurements

- Swift bindings (4.A): UniFFI `=0.33.0`, mirror types with `From` in both directions (not `uniffi::remote`), `LanternaError` error. `macos/ffi/generate-swift.sh [--debug]` writes to `macos/Generated/` (`lanterna_ffi.swift`, `lanterna_ffiFFI.h`, `module.modulemap`); bindgen runs with `--no-format` because `swift-format` hangs on the generated file. `liblanterna_ffi.a` is linked with `-framework CoreFoundation -framework Security -framework SystemConfiguration`; `tools/swift-smoke.sh` is the working example (1080p sample duration read from Swift). `RenderHost` and the `fbo` of `render_frame` must be called on the GL context thread; in AppKit apps the `fbo` of the `CAOpenGLLayer` must be read from the bound framebuffer (it is not 0).
- Mac controls (4.A, step 7): `Controls/` has the bar, top bar, OSD, central symbol and `ControlsController`, which connects `PlayerController` to the views and decides when to show them (`AutoHide.decide`, single-shot timer). The progress bar already has tracks, chapters, enlargement on hover, click and drag (keyframe, exact on release, position held for 1200 ms). For tooltips and thumbnails: `SliderView.onHover` gives the fraction under the pointer (nil on exit), `BottomBarView.seek` is the view, `Theme.tooltip*` and `thumbDebounce` already exist. The `PlayerController.run`/`runKeyed` command executes commands on a queue, never on main.
- For shortcuts: `ControlsController.handle(_:)` already receives keys (only Space for now) and calls `activity()`; the settings panel must set `AutoHide.Situation.settingsOpen` (currently always false). The OSD is used with `ControlsController.osd(_:hold:)`.
- Accepted difference: the OSD sits as on Windows (panel 56 at 24 from the edge, 40-wide pill in the center, therefore 32 from the edge) and not at 24 as the specification says; the title is vertically centered on the traffic lights instead of at y 18.

### 4.B macOS integrations and menus

- [x] Complete menus and context menu (tracks, subtitles, speed, aspect ratio, always on top), recent files
- [x] Now Playing and media keys
- [x] Picture-in-Picture (research first: native PiP requires `AVSampleBufferDisplayLayer`; alternative is a small always-on-top window)
- [x] Settings panel as on Windows (⌘,), with changes applied immediately
- [x] Accessibility: VoiceOver labels and accessible progress bar
- [x] Dock menu
- [x] HDR with the rendering API: 16-bit floating-point `CAOpenGLLayer` with EDR
- HDR (step 19): HDR video (PQ or HLG) on an EDR screen -> 16-bit floating-point layer, Display P3 PQ color space, mpv with `target-trc=pq`, `target-prim=display-p3`, `target-peak` = headroom x 100 nits; same OpenGL context. Decision at the first frame (mpv only knows the colors then), without an SDR flash. First frame with warm cache: 4K HDR ~207 -> ~240 ms, 1080p SDR unchanged (~217 ms). Added `Player::set_mpv_property` to the core (options depend on the screen, known only at runtime). Not verified: moving between two screens (only one available).
- [x] Subtitles above the controls bar while visible, moving up and down with its animation
- Subtitles above the bar (step 25, step 27): `Controls/SubtitleLift.swift` passes the core `set_subtitle_bottom_inset` (function shared with Windows) with inset = bar 60 + margin 16 + gap 8 pt (PiP: 48 + 8 + 8) multiplied by fade progress (same ease-out curve, 220 / 240 ms, display link only during animation), in backing pixels with the view height in the same pixels; `nil` at 0; repeated on every resize, full-screen and PiP change, skipping identical rounded values. With the settings panel open, the bar remains and so does the inset. First frame h264 1080p median 201 ms.
- [x] «Informazioni su Lanterna» panel as on Windows (lantern, version, two license buttons, component list), in the same space as settings
- About (step 26): `Controls/AboutModel.swift` (model, layout and reading `Contents/Resources/Licenses/README.txt`), `AboutPanelView.swift` (drawing and accessibility), `SettingsController` hosts both panels (opening one closes the other, without a new animation). Lanterna menu item and last item in the context menu; `build.sh` generates `Licenses/THIRD-PARTY-NOTICES.txt` from the README.

### 4.C Distribution

- [x] libmpv and its libraries inside `Lanterna.app`
- libmpv in `Lanterna.app` (step 21): `macos/tools/bundle-libmpv.py` copies libmpv and its 49 dependent libraries (50 dylibs, 63 MB in `Contents/Frameworks`), relinks them to `@rpath` and signs them ad hoc; `build.sh release` runs it, debug does not. Startup unchanged (h264 1080p first frame median 226 -> 223 ms). Homebrew build of mpv 0.42 and FFmpeg with `--enable-gpl --enable-version3`: the app containing it must be distributed under GPL (to be addressed in phase 5).
- [x] Decide Intel or universal app: universal app
- Universal app (step 23): executable and all dylibs in `Contents/Frameworks` contain `arm64` and `x86_64`. `macos/tools/build-deps.sh` builds mpv 0.42.0, FFmpeg 9.1, libplacebo 7.387.0, libass 0.17.5, FreeType 2.15.0, HarfBuzz 15.2.0, FriBidi 1.0.18 and dav1d 1.5.5 from official sources with pinned versions and SHA-256 values (x86_64 cross-compiled on the arm64 Mac), and combines each dylib with `lipo`; pkgconf, meson, ninja and nasm are also built in the cache (`~/Library/Caches/lanterna-deps`), no Homebrew. First build 3 min 36 s (14 cores), then idempotent (about 1 s). `build.sh release` uses it; Homebrew libmpv remains only for debug builds. 13 dylibs instead of 50: bundle 66.5 MB (previously 68.4 MB for arm64 alone). mpv without Lua: the core skips `osc=no` if the option does not exist. First frame h264 1080p median 198-217 ms (Homebrew build measured at the same time: 244-250 ms), hardware decoding active; under Rosetta median 268 ms.
- [x] Video format associations
- Associations (step 22): `Info.plist` declares a «Video» document type (Viewer role, Alternate rank: Lanterna appears in «Apri con» and can be chosen as the default without taking over files automatically) for the 14 formats in `VideoFiles.extensions` (same list as the core and the Open panel). All already have a system UTI; mkv, webm and ogv are also declared as imported types for macOS versions that do not recognize them. Verified with `lsregister -f` and `NSWorkspace.urlsForApplications(toOpen:)`: Lanterna appears for all 14. A second file opened with Finder or `open -a` replaces the one playing in the same window. Startup unchanged (median 233 ms). Windows does not register associations (no installer yet).
- [ ] Developer ID signing and notarization (postponed: no developer account for now; ad hoc signed DMG is done, step 48)
- Prerequisite from phase 2: UniFFI bindings for Swift.

### 4.D Features brought over from Windows (December 2026)

- Request from 2026-12-17: bring the Windows features from 3.E (audio and other formats), 3.H (window size) and 3.I (languages) to the Mac. Excluded are 3.F (automatic updates: the Mac does not yet have a distributed release or Developer ID signing, see 4.C) and 3.J/3.K (Windows installer and release).
- Everything drawn inside the window uses the same values as Windows; the frame, menus, shortcuts and system dialogs remain Mac-native.
- Order: merge first (the new core is required), then window size and audio in parallel, languages last (they touch all text, including new text).

- [x] Merge `initial-development` and expose the core through FFI (media type, artist, album, cover art, formats, `window_size`, `ui_language`, `auto_update`)
- [x] Window size when opening a video (Half, Original, Double, Custom)
- [x] Audio: compact window, cover art, audio full screen, video features disabled, Now Playing as music, «Apri» filters, audio document types and new video formats
- [x] Interface languages: 10 languages from the same files as Windows, selection at startup and immediate change from settings
- [x] System items (menus added by macOS, «Apri» panel) in the selected language, from the next restart
- [x] Esc with the settings panel open only closes it, even in full screen (as on Windows)

### 4.E Second alignment with Windows (0.4.0 → 0.7.1 and Insta360)

- Request from 2026-12-18: bring the Mac into alignment with Windows, which has added many features in the meantime. Comparison made the same day: 143 commits on `initial-development` since the last merge (`bcea915`, 2026-12-17).
- To bring over: casting to TV via DLNA (3.L, with ASS subtitle styling), resume position saved at the end of the session, 3.O interface, common-use features 3.P, video features 3.Q, locally generated and translated subtitles 3.R, Insta360 files 3.S with follow-ups and DJI Osmo 360 `.osv` files (the completed part of 3.T).
- Windows only, nothing to bring over: Windows installer and release, Windows firewall rule (the Mac has local network permission), registry and File Explorer, SMTC (the Mac has Now Playing), UI Automation (the Mac has VoiceOver), AMF/D3D12 GPU paths for HDR and Insta360, website. Automatic updates remain postponed to 4.C.
- To bring over when Windows finishes them: automatic subtitle translation (3.U, open PR), Google Cast (3.N), 3.V–3.Z.
- Same rule as 4.D: inside the window, the same values as Windows; Mac-native frame, menus, shortcuts and system dialogs. New text comes from the same `windows-kit/i18n/*.toml` files.
- Order: merge first, then one step at a time because almost all touch menus, settings and `PlayerController`; DLNA, generated subtitles and Insta360 can be done in parallel in separate working directories.
- [x] Step 35: merge `initial-development` into `macos-development`; core, FFI and Mac app build, core and Swift tests pass
- Done on 2026-12-18 (step 35): merge without changes to `windows/`. Conflicts resolved in `core/src/player.rs` and `core/tests/integration.rs` (kept Mac OpenGL rendering and `set_mpv_property` alongside Windows features) and in the plan. The bridge now has `ProjectionKind::DualFisheye` and leaves new `Settings` fields (and `lenses`) at their defaults; `Info.plist` declares `.insv` and `.osv`; the menu uses the new title «Audio». A `core/src/insta360.rs` test used a Windows path and is now portable. Four integration tests and two casting tests still fail on the Mac only because samples or `ffmpeg.exe` are missing.
- [x] Step 36: resume position saved when the session ends (exit, shutdown, end of session, `SIGTERM`/`SIGHUP`/`SIGINT`)
- [x] Step 37: 3.O interface (reorganized context menu with submenus as on Windows, shortcuts panel generated from the key table, clearer confirmations)
- [x] Step 38: common-use features 3.P (subtitle and audio delays saved per file, subtitle size and background, file and folder repeat, audio output, recent files on the empty screen, multiple files dragged in as a playlist, grouped settings)
- [x] Step 39: video features 3.Q (fill screen, rotation with window adjustment, A-B repeat with the segment on the bar, automatic deinterlacing, shuffle, playlist panel)
- [x] Step 40: casting to TV via DLNA (button, submenu, remote control, quality, remembered TVs, subtitles; `ffmpeg` with VideoToolbox; local network permission)
- [x] Step 40b: command-line `ffmpeg` inside `Lanterna.app` (LGPL FFmpeg with aac/ac3 encoders, mpegts/adts muxers and VideoToolbox, built by `macos/tools/build-deps.sh`), so the release build also converts files that the TV cannot play as-is
- [x] Step 41: locally generated and translated subtitles 3.R (whisper.cpp and llama.cpp with Metal, generation ahead of playback, progress, cancellation, translation, settings)
- [x] Step 41b: publish the whisper runtime for macOS (tag `whisper-runtime-4`, `build-macos` job in `whisper-runtime.yml`) and pin its size and SHA-256 in `WHISPER_RUNTIME_MACOS_ARM64` in `core/src/speech/catalog.rs`
- [x] Step 42: Insta360 and DJI Osmo 360 files (lenses stitched in 360 view, LRV preview fallback, warnings with icons, thumbnails, playlist, horizon leveling, orientation sphere instead of compass)
- [x] Step 43: final 4.E verification on the Mac: universal release build, full on-screen walkthrough of new features, tests, documentation
- [x] Step 44: Windows work from 18-12 (DJI Osmo 360 and 360 II stitching with camera calibration, continuous horizon leveling for Insta360 X3, X4, ONE RS 1 inch and ONE X2)
- [ ] On-screen test of step 44 on the Mac with real camera files (on the Windows PC in `C:\WebDev\campioni-360`, to be copied to the Mac and specified with `LANTERNA_CAMPIONI`): DJI lens stitching without visible seams and a level horizon while the camera moves
- Final verification (step 43): `cargo test -p lanterna-core` passes except for the 3 known tests on 360 samples (`integration.rs`); core and FFI clippy without warnings; FFI tests (110 + 2 + 16), `test_gen_strings.py` (8) and `swift test` (101) pass; universal `build.sh release` (executable and included `ffmpeg` `x86_64 arm64`), the release app plays a sample; on-screen walkthrough with screenshots of the window only (empty screen with «Continua a guardare», settings panel, shortcuts, playlist, A-B segment, online translation, Insta360 sample, German without truncation), no differences to fix
- Strings: all keys are present in the 10 languages (shared and `macos/i18n`); no English placeholders in non-English files (only identical words such as «Audio», «Video», «Format:»)
- To do later: no real TV tested (the cast button appears only with a known TV); Developer ID signing still to be done (4.C); bring over 3.U, 3.N and 3.V–3.Z when Windows finishes them

### 4.F Third alignment with Windows and automatic macOS release

- Request from 2026-12-18: bring the Mac up to date with Windows and merge `macos-development` into `initial-development`; the release that starts automatically on merge to `main` (currently only the Windows installer) must also publish the Mac app.
- To bring over (45 commits on `initial-development` since the last merge): automatic subtitle translation 3.U, Hy-MT3 models with PC checks and local-only translation 3.V, core fixes for Insta360 and «riproduci di nuovo a fine file». 3.N and 3.W–3.Z have not yet started on Windows: they remain out of scope.
- Mac release without a developer account (see 4.C): ad hoc signed universal app in a DMG, not notarized; on first launch it must be opened from System Settings > Privacy & Security > «Apri comunque». Developer ID signing will be added when the account is available.
- Same version for Windows and Mac: the release check also compares `macos/Info.plist` and `macos/ffi/Cargo.toml`. A release is published only if both builds pass.
- Order: merge first, then 3.U and 3.V one after the other (they touch the same files); automatic release in parallel, in a separate working directory.

- [x] Step 45: merge `initial-development` into `macos-development`; core, FFI and Mac app build, core, FFI and Swift tests pass
  - Done on 2026-12-18 (step 45): merge without text conflicts (including in the plan, which combines Mac 4.F and Windows 3.U/3.V) and without changes to `windows/` beyond those brought in by the merge. The FFI bridge follows the new core: cache `set_info` replaced by Windows language logic (`set_model`, `lock_language`, `note_heard`), `GEMMA_TRANSLATION` replaced by `HY_MT3_LIGHT`, Gemma terms link removed. The core no longer has the online translation service: to avoid touching Swift, `speech/service.rs` (copy of the service list removed from the core) and `speech/legacy.rs` (online engine, service, address, model and warnings kept in memory for the session, no longer on disk; `KeyedTransport` adds the API key to the core client) keep the online dialog working. Online text removed from `windows-kit/i18n` was moved to `macos/i18n/*.toml` with the `mac_` prefix and the Swift/Rust keys renamed. For step 47: remove all of this (online dialog, engine/service rows in settings, `legacy.rs`, `service.rs`, `keyring.rs`, `mac_translation_*` keys) and bring over the local Hy-MT3 models; the model terms link is already gone.
- [x] Step 46: automatic subtitle translation 3.U on the Mac (prompt and automatic start, translation indicator, switch, subtitles hidden only during translation)
  - Done on 2026-12-18 (step 46): brought over Windows 3.U. Pure logic in `macos/ffi/src/speech/auto.rs` (copy of `windows/src/speech/auto.rs` at the time, with the retracted response from da59944), per-file state and flow in `macos/ffi/src/speech_ctl/auto_flow.rs`; the engine remains the `legacy.rs`/`service.rs` bridge (step 47). Prompt with «Non chiedere più» checkbox (native dark NSAlert, closed by the core if no longer applicable), automatic start, original subtitles hidden only while waiting, translations already saved on opening, «Traduzione dei sottotitoli…» indicator (`WorkingView`, same values as Windows) and switch in settings after the service. `translate_auto` and `translate_never_ask` now pass through the bridge. Prompt and indicator tested on screen (with a debug hook); a real translation was not tested: the Mac has no engine or models installed.
- [x] Step 47: Hy-MT3 models and local-only translation 3.V on the Mac (model selection based on hardware, processor check, online services removed with saved key cleanup, settings)
  - Done on 2026-12-18 (step 47): on the Mac, translation is local only with Hy-MT3 models (Light and Accurate), selected based on Mac memory (thresholds of 2 and 7.5 GiB, Automatic from 10 GiB; Intel has no engine); removed online services, temporary bridge and dialog; one-time cleanup of keys in Keychain (`credentials_cleaned`); settings with graphics card and translation model. Processor check, calibration and GPU lock not brought over (no CPU engine, Metal only).
- [x] Step 48: automatic macOS release: `release.yml` builds, tests and packages the universal app in a DMG on a macOS runner and attaches it to the same release as the Windows installer
  - Done on 2026-12-19 (step 48): PR #143: `build-macos` job on the `xcode-27` runner, ad hoc signed universal DMG `Lanterna-<versione>-macOS-universal.dmg` in the same release as the Windows installer, Mac versions updated to 0.7.1 and checked by `prepare`, `FileAssociationTests` skipped in CI because it depends on the runner's type database, first cold-cache build about 24 min.
- [x] Step 49: final 4.F verification (universal release build, on-screen walkthrough of new features, tests) and PR `macos-development` → `initial-development`
  - Done on 2026-12-19 (step 49): full checks on the branch with steps 45-48: clippy `-D warnings` clean on the core and FFI bridge; core tests 400+15+17+9+12 passed and integration 78 passed / 3 failed (the 3 known 360 sample failures); FFI bridge tests 150 passed (the `cast` test timed out once in the full run and passes 2 out of 2 times on its own); `test_gen_strings.py` 8 passed; `swift test` 229 tests without errors, including `FileAssociationTests`; `macos/build.sh release` passed: executable and included ffmpeg `x86_64 arm64`, `codesign --verify --deep --strict` passed. On-screen walkthrough with a disposable HOME: the release app opens and plays a 360 video with the compass; settings and context menu were not tested on screen because computer access could not be approved remotely.
### 4.G Fourth alignment with Windows (after 0.8.1)

- Request from 2026-12-21: check whether the Mac and Linux apps need testing or realigning with Windows, and do it. Both are missing the interface of everything Windows gained after 0.8.1 (3.V, 3.W, 3.X, 3.Y, 3.AA); the core parts are already shared. The open gaps are listed in `docs/agent/domain/parity-matrix.md`.
- Same rule as 4.D: inside the window the same values as Windows; Mac-native frame, menus, shortcuts and system dialogs. Text comes from the existing `shared/i18n` keys.
- Same step on Mac and Linux (6.G) at the same time, in separate working directories, one PR each into `initial-development`; the PR is reviewed and merged before the next step. The parity matrix rows are updated in the same PR.
- Order: the bar first, because prompts, panels and the gear hang from it.
- [x] Step 50: baseline tests on Mac and Linux, thumbnail loader test no longer depends on timing
- [x] Step 51: control bar and icons as on Windows (3.AA): single row, collapsible volume with boost up to 130 %, clickable times, seek preview with chapter name, chapter OSD, YouTube keys, narrow tiers, audio window
- [x] Step 52: gear panel (Speed, Subtitles, Audio, Chapters) and keyboard focus over the bar
  - Note: the running Mac app has not been checked by hand yet (hover, VoiceOver, Tab with Full Keyboard Access); real window and controller are covered by tests. Hand check in step 59.
- [x] Step 53: subtitles (3.W): Appearance and Delay submenus, second subtitle, sync with audio
- [x] Step 54: series (3.V): skip button, next episode, sleep timer, settings, playlist labels
- [x] Step 55: series: "Mark the intro" and search in the other episodes
- [x] Step 56: addresses, passthrough, statistics panel (3.X)
- [x] Step 57: phone remote control (3.Y)
- [x] Step 58: small gaps: Insta360 full-resolution prompt, long notices on up to 3 lines, context menu from the keyboard
- [x] Step 59: final verification: universal release build, tests, on-screen walkthrough, spec and user checks

### 4.H Fifth alignment: macOS and Linux with the features added after 0.8.1

- Request from 2026-12-22: bring macOS and Linux level with the new Windows features only, without a general clean-up: no duplicated logic, main functions in core, files of about 600 lines, everything tested. Covers Linux too.
- [x] Core library tests build and run on macOS, also in CI (#264)
- [x] Picture rules (zoom, rotation, window size) once in core; 2:1 window for GoPro MAX on Linux (#266)
- [x] Chapters in the menus, check mark on the loaded LUT, gear panel as on Windows; chapter rules in core (#267)
- [x] macOS: pictures no longer enter the recent files, through the tracker of the core (#268)
- [x] Linux: bar, model, commands and key table split by topic (#269)
- [x] Screenshots save what is shown: 360° view, log colours, rotation (#271)
- [x] Tried in the running apps: macOS on the Mac, Linux in a container (software graphics)

Still to do, found during this work:

- [x] macOS and Linux: camera RAW pictures checked in the running apps
- [x] Linux: the new icons in the running app and in the file manager (virtual machine); the start screen fits in small windows too
- [ ] macOS: the new icons in the Finder and the Dock (the files in the bundle and the start screen are checked)
- [x] Linux: the open dialog takes one file only; Windows and macOS take several and make a playlist (`linux/src/dialogs/ui.rs` `pick_file` → `open_multiple`)
- [x] macOS: `Lanterna a.mkv b.mkv` on the command line plays only the first file; Windows and Linux make a playlist (`macos/Sources/Lanterna/app/CommandArguments.swift`)
- [x] Sleep timer fade: on Linux a volume the user changes during the fade becomes the new base (`fade_step`). Check whether Windows (`apply_fade`) and macOS (`fadeBase`) overwrite it, and put one rule in core
- [x] Shortcuts panel: same order of the rows on the three apps (Windows is the reference)
- [x] To confirm in the apps, seen only by reading the code: Linux translation-model hint empty while the hardware is read (Windows shows a fixed text); macOS asks Yes/No before deleting the translation model where the others ask Delete/Keep; number-pad keys on Linux Checked in the code: the hint and the number pad are right on Linux, and the question before deleting the model is Yes/No on all three apps.
- [x] Photo editor: rules written once per app moved to core (#327). The course of a session (what waits for it to close, saving, late answers), the queue of requests, the keys the panel takes, what is off while editing, the room for the picture beside the panel and the shape of the crop frame
- [x] Bar layout in core: the same computation is written in Windows (`controls/bottom_bar.rs`), Linux (`controls/layout.rs` and `layout/image.rs`) and macOS (`BarLayout.swift`), photo bar included. A change of its own, it touches Windows a lot
- [x] Other logic written in more than one app, to move to core one piece at a time: skip and next-episode decisions, sleep timer steps, intro scan worker, statistics rows, audio window geometry, values offered in the settings, words and colours of the phone remote page, movement of the 360° view. Larger: gear panel, menu entries, key table, speech worker Done by the code audit series: the rules moved into core; what is still written twice is toolkit code (panel layouts of Windows and Linux, the UniFFI mirrors on macOS).
- [x] Source files still over about 600 lines, tests excluded. Core: `cast/hls/mp4.rs`, `engine/player/load.rs`, `image/sniff.rs`, `cast/plan.rs`, `engine/mpv.rs`, `engine/player/image_view.rs`, `media/intro.rs`, `engine/player/events.rs`, `library/playlist.rs`, `media/thumbnails.rs`. Linux: `series/intro.rs`, `app/controller.rs`, `media_session/dbus.rs`. macOS bridge: `speech_ctl/auto_flow.rs`. Windows files were not looked at in this round Reviewed by the code audit series: files above 600 lines are listed in the pull request of its last step; no further split was made.
- [ ] Decide what a screenshot of a transparent picture saves: macOS and Linux keep the transparency, Windows saves the checkerboard. The same on all three, or a difference by design in the parity matrix
- [x] macOS: applying log colours on a paused video showed a half-converted picture for up to about half a second (#330)
- [ ] Linux: see whether the same happens there; the app draws video in a similar way
- [x] Tests that can fail by timing: `load_notification_is_prompt_and_ordered` (50 ms limit) and `a_zoomed_drawing_is_drawn_again_in_place_without_a_new_load` (failed once in an interrupted Linux run, passed in the next) The core tests were run three times in a row at the end of the code audit series.
- [x] Linux: every 1.0.0 feature tried in the running app (pictures, editor, 3D models, series, two subtitles, small window), in the virtual machine
- [x] Linux: the Flatpak could not save an edited picture; a copy now goes through the system's save dialog (#331)
- [x] Linux: the keyboard was dead after a submenu of the context menu (#335)
- [x] Linux: the file manager offers Lanterna for PLY, FBX, USD and the rarer picture files
- [x] macOS: the photo editor, pictures, the 3D viewer, menus, panels and keys tried in the running app (left: pinch, hover, the file panels)
- [ ] Linux: a Flatpak built from the manifest, saving a picture from an ordinary desktop session
- The checks that need real hardware (Linux graphics card, HDR screen) are in `docs/user-checks.md`. Lanterna as an app for pictures ("Open with") is in 7.L.

## Phase 5 — Release

- [x] Check the licensing obligations for libmpv (LGPL) and FFmpeg
- About (step 26): the credits in the «Informazioni su Lanterna» panel are done on Mac (component list from the licenses README, buttons for the `Licenses` folder and `THIRD-PARTY-NOTICES.txt`); the remaining obligations still need checking.
- Done (step 23): the macOS app's libmpv is now LGPL-2.1 or later as a whole: mpv with `-Dgpl=false`, FFmpeg without `--enable-gpl`, `--enable-version3` and `--enable-nonfree` (the script stops if configure reports another license), libplacebo and FriBidi LGPL-2.1+, libass ISC, HarfBuzz MIT, FreeType FTL, dav1d BSD-2. Separate dynamic libraries (replaceable). License texts and README with versions and source URLs in `Contents/Resources/Licenses`. Still missing: sources (or a written offer) distributed with the binaries, credits in the About window, an FTL credit line in the documentation; Windows libmpv (shinchiro build) has not been reviewed.
- Done on 2026-12-18: matching sources published in the service release `libmpv-sources-1` (the 22 archives pinned by the script, verified with SHA-256, the script and instructions; 71 MB); `THIRD-PARTY-NOTICES.txt` and `licenses/README.txt` with project and website URLs, source location, a written offer valid for 3 years, and components downloaded on demand (whisper.cpp engine, whisper models, llama.cpp, Gemma with its terms of use). They will be included in the installer starting with the next version after 0.7.0. The same remains to be done for the Mac build.
- About (step 26): the credits in the «Informazioni su Lanterna» panel are done on Mac (component list from the licenses README, buttons for the `Licenses` folder and `THIRD-PARTY-NOTICES.txt`); the remaining obligations still need checking.
- Done (step 23): the macOS app's libmpv is now LGPL-2.1 or later as a whole: mpv with `-Dgpl=false`, FFmpeg without `--enable-gpl`, `--enable-version3` and `--enable-nonfree` (the script stops if configure reports another license), libplacebo and FriBidi LGPL-2.1+, libass ISC, HarfBuzz MIT, FreeType FTL, dav1d BSD-2. Separate dynamic libraries (replaceable). License texts and README with versions and source URLs in `Contents/Resources/Licenses`. Still missing: sources (or a written offer) distributed with the binaries, credits in the About window, an FTL credit line in the documentation; Windows libmpv (shinchiro build) has not been reviewed.
- Windows (done): LGPL libmpv built from source with `windows/tools/build-libmpv.sh` (MSYS2 UCRT64, versions pinned and verified with SHA-256; mpv 0.42 `-Dgpl=false`, FFmpeg 9.1 LGPL, libplacebo d3d11 + libdovi, libass DirectWrite, uchardet). 51.6 MB DLL instead of 123, faster startup (1080p 191 versus 205 ms, 4K HDR 194 versus 229) and less memory; 17.8 MB installer instead of 34.7, with license texts and `THIRD-PARTY-NOTICES.txt`. "Informazioni su Lanterna" panel (context menu) with version, components and licenses read from `licenses/README.txt`, buttons to open licenses and notices. Still missing, as on Mac: sources or a written offer with the binaries and a public project URL in the notices.
- [ ] First public Windows release
- [ ] First public macOS release

### 5.A Release 1.0.0

- The website is published at every merge into `initial-development` or `main`, so it already describes features that the downloadable 0.8.1 does not have (split recordings, AVCHD, GoPro MAX, log colors, wheel zoom).
- [x] Decide (user): the next release is 1.0.0; the website stays as it is until then
- [ ] Decide which open pull requests go in, then complete `docs/release-notes/v1.0.0.md`
- [ ] Try the release build on Windows with the user's own videos (user)
- [ ] Retake the website tour video and stills with the new control bar (`tour-1080.mp4`, `tour-720.mp4`, `tour-poster.jpg`, `tour-thumbs.jpg`, `frame-seek.jpg`)
- [ ] Merge the website update (#262, draft) together with the release, not before
- [ ] Set the release date in the Linux metainfo, then publish 1.0.0 (user's decision)
- [ ] Delete the test screenshots of 2026-12-22 in `Pictures\Lanterna` on the Windows PC, after the user's OK

### 5.B Brand icons and file icons

- Request: the app icon and the file icons must use the lantern drawn inside the app (`draw_lantern`), not the old placeholder; the lantern on the start screen must always show, also with "Continua a guardare" rows; file icons tell the type apart by shape, in Lanterna colours only: film strip (video), photo print (image), record in its sleeve (audio), solid cube (3D model); 360 files get a "360" badge in the bottom-right corner.
- Decision: SVG sources in `shared/brand/`, one generator for every platform output (`.ico`, `.icns`, hicolor PNGs). Image and 3D model icons are wired on Windows and macOS; the 360 picture icon is wired to `.insp` (Windows `Lanterna.Image360File`, macOS own document type).
- Decision: a different icon per file content (a 360 `.mp4` or `.jpg`) needs a thumbnail provider per platform: later, separate step. Now only the extensions that are 360 by themselves get the badge (`.insv`, `.osv`; `.insp` with the image viewer).
- [x] SVG sources in `shared/brand/` (app, video, video 360, audio, image, image 360, 3D) and generator for all platform icons (`tools/make-icons.py`)
- [x] Windows: new app icon, video/audio/360 file icons in the exe, ProgID `Lanterna.Video360File` for `.insv`/`.osv` in the installer and in the language refresh
- [x] Start screen on Windows: the lantern always shows, smaller above the "Continua a guardare" rows (checked with captures at three window heights)
- Start screen on Linux and macOS: same layout and numbers (`lantern_compact`, `lantern_compact_gap`), written but not built on this PC.
- [x] Image and 3D model icons: Windows exe resources 5 and 6 with `DefaultIcon` of `Lanterna.ImageFile`/`Lanterna.ModelFile`, macOS `FileImage.icns`/`FileModel.icns` in Info.plist
- [ ] macOS: build, run the tests and check the start screen with rows and the document icons in Finder (`.mp4`, `.mp3`, `.insv`, `.jpg`, `.glb`)
- [ ] Linux: build, run the tests and check the start screen with rows and the 360 icon on `.insv`/`.osv` (MIME types `video/x-insta360-insv`, `video/x-dji-osv`)
- [ ] Check on Windows: Explorer icons for video, audio, `.insv`, pictures and 3D models, start screen with and without rows

## Phase 6 — Linux interface (`linux/`)

- Specification in [docs/linux-app-spec.md](../linux-app-spec.md): Rust + GTK4 + libadwaita, core used directly; GNOME window frame and menus, Windows graphics inside the window. Wayland first, working X11.
- Development is on Mac in a UTM virtual machine with Fedora Workstation aarch64 (no Linux PC available, decided on 2026-12-17). VM measurements are only for comparing versions against each other; the optimized video path and native X11 must be tested on a real Linux PC (including from a USB stick) before release.
- Branch `linux-development`, created from `macos-development` (contains the libmpv rendering context in the core) with `initial-development` merged in. Each step has a `linux-development-stepN-…` branch and a PR to `linux-development`; Windows and Mac updates are integrated with a merge (never rebase).
- All Linux code is in `linux/` (crate `lanterna-linux` with its own `[workspace]` and `Cargo.lock`): no changes to `core/` or the root `Cargo.toml` unless necessary (flag in the PR).
- Application ID `io.github.franz_89.Lanterna`.

### 6.0 Virtual machine prototype

- [x] Specification and plan (step 0)
- [x] VM ready (step 1): UTM with QEMU backend and `virtio-gpu-gl` display, Fedora Workstation aarch64, SSH access from Mac with a key, RPM Fusion with full `ffmpeg`, `gtk4-devel`, `libadwaita-devel`, `mpv-libs`, `libepoxy-devel`, Rust; repository cloned in the VM, `bash tools/make-samples.sh` and `cargo test -p lanterna-core` pass. Linux section in the README (requirements and setup)
- VM (step 1, PR #33): `linux/tools/vm/` creates the VM from Fedora 45 Cloud aarch64 with cloud-init (passwordless `lanterna` user, Mac SSH key), then `vm.sh provision` installs GNOME with automatic login, RPM Fusion ffmpeg, dependencies and Rust; `vm.sh run|gui` copies the repository and runs commands in the VM. Fedora has mpv 0.41: the core thumbnail generator no longer assumes the name `00000001.jpg` (0.41 keeps counting across files). Core tests in the VM: 52 + 38 passed.
- [x] Empty window (step 2): `linux/` crate with `AdwApplication` (ID above, `HANDLES_OPEN`, single instance), black window with forced dark style and no white flash, transparent header bar over the content, opening a file from the command line, `--measure` with the `LANTERNA_TIMING` line (visible window)
- Empty window (step 2): `linux/` (package `lanterna-linux`, binary `lanterna`, its own `[workspace]` and `Cargo.lock`, gtk4 0.11.5 and libadwaita 0.9.2 with GTK 4.24 and libadwaita 1.10 from the VM). `AdwApplication` `io.github.franz_89.Lanterna` with `HANDLES_OPEN`: a second launch with a file reuses the window (verified, one process). 960x540 black window via CSS, forced dark style, transparent header bar in `GtkOverlay` over the content, title = file name. `--measure` (removed by us before GApplication) writes `LANTERNA_TIMING` with `impl` `linux`, `loaded_ms` and `first_frame_ms` at -1, and appends the line to `timings.log` in the core data folder (`~/.local/share/Lanterna`, not next to the executable as on Windows). Window visible at the frame clock's first `after-paint`: 446 (cold), 158, 141 ms from process start (source resolution 10 ms, from `/proc`). Clippy without warnings.
- [x] Video with `GtkGLArea` + render API (step 3): the player is created on a thread in parallel with GTK startup, mpv draws in the GL area, core callbacks passed to the GLib main loop; complete `--measure` (file loaded, first frame); input left to the app
- Video (step 3): `video.rs` wraps a `GtkGLArea` (no depth, focus or input) and connects `render` to the core: as soon as the area is realized and the player is ready, `attach_gl_renderer` is called, the mpv callback wakes the main loop with `MainContext::invoke` (only one `queue_render` pending at a time), `render_frame` draws into the framebuffer bound by GTK (`GL_FRAMEBUFFER_BINDING`), in device pixels (scale included) and with `flip_y`; the renderer detaches on `unrealize` with the current context. GL functions for mpv are resolved at runtime in `gl.rs` (`glXGetProcAddressARB` only if the current context is GLX, otherwise `eglGetProcAddress`, then `dlsym`). `startup.rs` creates the player on a thread from the start of `main` and brings core callbacks to the GLib main loop; the file opens on the same thread only after the renderer is attached (if opened earlier, mpv discards the video with «No render context set») and a second instance forwarding a file starts nothing. `main` sets `LC_NUMERIC=C` before anything else (libmpv requires it) and disables GTK's `setlocale`. Complete `--measure` with a file: prints after the first frame is drawn and exits. In the VM (virgl, GTK `GskGLRenderer`, GLES 3.0, software decoding) h264 1080p: window 331-930 ms, file loaded 883-1001 ms, first frame 934-1208 ms (five runs); 10 s of playback: 1 dropped frame, 0 late, 30 fps. Under XWayland in the VM the video attaches (GL on EGL), but GTK's frame clock stops redrawing after the first frame (also happens with the empty window from step 2): the first video frame is not reached; check on real X11. With GLArea the empty window takes 300-1400 ms (versus 141-158 ms in step 2). Still missing: coalescing core state queue (nothing uses it until the controls exist).
- Startup (step 4): the window was slow (median 840 ms versus 141-158 ms in step 2) for two reasons measured with temporary timestamps: realizing the `GtkGLArea` with the window made the first draw wait about 270-550 ms (GTK's first GL frame in virgl), and creating the player in parallel with GTK, with libmpv loaded and `mpv_create`, delayed window startup by about 150 ms. The window now appears with only the black background, and only after the first draw is the video area added and the thread that creates the player started (the file still opens when the renderer is attached). Five runs before/after (medians): window 840 -> 403 ms, file loaded 897 -> 870 ms, first frame 1044 -> 1052 ms. That leaves 403 ms versus 153 ms in one of six runs: even without the player, the window almost always appears at ~410 ms (sometimes at 153 ms), so the variation is in the environment (compositor/virgl), not our code. Hardware decoding: the core uses `hwdec=auto-safe` (`no` if disabled); in the VM probing costs ~350 ms (file loaded at 550 ms with `hwdec=no`, but the first frame remains at ~1030 ms because software decoding is slower). Restricting the list to `vaapi,nvdec` did not change the timings (the cost is in VAAPI/NVDEC probing, the very ones needed on real PCs), so `auto-safe` remains unchanged and needs testing on a real PC in phase 6.C. Full screen: F11, F, Enter and double-clicking the video enable it, Esc exits it, the header bar hides.
- [x] Tests and measurements (step 4): 1080p H.264 from `samples/` plays smoothly in the VM; resizing and full screen without black or stale frames (UTM window captures during the action); test under XWayland (`GDK_BACKEND=x11`); `--measure` timings recorded here as a VM reference
- Visual tests (step 4): keyboard and mouse simulated in the VM with `ydotool` (uinput), UTM window captures with `screencapture -l` every ~100-250 ms. Entering and leaving full screen (F11, F) and maximizing/restoring with video playing: no black or frozen frames, video always centered with black bars. XWayland cannot be tested in the VM (GTK stops redrawing after the first frame even without video): deferred to a real PC. Resizing by dragging the edge not tested (only maximize/restore).
- [x] Write the phase 6.A steps using what was learned from the prototype (step 5)

### 6.A App foundation

- Same order as Mac (4.A): first what appears over the video, then input, menus and settings, finally the optimized video path. Values and drawings from `windows/src/theme.rs` and `windows/src/ui/` (same constant names), text from `windows/src/strings.rs` (Italian for now).
- Glass: same static gradients as Windows (`GLASS`, `GLASS_LIGHT`, `RIM`, `TOP_SHADE`) drawn with `GtkSnapshot`, no live blur (costs frames in GTK compositing).
- Wayland does not allow an app to choose the window position or stay always on top: window state saves only size and maximization; the "Sempre in primo piano" item is absent on Linux.
- [x] Controller and window (step 6): `controller.rs` with core events collected on the main loop (at most one pending state update), complete `theme.rs` and `strings.rs`; window with minimum size 480x270, initial size fitting the video to 70% of the work area on the first `on_file_loaded` (without jumping if the user has already resized it); volume and size remembered in core settings
  - Done: `controller.rs` (bridge from core to main loop with only one pending state update, command thread with coalescing by key, settings loaded at startup and saved on exit, including on SIGTERM/SIGINT), `theme.rs` and `strings.rs` copied from Windows; minimum window 480x270, default 1280x720 reduced to 70% of a small screen (GNOME maximizes windows that are almost as large as the screen), fit to video on first `on_file_loaded` (4:3 on 1280x800: 747x560), size and maximization saved (x/y at 0: Wayland does not provide the position), volume reloaded and saved. VM startup unchanged: medians of 5 runs 426/672/854 ms (window/loaded/first frame) versus 429/901/1085 for the baseline in the same session.
- [x] Controls over the video (step 7): glass bottom bar (play/pause, previous/next file, elapsed time, duration or remaining time on click, volume with mute, subtitles, full screen) with Windows adaptive widths, OSD, animated center glyph, title bar fading with the controls, automatic hiding after 2 s of inactivity during playback (never while paused, over a control or with a menu open), cursor hidden with the controls
- Controls over the video (step 7): `linux/src/ui/` module with a single `Layer` widget over the video (does not receive input; the coordinator in `ui/mod.rs` hit-tests window gestures) that draws a shadow under the header, glass bar with Windows adaptive widths (640/432/308/176), OSD, center glyph (scale .78→1.10, 260 ms) and frame-clock fades only while something is moving. Glass and icons (same shapes as Segoe glyphs: rounded triangle, bars, speaker with 1-3 waves, subtitles, full screen) are drawn once with Cairo into cached textures: gradient masks, opacity groups and per-frame path fills caused the VM's virtual GPU to hang. Bar: play/pause, previous/next, time, seek bar (buffered, played, click and drag, chapters), duration/remaining on click, mute + volume, subtitles (amber + dot; `Controller::select_subtitle`), full screen. Hides after 2 s during playback (never while paused, over a control, or dragging), cursor hidden with the controls, Space/K and single-click on the video (after the double-click interval) toggle pause. Controls appear after the first video frame so they do not delay it: `--measure` over 5 runs alternating with step 6, medians window 388 / loaded 828 / first frame 1003 ms versus 432 / 892 / 1077; dropped frames in 10 s of playback: 0 with controls visible and 0 hidden. Note: in the VM each frame leaves a `sync_file` open (about 30 per second, even without controls): beyond 1024 descriptors the app hangs after about 35 s of playback, to investigate separately (`ulimit -n 100000` in tests). Not done: tab/arrows on controls, AT-SPI accessibility, menu popovers (remain for steps 8-10).
- Fix outside the steps (found during step 7): the app hung after ~35 s of video because libmpv 0.40/0.41 creates a `glFenceSync` for every frame with the render API and never deletes it (mpv bug #17217, fixed after 0.41); with virgl each fence is a `sync_file` descriptor and at 1024 the process stops. The core now gives libmpv a `glFenceSync` that creates nothing (as fixed versions do) and disables `vd-lavc-dr`, the only other use of fences; this also applies to the Mac render API (there it only leaked a little memory per frame).
- [x] Seek bar (step 8): chapters, tooltip with time and preview (`ThumbnailGenerator` on a thread, 80 ms wait between requests), dragging with keyframe seeks and exact position on release
- Seek bar (step 8): tooltip above the bar with time and chapter (same values as Windows, kept 8 px from the edges) and a preview at that time; a thread (`ui/thumb.rs`) produces the preview, creating the `ThumbnailGenerator` with its second mpv on first hover, receiving only the latest request (80 ms wait after the last movement), decoding the JPEG off the main thread with `gdk::Texture::from_filename` (less than 1 ms) and delivering the pixels to the main loop; textures remain in a cache of 48 previews in 5 s blocks. Without video the tooltip shows only the time, as on Windows. Dragging sends keyframe seeks at most every 50 ms (`ui/scrub.rs`) and an exact seek on release; the position stays at the target for 1200 ms. Chapters with gaps and a track that grows from 4 to 6 px were already in step 7.
- [x] Empty screen and file opening (step 9): amber lantern and "Apri file" button as on Windows, `GtkFileDialog` with video filter, file drag-and-drop onto the window (`GtkDropTarget`), errors in the OSD without dialog windows
  - Note: the empty screen is a separate widget below the controls layer and appears after the first window draw (drawing it immediately cost about 150 ms at startup without a file); if a file fails to play (mpv error), the app returns to the empty screen; if opening fails immediately (nonexistent file), the playing video continues and only the message appears; drag-and-drop has no highlight, as on Windows. Not verified in the VM: dragging with the mouse.
- [x] Keyboard and mouse (step 10): the full Windows shortcut table with Ctrl, wheel for volume, single-click after the double-click interval, window dragging from the video area (compositor `begin_move`), Ctrl+Q and Ctrl+W to exit as in GNOME, Q as on Windows
  - Done: `input.rs` is the pure key table (same commands as `windows/src/input.rs`; Ctrl+Q, Ctrl+W and Q close) with tests for the entire table, repeats (only seeks and volume repeat) and wheel accumulation (one wheel click is one step, the touchpad accumulates 40 px per step); `ui/commands.rs` executes commands with the same OSD messages as Windows. The key controller is in the window's capture phase; with nothing open Tab moves the ring to the «Apri file» button. Tab in the bar moves the ring across controls (keyboard only, removed by a click or Esc), Space and Enter activate the control. A drag from the video (beyond the GTK threshold, not from the bar, header or in full screen) hands the window to the compositor with `begin_move` and does not pause. The volume slider no longer unmutes (as on Windows); keys and wheel do. Ctrl+S saves to `Pictures/Lanterna` (XDG folder) with the result in the OSD. Fixed from step 9: a file without a local path (sftp://, trash://) shows «Impossibile aprire il file» and folders are skipped among dropped files. Verified in the VM with ydotool: Space, arrows, Up/Down and wheel, M, ], Backspace, S, A, N/P, Shift+Right while paused, F/Enter/Esc, Ctrl+O, Ctrl+S, Tab, Q, Ctrl+Q, Ctrl+W, window dragging. `--measure` medians 417 / 894 / 1052 ms.
- [x] Menu (step 11): one model (like `windows/src/menu.rs`) for the context menu and title bar main menu, with `GtkPopoverMenu`: audio tracks, subtitles, load subtitles, speed, aspect ratio, open file, settings, about
  - Done: `menu.rs` is the pure model (items, order, separators, check marks, speeds 0.5 - 2, aspect ratios Automatic/16:9/4:3/21:9/1:1, like `windows/src/menu.rs` without «sempre in primo piano», Picture-in-Picture and 360, which are unavailable on Wayland or coming in 6.B) with seven tests; `ui/menus.rs` turns it into `GMenu` and stateful `GAction` actions (audio tracks, subtitles with «Disattivati», speed, aspect ratio) and displays it in a native `GtkPopoverMenu`: context menu (right-click, Shift+F10, Menu key) and «open-menu-symbolic» button in the title bar (F10 opens it). Same model for both, including tracks: on a player they are changed most often and the button is the only visible route without right-clicking. The model is rebuilt on every opening (with a new `GMenu`: modifying the old one makes GTK create duplicate submenu pages and the menu does not open). Keys shown in items are only hints (`accel` attribute, no accelerator registered) because the key controller already handles them. With a menu open, window keyboard commands are suspended, controls stay visible and Esc closes the menu without exiting full screen. «Carica sottotitoli» opens a `GtkFileDialog` with mpv formats and shows «Sottotitoli caricati». Settings and About are disabled until step 12. The selected aspect ratio returns to Automatic on each new file, as on Windows. Verified in the VM with ydotool: right-click, Shift+F10, Audio, Subtitles, Speed and Aspect Ratio submenus with check marks, track changes, 1.5× speed and 4:3 with the OSD, loading `subs.ass`, main menu, Esc in full screen. Not verified: clicking the menu button on a touchscreen.
- [x] Settings and about (step 12): settings panel with the same design and rows as Windows (languages, subtitle mode, remember position, hardware decoding, seek and volume steps), initial language from `LANG`; subtitles raised above the bar (`set_subtitle_bottom_inset`); "Informazioni su Lanterna" panel in the same space
  - Done: hand-drawn panel as on Windows (not an `AdwPreferencesWindow`): `ui/settings.rs` and `ui/about.rs` are pure models (rows, layout, keyboard, tests; ported from `windows/src/ui`), `ui/panel.rs` draws them with the `Painter` and `ui/panel_ui.rs` connects them to controls and controller. The panel lives in the `Layer` (glass body on the right, slides 30 px and fades in 260 ms, below the title bar when present) and the bar shrinks to the remaining space (`layout::content_width`), like Windows `content_width_px`; with the panel open the controls do not hide. It opens with Ctrl+, and the menu items «Impostazioni…» and «Informazioni su Lanterna» (now enabled), even without a file; Esc, the close button or an outside click closes it (the click does nothing else), Ctrl+, closes settings and opens them from about; switching between them does not repeat the animation. Tab, arrows, Space and Enter as on Windows (focus ring only after keyboard use), the wheel scrolls the panel. Changes go through `Controller::update_settings` (applies with `Player::update_settings` and saves with the same delay as volume). About: version from `CARGO_PKG_VERSION` (0,1,0, as on Windows and Mac); the component list comes from `licenses/README.txt` and buttons from `licenses/` and `THIRD-PARTY-NOTICES.txt`, searched next to the executable (also `../share/lanterna`) and in `/usr/local/share/lanterna` and `/usr/share/lanterna`: none of this is currently installed on Linux (libmpv is provided by the distribution), so the panel displays «Licenze non disponibili» and does not show the buttons. Subtitles above the bar: `layout::subtitle_inset_px` (bar 60 + margin 16 + 8 pt space for fade progress, in physical pixels) reaches `Player::set_subtitle_bottom_inset` through `Controller::set_subtitle_inset` only when the value changes, at every fade step, on resize, in full screen and on every new file; it does not start before the first frame. Initial languages from `LANG` verified (`LANG=en_US` on a new configuration gives English and English). Verified in the VM with ydotool: Ctrl+, and menu, switch, arrow selection, segments, 10 s seek step (arrow seeks 10 s and the value remains after restart in `settings.toml`), hardware decoding saved, «Sempre» mode makes subtitles appear immediately, click on an arrow and the close button, click outside, about, subtitles above the visible bar and down when the bar is hidden (also in full screen), panel in the empty state; 3x `--measure` without regressions beyond VM noise. Not verified: hardware decoding on a real GPU, fractional-scale display, touch.
- [x] Optimized video path (step 13): libmpv draws into a framebuffer on dmabuf passed to GTK as `GdkDmabufTexture` inside `GtkGraphicsOffload`, active only with `LANTERNA_VIDEO=offload`, automatic fallback to `GtkGLArea` if unavailable; in the VM only verify that it works and falls back correctly
  - Done: `video.rs` is now a container (`VideoFrame`) with two paths behind the same interface: `video/glarea.rs` (the previous one, default) and `video/offload.rs` + `video/dmabuf.rs` with `LANTERNA_VIDEO=offload`. GBM XRGB8888 buffers (libgbm loaded at runtime) on the GTK EGL display's render node, imported as EGLImage in our own GL context created from the window surface; mpv draws into them without flipping, the GPU fence enters the dmabuf (`EGL_ANDROID_native_fence_sync` + `DMA_BUF_IOCTL_IMPORT_SYNC_FILE`, otherwise `glFinish`), at most 4 buffers and one is reused only when GTK has released all its textures and the GPU has waited for compositor reads (`DMA_BUF_IOCTL_EXPORT_SYNC_FILE` + `eglWaitSyncKHR`, otherwise `poll` for at most 20 ms); buffers are freed only on the main thread; redraws also on scale changes (verified while paused by switching to 1.25). Falls back to `GtkGLArea` with a log line if not on Wayland or if anything fails before or after the first frame (after: the renderer switches to a new `GtkGLArea`, the video track is reselected and playback continues). Works in the VM: with `GDK_DEBUG=offload` in full screen GTK puts the video in a subsurface below the window (controls remain above); not in a normal window («Clipped»: rounded corners clip it) and GTK composites the dmabuf without copying. Correct captures in a window, full screen with controls, maximized and restored; stable descriptors over 2 minutes (dmabuf steady at 6, `sync_file` rises to 12 and stops as with `GtkGLArea`); dropped frames only in the first 10 s as with `GtkGLArea`, 0 afterward; `--measure` medians of 5 (window/loaded/first frame) baseline 374/789/954 ms, new default 385/708/920, offload 384/712/916. Fallbacks tested with `LANTERNA_OFFLOAD_FAIL=gbm|import|frame` and with `GDK_BACKEND=x11`. To confirm on a real Linux PC: that it is faster (CPU/GPU and power consumption, direct scanout in full screen), non-linear modifiers (only LINEAR here), NVIDIA (explicit synchronization), fractional-scale display; then it becomes the default.
- [x] Verification (step 14): tests with simulated input (`ydotool`), captures and startup measurements, updated spec
  - Done: full pass as a new user (configuration and data moved aside, then restored), one capture per stage: empty screen, Ctrl+O with h264 file, controls bar, hover preview on the bar, dragging with seek on release, shortcuts (pause, seek, volume, mute, 1.25x speed, subtitles, audio) on `multi-audio-subs.mkv`, context menu and main menu (F10), settings changed and found after restart in `settings.toml`, about, full screen with subtitles above the bar, N/P in the samples folder, Q closes. The 4K HDR HEVC sample plays with plausible colors (SDR output, no crash); 360 appears as a flat equirectangular image (360 belongs to 6.B). Robustness tests: truncated file («Impossibile aprire il file» message and return to empty screen), nonexistent file from a second launch (message, player remains as it was), second launch with a valid file (reuses the window). Continuous playback for 10 minutes (generated 700 s h264 1080p file, default path): descriptors 52-55 without a trend, resident memory 240.5 MB at minute 0, 244.6 MB from minute 1, 246.6 MB at minute 10 (flat). With `LANTERNA_VIDEO=offload` in full screen for 3 minutes: descriptors steady at 58, memory 240.1 then 244.2 MB (flat). `cargo clippy -- -D warnings` and `cargo test` (76 tests) clean; `cargo fmt --check` reported 392 differences: applied `cargo fmt` in a separate commit. Spec and README updated with how the app is built.
  - VM reference at the end of 6.A (median of 7 runs, default path, window/loaded/first frame in ms from process start): `h264-1080p` 439/932/1076, `hevc10-hdr10-2160p` 360/835/1176, no file (window only) 392. As always in the VM: only useful for comparing versions against each other.
  - Open, found during the pass: after a file fails to play (for example `truncated.mp4` following `multi-audio-subs.mkv` in the folder) N and P no longer do anything because there is no current file; consider whether the folder list should remain usable. About displays «Licenze non disponibili» until licenses are installed (6.C). From the main menu, Up on the first item does not wrap to the last (GTK behavior, left as is).


### 6.B Linux integrations

- Same method as 6.A: one branch and one PR per step to `linux-development`, review and merge before the next step. Recreate what Windows and Mac do, using GNOME tools.
- File drag-and-drop onto the window is already done (step 10): removed from this phase.
- New interface text: in `linux/src/strings.rs`, with the same languages as Windows; Codex does the translations.
- No «sempre in primo piano» on Wayland: Picture-in-Picture explains this to the user (GNOME has Alt+Space → «Sempre in primo piano»).
- [x] Step 15: app icon (same images as Mac, in all GNOME sizes), `.desktop` file with video file MIME types (same list as the Windows installer) and a script that installs the app for the user in `~/.local`, so Lanterna appears among apps and in «Apri con».
  - Note: icon derived from the Mac icns (PNG 16-512, no source SVG); MIME types are Fedora shared-mime-info canonical types plus historical aliases; `linux/tools/install-local.sh` writes the full program path into the installed `.desktop` and has the `--uninstall` option. The app does not use D-Bus activation (`DBusActivatable`) and the `.desktop` is in English with `[it]` entries.
- [x] Step 16: MPRIS media controls with GIO D-Bus APIs (play/pause, next/previous, position, title, duration and thumbnail as on Mac) and inhibition of the screensaver and suspend during playback.
  - Note: `linux/src/mpris.rs` publishes `org.mpris.MediaPlayer2.lanterna` (play, pause, next, previous, position, volume, speed, `OpenUri`; `Stop` pauses as on Windows) and starts after the first frame, never in `--measure`; the thumbnail (at 10% of duration, as on Mac) is made by a separate core generator and kept in `~/.cache/Lanterna/mpris/`; `linux/src/inhibit.rs` inhibits screen blanking and suspend while a video is playing and only suspend for audio-only files, as mpv does.
- [x] Step 17: 360° video as on Windows (menu selection, drag to look around, Ctrl+wheel to zoom, keys), with the existing core APIs.
  - Note: the libmpv OpenGL rendering API uses the old renderer, which rejects the core's equirectangular shader (`DYNAMIC` parameters), so the host projects it as on Mac: mpv draws the flat image into an off-screen texture and `linux/src/video/sphere.rs` projects it (GLSL port of `core/shaders/equirect.glsl`) in both the GtkGLArea and offload paths. Menu, keys, dragging with inertia, Ctrl+wheel, pinch, animated reset and compass as on Windows (`linux/src/ui/look.rs`, `compass.rs`, `look360.rs`).
- [x] Step 18: Picture-in-Picture as on Windows (small borderless window that maintains aspect ratio, compact bar with Restore), without «sempre in primo piano» on Wayland and with a message explaining how to enable it in GNOME.
  - Note: PiP with the `I` key and menu item (after «360°», before «Apri file»; Settings and About disabled in PiP), exit with Restore, `I`, Esc, Enter/F11 or double-click; from full screen it exits full screen first. Window 400 px wide (minimum 240) with the video's aspect ratio (portrait videos limited to 80% of screen height), hidden header, rounded corners, 48 px bar (Restore, play/pause, Close) with the same fade; dragging on the video moves the window (in 360° it turns the view), the compass is hidden. Previous size and maximization state are saved on entry and restored unchanged on exit; PiP state is not saved (the normal window is saved on close). On Wayland neither position nor «sempre in primo piano»: on the first PiP of the session a message says «Alt+Spazio → Sempre in primo piano» (tested in the GNOME window menu, with the item checked); on X11 no always-on-top without Xlib. Aspect ratio is set on entry and on every file or menu aspect-ratio change, but is not enforced while the user resizes (GTK 4 has no aspect-ratio constraint).
- [x] Step 19: accessibility with AT-SPI (GTK accessible objects for drawn controls, same names, roles and values as Windows), tested with Orca and Accerciser.
  - Note: `linux/src/ui/a11y.rs` exposes each drawn control as a non-widget `GtkAccessible` object, child of the controls layer, with names, roles and values from `windows/src/app/uia_bridge.rs` (table in `describe`, covered by tests); Tab focus is accessible focus and Orca reads each control; position and volume sliders accept values via AT-SPI, but GTK does not provide AT-SPI actions to non-widget objects, so activation uses Space or Enter. Nothing is created until a screen reader requests children or Tab is used. Tested with an AT-SPI dump (Python `Atspi`) and the Orca log instead of Accerciser.
- [x] Step 20: phase 6.B verification in the virtual machine, HDR assessment written in the specification (what GNOME and GTK offer, what needs testing on a PC with an HDR display) and documentation updated.
  - Note: tested as a new user in the VM (Fedora 45, GNOME 51, GTK 4.24.2, mpv 0.41): installation with `install-local.sh` (app data moved aside and restored at the end), launch from overview (correct icon and name), opening with `gio open` in a single instance, media keys (play/pause) and GNOME media popover (title, thumbnail, previous/play/next), inhibition (`IsInhibited` 8 and 4 false when paused, true during playback), 360 (dragging, compass, subtitles stationary while turning), PiP (entry, Alt+Space message, «Sempre in primo piano» checked from the GNOME window menu, exit), Orca (Tab through the bar reads «Disattiva audio button», «Volume slider 100 100 percent», «Sottotitoli button», «Schermo intero button», «File precedente button», «Riproduci button», «File successivo button»; Orca stopped and `screen-reader-enabled` switch reset to false), uninstall (only app data remains in `~/.config`, `~/.local/share`, `~/.cache`, by design). No code defects to fix. Robustness: 10 minutes of playback with the accessible tree started and MPRIS connected, `playerctl metadata` responded every minute; descriptors 53-54 throughout and RSS steady at 319 MB (no trend); 20 rapid successive `playerctl open` calls (and another 60 in three rounds): only one file remains in `~/.cache/Lanterna/mpris`, descriptors 53-58 without growth; memory rises with file changes involving 4K HEVC (319 MB, then 483, 760, 843, 819 MB and levels off: probably software decoder buffers, not investigated). HDR assessment written in the specification (HDR section): currently mpv SDR tone mapping, which gives correct colors on the 4K HDR10 sample; true HDR output to be tested on a PC with an HDR display (new item in 6.C). In `cargo fmt --check` for `core/` the VM reports differences in `core/src/lib.rs` (module order), file untouched: ignored; clippy, tests (119) and `fmt` for `linux/` clean.
  - VM reference at the end of 6.B (median of 7 runs, default path, window/loaded/first frame in ms from process start): `h264-1080p` 3103/6890/8592, `hevc10-hdr10-2160p` 3442/7257/11292, no file (window only) 3028. Mac load during tests (`uptime`): 6-10 at the start, 4-6 at the end; the VM was much slower than the 6.A reference (7-8 times), so the two references are not comparable. To rule out a regression, the code from the end of 6.A was built in the VM and measured in pairs against the current code under the same load (`h264-1080p`, 4 runs each): window 2591-3255 ms versus 2771-3237 ms, first frame 6968-8045 ms versus 7157-8471 ms, meaning no measurable difference.

### 6.C Distribution

- Packaging and continuous integration are done in the virtual machine; testing on a real Linux PC and HDR testing require hardware and remain with the user.
- [x] Step 21: Flatpak package (manifest for Flathub with GNOME runtime, libmpv and FFmpeg built as modules, AppStream metadata, licenses installed and shown in About), tested in the virtual machine.
  - Note: manifest `linux/flatpak/io.github.franz_89.Lanterna.yml` on GNOME 51 (GTK 4.24, libadwaita 1.10) with rust-stable 26.08; modules built from pinned sources: libass, uchardet, FFmpeg 9.1 (LGPL, all decoders, VA-API/Vulkan, dav1d from the runtime), libplacebo, libdisplay-info, mpv 0.42 libmpv only with `-Dgpl=false` (as Flathub does for mpv and Celluloid: the runtime FFmpeg has no H.264/HEVC); app built offline from `cargo-sources.json`. Permissions: ipc, wayland, fallback-x11, dri, pulseaudio, MPRIS name, `xdg-pictures/Lanterna:create` and `host:ro` (needed for the folder playlist and subtitles next to the video). The file picker still returns a document portal path (`/run/flatpak/doc/…`), with which N/P did not work: new `linux/src/portal.rs` converts it back to the real path with `GetHostPaths` (opening from dialog, drag-and-drop, «Apri con», MPRIS). Licenses in `/app/share/lanterna/licenses/` with `README.txt` read by About. Tested in the VM: empty state, opening from the portal dialog, h264, HEVC 4K, 360, subtitles, N/P, Ctrl+S in `~/Pictures/Lanterna`, `playerctl` from the host, inhibition (true during playback, false when paused), About with list, opening notices and the licenses folder, drag-and-drop from Files, `gio open` in the same instance; software decoding (VA-API unavailable in the VM, both Flatpak and native). `--measure` (h264, 3 alternating pairs): window 1839-2232 ms native versus 2523-2718 ms Flatpak, first frame 5029-5320 versus 5012-5431 ms (plus 12125 ms on the first cold run). Missing for Flathub: screenshots, project license, and the ID `io.github.franz_89.Lanterna` points to `github.com/franz-89/lanterna`, now renamed `lanterna-player` (Flathub linter errors).
- [x] Step 22: continuous integration on GitHub Actions for x86_64 (build, clippy, tests and formatting for `linux/`, plus the Flatpak build), without touching existing workflows.
  - Note: `.github/workflows/linux.yml` (PR #80), green: build, clippy, tests and formatting in a Fedora container, Flatpak x86_64 with `flatpak-github-actions` in the Flathub GNOME 51 image; the package is not uploaded as an artifact.
- [x] Step 23: phase 6.C verification (install Flatpak from scratch in the virtual machine, full pass, documentation).
  - Note: removed the test installation and its data, single `.flatpak` package (11 MB) from `flatpak-builder --repo` and `flatpak build-bundle --runtime-repo=<Flathub>`, installed with `flatpak install --user`. Verified: GNOME search with icon, `flatpak info` and GNOME Software (name, summary, description, OARS; no screenshots, «Potenzialmente non sicuro» for `host:ro`), Files «Apri con», empty state, Ctrl+O from the portal with real path, N/P, h264, HEVC 4K, 360 with dragging, subtitles, Ctrl+S in `~/Pictures/Lanterna`, PiP, full screen, settings retained after restart (in `~/.var/app/io.github.franz_89.Lanterna/config/Lanterna/`), `playerctl` from the host, inhibition true during playback and false when paused, About with license list and folder opening, drag-and-drop from Files, `gio open` in the same instance, Orca reads controls. `flatpak uninstall` leaves no entries or icons (data remains in `~/.var/app`, removed with `--delete-data`). Alongside the native installation: same ID, so the native entry hides the Flatpak entry while present, and a file opened with Flatpak is passed to the already open native instance with the correct path. Specification and README updated (single package, CI, what is missing for Flathub). Flatpak remains installed in the VM.
- [ ] Test on a real Linux PC, by the user: optimized video path (`LANTERNA_VIDEO=offload`), native X11, hardware decoding, fractional scaling, Flatpak package.
- [ ] True HDR output (to be tested on a PC with an HDR display, see the HDR section of the specification): PQ/BT.2020 color state on dmabuf in offload (`GdkDmabufTextureBuilder::set_color_state`) and on the GtkGLArea path, mpv with `target-trc=pq`, `target-prim=bt.2020` and a 16-bit framebuffer, verify that GTK signals the surface to the compositor, choose to fall back to SDR if it does not work

### 6.D Alignment with Windows

- Requested on 2026-12-17: after Linux development is finished (6.B and the part of 6.C feasible in the virtual machine), compare `initial-development` with the Linux app and bring to Linux the features added to Windows in the meantime.
- Comparison done on 2026-12-17 against `initial-development` at 0.4.0 (80 commits after the last alignment). Complete on Windows: 3.E audio and other formats, 3.F automatic updates, 3.H window size, 3.I languages, 3.J installer, 3.L casting to TV (DLNA), plus saving the position at the end of the session. 3.N–3.R are only planned on Windows too: port them when Windows has implemented them.
- Windows only, nothing to port: Rust installer (3.J), automatic updates (3.F: Flatpak/Flathub handles them on Linux, so no settings switch), registry and Explorer file types, SMTC (Linux has MPRIS), Windows firewall rule.
- The text tables remain shared: Linux reads `windows-kit/i18n/*.toml` (same keys and text as Windows) and adds Linux-only keys from `linux/i18n/*.toml`. The `lanterna-kit` crate is not used on Linux because it depends on Direct2D and the registry.
- Update of 2026-12-18 (Windows 0.7.0): Windows has also completed 3.Q (video features), 3.R (locally generated and translated subtitles) and 3.P; only 3.N (Google Cast) is not yet done on Windows and will be brought to Linux when it is.
- [x] Step 24: merge `initial-development` into `linux-development`; core and Linux app build, core tests pass in the VM.
- [x] Step 25: interface languages (ten languages, Language setting with Automatic, immediate change, system language from `LANGUAGE`/`LC_ALL`/`LC_MESSAGES`/`LANG`; `.desktop` entries and AppStream metadata translated).
- [x] Step 26: audio and new formats (compact window with cover art, audio full screen, PiP/360°/previews/aspect ratio/screenshots disabled, Open dialog filters, new audio and video `MimeType` entries in `.desktop`, MPRIS with artist, album and cover art, audio resume only from 20 minutes).
- [x] Step 27: window size when opening a video (Half, Original, Double, Custom) with a row in settings.
- [x] Step 28: resume position saved when the session ends (shutdown, session logout, `SIGTERM`/`SIGHUP`/`SIGINT`).
- [x] Step 29: casting to TV via DLNA (button, submenu, remote control, quality, remembered TVs, SRT subtitles; system or Flatpak `ffmpeg`, VA-API or software encoding; Flatpak network permissions).
- [x] Step 30: merge Windows 0.5.0 and 3.O interface on Linux (context menu reordered with submenus as on Windows, F1 shortcuts panel generated from the key table, dark confirmation dialogs).
- [x] Step 31: common-use features 3.P on Linux (subtitle and audio delays saved per file, subtitle size and background, file and folder repeat, audio output device, clearer dialogs, recent files on the empty screen and in the menu with the setting, multiple dropped files as a playlist, settings split into groups).
- [x] Step 32: merge Windows 0.7.0 and video features 3.Q on Linux (fill screen and rotation with window fitting, A-B repeat with segment on the bar, automatic deinterlacing, shuffle and playlist panel)
- [x] Step 33: locally generated and translated subtitles 3.R on Linux (whisper.cpp engine for Linux, generation ahead of playback, additional track, progress, cancellation, translation, settings)
- [x] Step 34: alignment with Windows after 0.7.0: Insta360 (.insv) files with both lenses stitched in 360 view, fallback to LRV preview, warnings, thumbnails, playlist
- [x] Step 34b: Windows Insta360 follow-ups (icons in warnings, unusable lens, horizon leveling, orientation sphere)
- [x] Step 34c: Windows generated-subtitle follow-ups (audio track changed, language per cache entry)
- [x] Step 34d: Windows DJI Osmo 360 lens calibration on Linux too
- [x] Step 34e: Windows continuous horizon leveling on Linux too
- [x] Step 35: final 6.D verification in the VM: Flatpak from scratch, full on-screen pass with new features (including live language switching), tests, clippy, formatting, documentation.
- [x] Step 36: merge initial-development (automatic translation, Hy-MT3, core fixes)
- [x] Step 37: automatic subtitle translation (3.U) on Linux
- [x] Step 38: local-only translation with Hy-MT3, model selection based on hardware, removal of online services (3.V) on Linux
- [x] Step 39: automatic Linux release (Flatpak x86_64 and aarch64 attached to the release created by the merge to main)
- [x] Step 40: final verification and PR to initial-development

### 6.F Signed Flatpak repository

- Requested on 2026-12-19. Flathub was ruled out for now: its policy forbids AI-generated or AI-assisted manifests and AI-written submission PRs, requires disclosure of AI-generated app code, and generally rejects very young projects. Revisit when the project has a longer history, with a manifest written by the owner.
- Decisions: app ID aligned with the repository, `io.github.franz_89.lanterna-player` (Flathub rule: the last component is the repository name). No Linux release was ever published with the old ID, so no migration is needed. Flatpak branch `stable`.
- Repository at `https://lanternaplayer.com/flatpak/repo`, deployed with the site by `pages.yml` and rebuilt from the Flatpak bundles of the latest published release whenever a release is published (the `release: published` event fires when `sign-release.ps1` publishes the draft). Users add it with `lanterna-player.flatpakref`; release bundles carry `--repo-url` and the public key, so a bundle install also updates from the repository.
- Signing key: dedicated GPG key `68E0187644BFA42C06520C93B92B0CDA0C43446C` (RSA 4096, no expiry) without passphrase, private key only in the `FLATPAK_GPG_PRIVATE_KEY` secret (plus the owner's backup), public key committed as `linux/flatpak/lanterna-repo.gpg`. Unlike the Windows certificate, it signs unattended in CI.
- [x] Rename the app ID to `io.github.franz_89.lanterna-player` everywhere (files, code, docs, workflows) and build the Flatpak on branch `stable`
- [x] Create the signing key, store the secret in GitHub, commit the public key, give the owner the private key backup
- [x] Sign the release bundles in the release workflow (`build-sign`, `build-bundle --gpg-sign --repo-url --gpg-keys --runtime-repo`)
- [x] `linux/flatpak/build-repo.sh`: import the bundles into a signed repository with AppStream data, write `.flatpakrepo` and `.flatpakref`
- [x] `pages.yml`: build the repository into the site on release publication, dry run from branches (no deploy) with bundles from a release-workflow run, verify the GPG signature by installing from the built repository
- [x] Install instructions in the README and in the release notes (the site has no Linux section yet: add one with the first release that includes Linux)
- [x] Verification: release-workflow dry run on the branch, then `pages.yml` dry run with its bundles; commit and PR
  - Note: release dry run 50505074776, both Flatpak jobs green with signed commits and bundles (build-macos failed on `ShaderSourceTests` GLSL validation, unrelated). Pages dry run 50508405775: repository 64 MB, x86_64 and aarch64 verify with the key, a wrong key is rejected, `flatpak install --no-deps` from the repository succeeds. Not yet exercised: the real deploy and its `check` job, which run on the first published release with Linux bundles.
  - Note (2026-12-20): first real run with v0.8.0. The deploy was first rejected because the `github-pages` environment allowed only the `initial-development` branch, while `release: published` runs on the tag; added deployment rules for tags `v*` and for `main` (its push deploy on 2026-12-19 had been rejected the same way), rerun green (build, deploy, `check`), `https://lanternaplayer.com/flatpak/` serves the repository and the `.flatpakref`.

### 6.G Fourth alignment with Windows (after 0.8.1)

- Same request, rules and order as 4.G, for the Linux app; built and tested in the Fedora VM, or in a Fedora container with Xvfb while the VM cannot be reached. Every step drives the running app: the gear crashed on its first click with all unit tests green.
- [x] Step 51: control bar and icons as on Windows (3.AA)
- [x] Step 52: gear panel (Speed, Subtitles, Audio, Chapters)
- [x] Step 53: subtitles (3.W): Appearance and Delay submenus, second subtitle, sync with audio
- [x] Step 54: series (3.V): skip button, next episode, sleep timer, settings, playlist labels
- [x] Step 55: series: "Mark the intro" and search in the other episodes
- [x] Step 56: addresses, passthrough, statistics panel (3.X)
- [x] Step 57: phone remote control (3.Y)
- [x] Step 58: small gaps: Insta360 full-resolution prompt
- [x] Step 59: final verification: tests, Flatpak build, on-screen walkthrough in the VM, spec and user checks

### 6.E Waiting for the user

- Everything that requires permission or action from the user (hardware, accounts, decisions) ends up here, so it is tracked and can be resumed later.
- Reviewed on 2026-12-20 with the user: items already done or no longer relevant were removed (rustfmt on the whole workspace in CI, Windows cast near the end of the file, PR #116 and #117 merged, Codex limit, UTM screen consent, shared `coord.rs` in the core, LRV preview kept as the same entry).
- [x] Windows (3.H): initial window for anamorphic videos: the core reports the display size (width scaled by `demux-par`), verified with real 720x576 PAR 64/45 MP4 and MKV samples (1024x576) and a rotated one
- [x] Long on-screen notices wrap onto up to 3 lines (ellipsis only after that), the panel grows downward and the casting status pill moves down with it, on Windows and Linux; checked on screen on Windows in German and Russian
- [ ] Tests on a real Linux PC and HDR output: see the last two items in 6.C. Also: fractional scaling 125/150% («Originale» is resampled by the GtkGLArea 2x buffer, pixel-exact only on the offload path), video smoothness, graphics card output and mouse dragging
- [ ] Test Linux casting (DLNA) on a real TV: VA-API/NVENC conversion not tested; on distributions with a closed firewall UDP 1900 and the app's HTTP port must be open (docs/linux-app-spec.md)
- [ ] Linux generated subtitles and translation on real hardware: system keyring (libsecret), Whisper on GPU (Vulkan) with the automatic CPU retry, x86_64 downloads, llama-server
- [ ] Insta360/DJI with real camera files: motion data for horizon leveling and a real `.osv`
- [x] macOS: long notices wrap onto up to 3 lines like Windows and Linux
- Decision (2026-12-20): Flatpak keeps LGPL FFmpeg without x264; casting with conversion needs VA-API there. Native builds use the system ffmpeg.
- Decision (2026-12-20): Linux panels stay drawn (no rewrite with GTK widgets): keyboard and Orca work, only the AT-SPI «click» action is missing (docs/agent/features/accessibility.md).
- Windows Whisper runtime stays on `whisper-runtime-2`: runtime 3 and 4 contain the same whisper.cpp v1.9.6 build for Windows (rebuilt, different hashes, no functional change).
- `linux/flatpak/cargo-sources.json` was regenerated with a local script equivalent to flatpak-cargo-generator; use the official generator next time the dependencies change.
- The Flatpak build in CI takes about 14 minutes longer because it builds shaderc (glslc) for whisper with Vulkan.
- The `width`/`height` fallback in `core/src/engine/player/events.rs` (demuxer without a size) still ignores the pixel aspect ratio.

## Phase 7 — Image viewer

- Request from 2026-12-19 (it was section 3.AB). On 2026-12-20 the user asked to make it a phase of its own, before the mobile apps (phases 8 and 9), covering every format a user can have: GIF and other animations, 360° photos, iPhone Live Photos and other motion photos.
- Goal: open images of any format with the same speed and care as videos.
- Today no image format can be opened. The lists in `core/src/media/formats.rs`, the "Apri" filters, the installer, `Info.plist` and the Linux `.desktop` file contain only video and audio. Images appear only as cover art and thumbnails.
- Approach: images open in the same window and go through mpv (`image-display-duration=inf`), so zoom, rotation, the 360° shader (3.D), HDR and fullscreen reuse what already exists. Lanterna's own code handles what mpv does not: metadata (EXIF, XMP, MPF), containers (motion photos), and the extra libraries chosen in 7.0. Possible libraries: resvg for SVG, libjxl if the bundled libmpv lacks it, LibRaw or the system decoders for RAW, and libultrahdr for gain maps. Licenses must be compatible with distribution (as with libmpv). The system decoder is used where it is better: WIC on Windows, ImageIO on macOS, glycin or gdk-pixbuf on Linux.
- Format research from 2026-12-20 (web searches plus background knowledge): every claim about FFmpeg and libmpv must be confirmed in 7.0 against the bundled build (`decoder-list`, `demuxer-lavf-list`, as in 3.E).
  - Common, through libmpv:
    - jpg, jpeg, jpe, jfif
    - png and apng, gif, webp (static and animated)
    - bmp, dib
    - tif, tiff (first page only)
    - ico, cur
    - avif (static and animated)
    - heic, heif, hif (iPhone photos; 48 MP grids to be verified)
  - Less common, through libmpv:
    - tga, qoi
    - pbm, pgm, ppm, pnm, pam, pfm
    - exr, hdr (HDR images)
    - dds (game textures)
    - psd (merged image only)
    - jp2, j2k
    - pcx, sgi, rgb, ras, xbm, xpm
  - With extra code:
    - svg, svgz: resvg, re-rendered when zooming.
    - jxl: libjxl if libmpv does not read it.
  - Camera RAW: embedded preview first (immediate), then full development. Either LibRaw, or the system decoder (Windows Raw Image Extension, ImageIO, glycin), decided in 7.0. Extensions:
    - Canon: cr2, cr3, crw
    - Nikon: nef, nrw
    - Sony: arw, srf, sr2
    - Fujifilm: raf
    - Olympus / OM System: orf
    - Panasonic: rw2, raw
    - Pentax: pef, ptx
    - Leica: rwl
    - Samsung: srw
    - Hasselblad: 3fr, fff
    - Phase One: iiq
    - Sigma: x3f
    - Kodak: kdc, dcr
    - Minolta: mrw
    - Epson: erf
    - Mamiya: mef, mos
    - GoPro: gpr (DNG with VC-5 compression)
    - DNG (Adobe, DJI, Apple ProRAW, Samsung Expert RAW, Insta360, Ricoh): dng
  - Windows only, through WIC: JPEG XR (jxr, hdp, wdp: Windows and Xbox HDR screenshots). Whether to include emf and wmf (GDI+) is decided in 7.0.
  - Stereo and depth (mpo, jps, Apple spatial photos as HEIC with two images, depth maps): only the main image is shown; stereo viewing is out for now.
  - Excluded, with the reason:
    - wbmp, mng: obsolete.
    - ktx, ktx2: game textures.
    - dcm: medical.
    - fits: astronomy.
    - xcf, psb: editing projects. kra and ora are optional, through the merged PNG inside them.
    - eps, pdf, ai: they need Ghostscript or poppler.
    - heics: HEIF sequences, rare.
    - icns: Mac icons; decide whether to read them only on the Mac through ImageIO.
    - Cubemaps and little planet: not file formats.
    - Microsoft Living Images: discontinued.
  - A file that cannot be read shows a clear message, not a generic error.
- Animated images (GIF, APNG, animated WebP, animated AVIF, animated JXL):
  - Playback loops, using the loop count stored in the file, with play/pause and frame by frame.
  - Seek bar only on long animations (threshold set in 7.0). No resume, no audio controls.
  - Detection by content, because the extension is the same as for still images: the `acTL` chunk for APNG, the `avis` brand for AVIF, the animation flag for WebP and JXL.
- 360° photos and panoramas. Same dragging, zoom, orientation sphere and keys as 3.D. Today detection reads only MP4 and MKV containers and Insta360 names (`core/src/video360/projection/detection.rs`, `applies_to`), so a JPEG XMP reader is needed. Sources:
  - Google Photo Sphere XMP (`GPano:ProjectionType="equirectangular"`, in phones, Ricoh Theta and others). This includes partial panoramas: the `CroppedArea*`, `FullPano*` and `PoseHeading/Pitch/RollDegrees` fields place the image inside the sphere, and the rest is left dark.
  - Insta360 `.insp`: two lenses stitched as for `.insv` (3.S). The internal structure is to be verified (probably a JPEG with an Insta360 trailer).
  - DJI Osmo 360 photos: 2:1 JPEG, 15520×7760 according to DJI. GPano metadata is to be verified, and so is the format of the Osmo 360 II RAW.
  - GoPro MAX photos: `.jpg`, and `.gpr` for RAW. The projection is to be verified.
  - Samsung Gear 360: JPEG with two fisheye images (to be verified).
  - Insta360 and Ricoh DNG RAW files.
  - Manual 360° activation for 2:1 images without metadata, as for videos.
  - Cylindrical or very wide phone panoramas: flat view with horizontal panning (decided in 7.0).
- Motion photos and Live Photos (moved here from 3.T):
  - Apple Live Photo: a HEIC or JPG plus a MOV with the same name. Confirmed by the content identifier: Apple MakerNote in the photo, `com.apple.quicktime.content.identifier` in the MOV.
  - Google Motion Photo (`MVIMG_*.jpg`, `*.MP.jpg`): the MP4 comes after the JPEG, signalled by `GCamera:MotionPhoto` and `Container:Directory` (the video is the last `Item:Length` bytes). Older files use `GCamera:MicroVideoOffset`. Recent Pixel phones also write HEIC motion photos (to be verified). Xiaomi, OnePlus and Oppo follow the Google layout (to be verified per brand); Huawei uses its own (to be verified).
  - Samsung Motion Photo: the MP4 comes after the end of the JPEG, with the SEFT trailer `MotionPhoto_Data`. Recent models also write Google XMP (to be verified).
  - On screen: the photo opens as an image with a motion badge. A button and a key play the motion (once, or in a loop), then return to the photo. Sound behavior is decided in 7.0.
  - mpv plays the video part from a temporary file or a memory source (decided in 7.0).
  - In the folder, the `.MOV` of a Live Photo stays behind its photo (setting).
- HDR photos:
  - Ultra HDR JPEG (Android 14+: MPF plus `hdrgm` XMP), ISO 21496-1 gain maps, and the Apple HEIC gain map (`urn:com:apple:photo:2020:aux:hdrgainmap`).
  - AVIF and JXL in PQ or HLG.
  - On an HDR screen the gain map is applied (libultrahdr or our own shader, decided in 7.0). Without HDR the SDR image is shown.
  - Never apply tone mapping twice.
- Image mode in the window:
  - Window size from the image (3.H rules), fitted to the screen.
  - Bar with the 3.AA structure: previous and next image in the folder, zoom (fit and 100%), rotate, slideshow, information, fullscreen. No time and no volume. It hides as on videos.
  - Keys:
    - Left and right arrows (and P/N): previous and next image.
    - Z: switch between fit and 100%.
    - Space: start and stop the slideshow.
    - Zoom: Ctrl+wheel and Ctrl+plus/minus, as in 3.D.
    - Whether the plain wheel zooms (there is no volume with images) is decided in 7.0.
    - R today resets the 360° view: check for conflicts with rotation.
  - Folder playlist: the images in the folder, by name. Whether a camera folder with photos and videos is browsed as one list is decided in 7.0 (proposal: yes, like the phone gallery).
  - Slideshow: Playback ▸ Slideshow, interval in settings, an on-screen message when it starts and stops.
  - Information panel, opened from the menu and with a key: dimensions, format, file size, date taken, camera and lens, GPS present (from EXIF), and the kind (360°, motion, HDR, RAW). EXIF orientation is always applied.
  - Disabled in image mode, as for audio in 3.E: audio and subtitle tracks, speed, A-B repeat, delays, saved position, generated subtitles. Casting photos (DLNA supports them) stays out for now.
- Core: one `MediaKind::Image` for still and animated images (animation is a detail of the loaded file, not a kind), `IMAGE_EXTENSIONS`, `kind_of_path`, detection by content, metadata, 360° photos and motion photos, image thumbnails (playlist). Layout and rules in "Code structure" below.
- Integration: "Apri" filter Images, drag and drop, a third ProgID `Lanterna.ImageFile` in the installer, and "Apri con" for images. Lanterna is not proposed as the default image viewer unless the user decides so: a question to settle before the installer step.
- Performance:
  - A 24 MP JPEG on screen in a time set in 7.0 (target around 150 ms). The 48 MP iPhone HEIC and a RAW file are also measured.
  - Very large images (panoramas beyond the 16384 px GPU texture limit) are shown scaled down, not refused.
  - Memory is measured; video startup stays unchanged.
- Mobile apps: phases 8 and 9 bring image mode over in their alignment with the desktop apps.

### Code structure (decided 2026-12-21)

- Principle: image code lives in its own folders, next to video code, not inside it. Only what both need is shared: the mpv player and its window, the media lists, the playlist, window geometry, the 360° projection and view, thumbnails, the bar and panel scaffolding. Image-only logic never goes into engine, video360 or audio_mode files; video-only logic never goes into image files.
- State found on 2026-12-21 (exploration of core and the three apps):
  - The kind is decided in core (`media_kind_from_tracks`), but each app turns it into a boolean (`win.audio` on Windows, `audio_mode::is_audio()` on Linux, `ControlsController.isAudio` on macOS) and checks it in 15 to 25 places per app: bar, menus, gear panel, keys, auto-hide, window size, thumbnails, speech, series, remote, media session.
  - Several checks use "not audio" to mean "video" (Windows `series.rs`, `phone_remote.rs`; Linux `remote.rs`, `series.rs`): with a third kind they would wrongly include images.
  - The macOS menu repeats the rules of `core/src/media/commands.rs` in Swift (`menus/MenuRules.swift`) instead of calling core.
  - Thumbnails and the Linux early compact window still decide by extension (`controls/thumb.rs` on Windows and Linux, `SeekPreview.swift`, `linux/src/main.rs`).
  - ∴ Adding images as one more boolean would multiply these checks. Phase 7.A first replaces them with one capability set from core, with no visible change, and only then image code arrives.
- Shared, in core (extended, not copied):
  - `core/src/media/formats.rs`: `MediaKind::Image`, `IMAGE_EXTENSIONS`, `is_image_file`. Still the single source for pickers, drops, playlists, installer, `Info.plist` and `.desktop` tests.
  - `core/src/media/profile.rs` (new): `MediaProfile`, the one table that says what each kind of loaded file allows. Every app gate reads a named field (`profile.pip`, `profile.seek_preview`…), never the kind. The apps' audio flag stays, but only means "this window has the compact audio layout".
  - `core/src/media/commands.rs`: `CommandContext` takes the profile instead of `audio_file: bool`; the macOS menu calls it through UniFFI.
  - `core/src/engine/player/`: loading stays generic. For an image it asks `image::playback` for the per-file mpv options and `image::prepare` for the path mpv must open. `view.rs` gains `set_image_view`, beside the 360° `zoom_view`.
  - `core/src/library/playlist.rs`: one `same_group(opened, candidate)` rule instead of the "same kind" comparison.
  - `core/src/media/thumbnails.rs`: one more request type for images (no 5 s bucket), same headless mpv and cache.
  - `core/src/video360/`: a photo is one more detection source (`projection/xmp.rs`); the view, shader and look maths are untouched.
- Image only, in core: `core/src/image.rs` + `core/src/image/`:
  - `format.rs`: `ImageFormat`, `format_of_path`, `route(ImageFormat) -> DecodeRoute` (`Mpv`, `Svg`, `Raw`, `External`). The one table of "who decodes what".
  - `sniff.rs`: content checks (real format behind the extension, animation flag, frame and loop count).
  - `prepare.rs`: original path for `Mpv`, otherwise a converted lossless file in the cache (`convert/` folder: `svg.rs`, `raw.rs`), or a platform decoder through the `ExternalDecoder` trait (`external.rs`).
  - `playback.rs`: per-file mpv options, as listed in 7.0.
  - `view.rs`: fit, 100%, zoom at the pointer, pan, rotation → mpv `video-zoom`, `video-pan-x/y`, `video-rotate`. Pure maths, tested in core.
  - `slideshow.rs`: pure timer state (interval, pause on interaction, end of list).
  - `meta/` (`exif.rs`, `xmp.rs`, `mpf.rs`, `seft.rs`), `info.rs` (rows of the information panel), `motion/` (motion photos and Live Photos), `hdr/` (gain maps).
- Image only, in the apps (platform glue only, mirror of `audio_mode`):
  - Windows `windows/src/image_mode.rs` + `image_mode/`, `windows/src/panels/image_info/`.
  - macOS `macos/Sources/Lanterna/image_mode/`, `macos/Sources/Lanterna/panels/image_info/`, UniFFI in `macos/ffi/src/image.rs`.
  - Linux `linux/src/image_mode.rs` + `image_mode/`, `linux/src/panels/image_info/`.
  - Each holds: enter and leave image mode, pointer and wheel → core `ImageView`, the slideshow timer, the panel drawing. No format, metadata or zoom rule lives in the apps.
- Shared in the apps: the bar gets `BarMode::Image` (one more layout row set, same drawing code); each shortcut table gets a `KeyScope` column (`Any`, `Timed`, `Image`, from core) instead of `if audio` inside the command handlers.
- Cards: `features/media-formats` also covers `core/src/media/profile.rs`. New `features/image-formats` (core `image/` except `view`, `slideshow`, `info`, `motion`, `hdr`), `features/image-mode` (`image/view.rs`, `image/slideshow.rs`, `image/info.rs` and the three apps' `image_mode/` and `panels/image_info/`), `features/image-motion-hdr` (`image/motion/`, `image/hdr/`). Split further if a card exceeds 150 lines. Update `features/audio-mode` (profile instead of booleans), `features/video-360` (photo source), `features/thumbnails`, `features/playlist`, `domain/parity-matrix`, `domain/glossary`, `domain/lifecycles`.
- Interfaces (names fixed here, so the platform steps agree):
  - `pub enum MediaKind { Video, Audio, Image }`.
  - `pub struct MediaProfile`, from 7.A: `subtitles, seek_preview, screenshot, pip, frame_step, click_to_pause, aspect, fill_screen, rotate, view360, speech, series, auto_hide: bool`. From 7.B, when images need them: `play_pause, timeline, volume, audio_tracks, speed, ab_loop, resume, recent, cast, zoom_pan, slideshow: bool, key_scope: KeyScope`. A field exists only when some kind differs on it.
  - `MediaProfile::for_kind(kind: MediaKind)`, `MediaProfile::for_info(info: &MediaInfo)` (after load: animation, duration, projection), `MediaProfile::default()` (empty window: nothing ruled out by kind).
  - `pub enum KeyScope { Any, Timed, Image }`.
  - `MediaInfo.image: Option<ImageDetails>`; `pub struct ImageDetails { format: ImageFormat, animated: bool, frame_count: Option<u32>, loop_count: Option<u32>, converted: bool }`, later `meta: ImageMeta`, `motion: Option<MotionSource>`, `hdr: Option<HdrKind>`.
  - `pub struct ImageView { zoom: Zoom /* Fit | Actual | Scale(f64) */, pan: (f64, f64), rotation: u16 }` with `zoom_at(&mut self, factor: f64, cursor: (f64, f64), image: (u32, u32), viewport: (u32, u32))`, `pan_by(&mut self, dx: f64, dy: f64, image, viewport)`, `props(&self, image, viewport) -> ImageViewProps { video_zoom, pan_x, pan_y, rotate }`.
  - `pub trait ExternalDecoder: Send + Sync { fn formats(&self) -> &[ImageFormat]; fn decode(&self, src: &Path, dst_png: &Path) -> Result<(), LanternaError>; }`, registered once by the app on the player.
- Global rules for every step:
  - Video and audio behave exactly as before: same tests green, same startup time (3.Q measurement).
  - No new boolean "is image" in the apps: a gate that is missing becomes a `MediaProfile` field.
  - Platform parity: every image feature lands on Windows, macOS and Linux; a difference needs a reason in `domain/parity-matrix`.
  - Libraries must keep the LGPL distribution (as libmpv); license and size noted in 7.0.
  - Every step updates its cards and runs `python3 tools/agent_docs.py stamp <ids>`, `index`, `check --uncovered core windows macos linux shared libmpv site video tools .github`.
  - Interface text goes through `shared/i18n` and is translated by Codex.
- Failure modes no single step covers, each with its test in the step that owns the code:
  - A file whose extension lies (PNG named `.jpg`, JPEG named `.png`, video named `.gif`): content decides (7.B `sniff` tests).
  - Damaged or truncated image: a clear message, the window stays usable and next/previous still work (7.B and each platform step).
  - Huge image (beyond the 16384 px texture limit, 200 MP panorama): shown scaled down, memory bounded (7.B probe and 7.D/E/F checks).
  - Image → video → audio → image in the same window: each mode restores its frame, bar and gates (each platform step, a test that loads the three kinds in a row).
  - EXIF orientation applied exactly once, also after manual rotation and after a 360° switch (7.B and 7.C tests).

### 7.0 Study and decisions

- [x] Synthetic samples, one per format the PC could produce (57 files, probe scripts outside the repo)
- [x] What the bundled libmpv reads, measured on the Windows build (FFmpeg 9.1, mpv 0.42.0; the other two platforms build the same versions without decoder limits)
- [x] Extra libraries, with license
- [x] Decisions (below); the proposals were confirmed by the user on 2026-12-21
- [ ] Real samples in `C:\WebDev\campioni-immagini` with `SOURCES.md`: 48 MP iPhone HEIC, Live Photo, Google and Samsung motion photos, Ultra HDR, RAW from several brands, 360° photos, JPEG XR
  - 15 HEIC photos from phones and one camera (iPhone 8 to 13 Pro, Samsung, Nokia, Sony) are in `telefoni`: size, turn and colours right on Windows in the window, in the screenshot and in the saved copy. Still missing: a 48 MP iPhone HEIC and the motion photos.
- Measured on the bundled build:
  - Opens: jpg, png (8 and 16 bit), apng, gif, webp (still and animated), avif (still and animated), bmp, tiff (first page), ico, tga, qoi, pbm, pgm, ppm, pam, pfm, exr, hdr, dds, psd, jp2, pcx, sgi, ras, xbm, plus jls, dpx, xwd.
  - Does not open: jxl and svg (no decoder), cur (not recognized), wbmp. xpm: one hand-written sample failed, to be repeated.
  - HEIC: 12 MP phone photos on screen in 0.3 to 0.9 s; mpv joins the tiles. Not measured: jxr (no sample).
  - The content decides the format, not the extension, except tga and pam.
  - `track-list` has `image`, `demux-w`, `demux-h` already at the preload hook. Stills and one-frame GIFs have `image` = yes, animations no. Animated AVIF has two video tracks: only the selected one tells. TGA has no size before decoding.
  - Stills report duration 0 (tga 1 s).
  - EXIF orientation: mpv applies all eight values, for jpg, png and webp, mirrored ones included. It shows in `video-params/rotate`, only after the first frame; `video-rotate` adds to it. On `gpu-next` the mirror is made last, on the visible part: wrong when zoomed, in captures and in the editor. Core therefore flips the rows itself, HEIC and AVIF included. For a HEIC or AVIF in tiles mpv loses both the file's turn and `video-rotate`: core turns it with a filter. Checked with generated files, not with a real iPhone photo.
  - 6000x4000 JPEG: 0.27 s and 85 MB. 20000x10000 JPEG: 0.52 s and 315 MB.
- mpv options per file:
  - Still: `image-display-duration=inf`, `keep-open=no`. A healthy still stays on screen, a broken one ends with an error (with `keep-open=yes` the failure is silent). A truncated JPEG shows what it has.
  - Animation: `keep-open=yes`. `loop-file=inf` must not be used on short APNG and animated WebP: it becomes a busy loop with thousands of restarts per second.
  - GIF, APNG, animated WebP: `demuxer-lavf-o=ignore_loop=0`, `loop-file=no`. The loop count of GIF and WebP is honoured; APNG always loops. Time and duration grow over the loops, so there is no seek bar.
  - Animated AVIF: `loop-file=inf`.
  - Animations of 10 s or more: `loop-file=inf` with `cache=yes`, `demuxer-seekable-cache=yes`, `force-seekable=yes`, so that the seek bar has a true duration.
  - These options are needed before the file opens, so core tells the animation from the content first.
  - ICO: the largest track, chosen by `demux-w` in the preload hook (`file-local-options/vid`).
- Decoder per format: mpv for everything it reads. In core: SVG with resvg (Apache-2.0 or MIT), JPEG XL with the `jxl` crate of the libjxl project (BSD-3, pure Rust, so libmpv is not rebuilt), CUR by reading it as ICO, RAW preview with rawler (LGPL-2.1). Full RAW development: LibRaw (LGPL-2.1 or CDDL) to be compared with rawler in 7.G. JPEG XR: WIC, Windows only.
- Metadata: one Rust reader for EXIF (nom-exif, MIT, covers jpg, png, webp, heic, avif, tiff and several RAW formats) checked in 7.H; XMP read by our own code.
- HDR gain maps: neither mpv 0.42 nor libplacebo applies them. The SDR image is shown first; libultrahdr or the FFmpeg `gainmap` filter in 7.K.
- Plain wheel on images: zoom.
- Mixed folders: opening a photo lists photos and videos of the folder; opening a video keeps the video-only list.
- Seek bar for animations: from 10 s.
- Images are not added to the recent files ("Continue watching").
- Decided in their own step: motion playback sound and source (7.J), wide panoramas (7.I), default app (7.L).

### 7.A Shared foundation: one capability set instead of audio booleans (no visible change)

- [x] Core `core/src/media/profile.rs`: `MediaProfile` for Video and Audio, `for_kind`, `for_info`, `Default`, with tests
- [x] Core `commands.rs`: `CommandContext.profile` instead of `audio_file`, one capability per menu entry instead of `video` and `flat_video`
- [x] UniFFI: `MediaProfile`, `CommandContext`, `CommandCapabilities`, `media_profile`, `default_media_profile`, `command_capabilities`, with tests
- [x] Windows: `App.profile`; every gate about what the file allows reads it, `win.audio` stays for the compact layout only
- [x] Linux: `State.profile`, same split
- [x] macOS: `ControlsController.profile`, same split; `MenuRules.swift` and `MenuModel.swift` ask core instead of repeating the rules
- [x] Cards `media-formats`, `audio-mode`, `menus`, `uniffi-bridge`
- [x] CI green on the three platforms, merged

### 7.B Core: image kind, formats read by mpv, loading

- [x] `MediaKind::Image`, `IMAGE_EXTENSIONS`, `is_image_file`, with tests
- [x] `core/src/image/`: `format.rs`, `sniff.rs` (format, animation, frames, loops, length of one pass from the content), `orientation.rs`, `playback.rs` (mpv options per file), with tests
- [x] Kind at load from the content and the `image` field of the tracks; `MediaInfo.image`; largest size of an ICO
- [x] Images leave no trace: no resume, no recent entry, no per-file preferences; the user's speed returns with the next video
- [x] `MediaProfile` row for images; play, click, frame step for animations, timeline from 10 s
- [x] Playlist `same_group`; images of an audio selection left out
- [x] Integration tests on real files (`core/tests/integration/image.rs`), image decoders in the decoder list test
- [x] UniFFI: `MediaKind::Image`, `ImageFormat`, `ImageDetails`, `image_extensions`, `media_profile(kind, duration, image)`
- [x] Card `features/image-formats`; `media-formats`, `playlist`, `resume-recent`, `media-session`, `playback-engine`
- [x] CI green on the three platforms, merged
- No image thumbnails: the playlist panel shows names only and images are not in the recent list, so nothing would use them.
- `route` and `DecodeRoute` come with the first converted format (7.G).

### 7.C Core: image view and slideshow

- [x] `image/view.rs`: fit without enlarging, actual size, zoom at the cursor, pan kept inside the edges, values for mpv; tests
- [x] `Player::zoom_image`, `pan_image`, `toggle_image_actual_size`, `reset_image_view`, `image_view`: core reads the viewport from mpv, resets on every load, does nothing in the 360 view
- [x] EXIF orientation counted once; a crop or aspect chosen for a video does not reach images
- [x] `image/slideshow.rs`, `Player::set_slideshow`, `PlaybackState.slideshow`, setting `slideshow_interval_secs`; core steps by itself, videos in the list play to their end
- [x] UniFFI: `ImagePoint`, `ImageViewState`, the commands and the setting
- [x] Card `features/image-formats` covers this part too
- [x] CI green on the three platforms, merged

### 7.D Windows image mode

- [x] `windows/src/image_mode.rs` + `image_mode/`: enter and leave on load and close; window size from the picture when it is opened, kept from image to image and on rotation
- [x] `BarMode::Image`: previous, next, zoom, rotate, slideshow, settings, fullscreen; play and pause only for animations; seek bar only from 10 s. The information button comes with its panel (7.H)
- [x] `KeyScope` (`Any`, `Timed`, `Image`) in core and as a column of the shortcut table
- [x] Pointer and keys: drag to pan, wheel at the pointer, arrows, Space, Z, plus and minus, R; topic "Images" in the shortcuts panel
- [x] Slideshow through `Player::set_slideshow`, messages, interval in the settings
- [x] Menu, gear panel, filter "Images" in the open dialog, accessibility names, phone remote, media keys
- [x] `keep_awake` in core: a still photo lets the screen turn off, a slideshow does not
- [x] Strings translated in the ten languages
- [x] Checked in the real app: 21 formats, orientations, animations, broken files, 24 MP (0.8 s to the picture) and 200 MP, zoom, pan, rotation, slideshow with a video in the folder, image → video → audio → image, 0% CPU on a still
- [x] CI green on the three platforms, merged
- Not checked: Ctrl and Shift shortcuts with real keys, a touchpad, a screen reader.

### 7.E macOS image mode

- [x] `image_mode/` and `BarMode.image` with the same layout, pointer, keys, slideshow, open panel types from `image_extensions`, accessibility
- [x] `swift test`, CI green, merged
- [x] On the Mac, the same checks as 7.D
  - Checked on the Mac: large, small, portrait and EXIF-rotated JPEG, HEIC, long GIF, JPEG XL, SVG, SVGZ and CUR; zoom, pan, rotation, slideshow, audio → photo. Missing: the other formats, broken files, CPU use on a still, pinch and wheel by hand.

### 7.F Linux image mode

- [x] `image_mode/` and `BarMode::Image` with the same layout, pointer, keys, slideshow, open filter, accessibility; both render paths (GtkGLArea and dmabuf)
- [x] Tests of the Linux app, CI green, merged
- [x] The same checks as 7.D in the VM
- [ ] The same on a real PC, by the user
  - Checked in a container with software graphics: zoom at the pointer, pan, rotation, EXIF, slideshow, GIF, broken PNG, JPEG XL, SVG and CUR, image → video → audio → image. Missing: Wayland, a real graphics card, the other formats. Thin line grids on zoomed pictures appear there with plain mpv too.

### 7.G Formats outside libmpv

- [x] `image/prepare.rs`: converted file in the cache, keyed by path, size and modification time, pruned with the thumbnail cache rules (move the shared key and pruning code from `media/thumbnails/cache.rs` to `common/` rather than copying it); `MediaInfo.image.converted`
- [x] JPEG XL with the `jxl` crate (`convert/jxl.rs`), still and animated, 16 bit kept; CUR through the ICO reader; tests
- [x] SVG and SVGZ with resvg (`convert/svg.rs`), rendered with the long side at 4096 pixels; references outside the file refused; tests
- [x] Picture replaced by a better one while it is shown, zoom and pan kept (`refine.rs`); SVG drawn again when the zoom passes its pixels
- [x] Slideshow: the next picture is converted on a worker thread before its turn, not on the event thread
- [x] RAW with rawler (`convert/raw/`): the largest embedded JPEG is shown when its long side is at least 60% of the sensor's; else it is shown first and the developed picture, with its tones matched to it, takes its place; tests on the brand samples
  - 11 files: first picture in at most 0.1 s, developed in at most 1.3 s (release build), tones like the camera's. The colour step is ours: rawler's makes bright saturated colours pale
- [x] JPEG XR through WIC, in core (`convert/wic.rs`), HDR screenshots included; Windows only (reason in `domain/parity-matrix`). No `ExternalDecoder` trait: no other platform decoder is needed, so it would have one user
- [x] Extensions of JPEG XL, SVG, CUR and RAW in `IMAGE_EXTENSIONS`
- [x] Extensions of JPEG XR
- [ ] Verification on the three platforms

### 7.H Metadata and information panel

- [x] `image/meta/`: EXIF (camera, lens, date, exposure, GPS present) and XMP readers with bounded reads, no extra crate; tests with real samples and with broken files. MPF and SEFT come with 7.J and 7.K, which need them
- [x] `image/info.rs`: `info_rows(&InfoFacts) -> Vec<InfoRow>`, `Player::image_info`, UniFFI; the apps add the labels; tests
- [x] Panel `panels/image_info/` on Windows, macOS, Linux on top of the glass overlay (`features/panels-scaffold`); key I, bar button, menu entry; accessibility

### 7.I 360° photos

- [x] `video360/projection/xmp.rs` and `picture.rs`: GPano full and partial (what DJI, GoPro, Gear 360 and Theta write), `.insp`; `detect` and `applies_to` accept image extensions; tests
- [x] Partial panoramas placed in the sphere (`CroppedArea*`, `FullPano*`, pose): `Projection` and the three shaders extended for photos and videos
  - Panoramas narrower than the whole circle open flat; the 360 menu places them in the sphere
- [x] Manual 360° activation for any image from the menu; in the 360 view the picture keeps its keys and zoom acts on the view
- [x] Checked in the Windows app with drawn panoramas: whole, band, tilted camera, zoom, drag, reset, back to a flat photo
- [ ] Verification with real photos on the three platforms

### 7.J Motion photos and Live Photos

- [x] `image/motion/`: `MotionSource { Embedded { offset, len }, Sidecar(PathBuf) }`, `find_motion(path, &ImageMeta)` for Google, Samsung and the brands found in 7.0; Live Photo pairing by content identifier; tests
- [x] Next, previous and slideshow skip the `.MOV` of a Live Photo; the playlist panel still lists it, so no setting is needed
- [x] Button (its presence is the badge), key L and menu entry on the three platforms; the clip plays once with sound, then the photo comes back
- [x] Checked in the Windows app with a photo in Google's format: play, end, stop, zoom, rotation, step to another file
- [ ] Verification with real motion photos (Google, Samsung) and a real Live Photo, sound included

### 7.K HDR photos

- Method: the gain map is applied by core on the processor, for the white and peak of the screen in use, and the result replaces the SDR picture that is shown first. Neither libplacebo nor our FFmpeg applies gain maps, and libultrahdr would be one more library.
- [x] `image/hdr/`: JPEG with Ultra HDR, ISO 21496-1 and Apple gain maps; `ImageDetails.hdr`; tests, and one real Apple file
- [x] Applied on HDR screens on Windows, SDR picture otherwise; screenshots stay SDR. 12 megapixels 0.9 s, 48 megapixels 2.9 s, both in the background
- [x] The same on macOS (CI green). Linux has no HDR output yet, so it shows the SDR picture
- [x] HEIC gain maps (iPhone): a headless libmpv decodes the picture and its map, the rest is shared with JPEG. 12 megapixels 1.5 to 2.1 s in the background; tried on a real iPhone 13 Pro Max photo
- [ ] Gain maps in AVIF and in the HEIC of other phones (`tmap` item of ISO 21496-1): needs a real sample
- [ ] Verification on an HDR screen on Windows and macOS, with real Ultra HDR and iPhone photos

### 7.L Integration, documents and release

- Default app: Lanterna is offered for pictures ("Open with", default apps page) and never sets itself as default; SVG and PSD only in "Open with".
- [x] Windows installer: ProgID `Lanterna.ImageFile` from `IMAGE_EXTENSIONS`, "Apri con", `associations.rs` language refresh, `test-install.ps1` extended
- [ ] `test-install.ps1` run on a real installation, outside the Claude container
- [x] macOS `Info.plist` image document types; Linux MIME table, `.desktop` `MimeType`, metainfo; their consistency tests extended to `IMAGE_EXTENSIONS`
- [x] Text in the ten languages (Codex), `docs/core-spec.md`, the three app specs, `docs/user-checks.md`, `domain/parity-matrix`, `domain/glossary`, `domain/lifecycles`
- Size of `lanterna.exe`: 19.5 MB, about 6 MB before the pictures (the video libraries beside it are 58 MB). Main parts, estimated from the linker map: JPEG XL 2.2 MB, a second JPEG XL decoder that rawler requires 1.2 MB, SVG 1.5 MB, camera RAW 1.1 MB, JPEG 0.6 MB. Using only rawler's JPEG XL decoder would save 2 to 3 MB; its speed is not measured, so both stay for now.
- [ ] Final check: tests and clippy on the three platforms, 3.O usability test, times and memory recorded here
- [ ] Release, website (format counts, FAQ) and release notes

### 7.M Basic photo editing

- Requested and confirmed on 2026-12-22. It starts after 7.L, so the viewer can be released without waiting for the editor.
- What it does: basic corrections only. Out of scope: layers, brushes, text, retouching, editing several photos at once.
- Performance rules: nothing runs, no memory and no thread is taken until the user presses Edit. The preview runs on the graphics card from the picture already on screen; the full-resolution calculation runs only when saving, in the background.
- Targets to measure: editor open within 100 ms, each adjustment within one frame (16 ms), a 12-megapixel photo saved within 1 s, at most 500 KB more in the app.
- All rules, formulas and defaults live in core; the preview and the saved file must give the same picture on the three apps. mpv's renderer on macOS and Linux does not take the parameters of our shaders, so there the preview is a pass of the app, as for the 360 view.
- Not offered for animations and in the 360 view.
- Saving: "Save a copy" is the main choice, "Overwrite" asks first. JPEG for JPEG, HEIC and camera files, PNG for the others; the shooting data stay. Camera files are never overwritten. HDR photos and motion photos can only be saved as a copy, because the HDR part and the clip would be lost.

#### 7.M.1 Rotation saved in the file, from the viewer

- [x] Core: rotating a JPEG in the viewer (key, button, menu) writes the EXIF orientation in the file: no new compression, nothing else in the file changes, safe write (a failure leaves the original as it was). Several quarter turns in a row are written once
- [x] Other formats, read-only files and files the system does not let us write: the rotation stays on the view only; a JPEG that cannot be written shows a notice
- [x] TIFF (same tag) and HEIC (`irot` of the picture with its thumbnail and maps, or one added in a checked copy) are saved in the file too; tests on built files and on copies of the 15 phone photos
- PNG, WebP and AVIF turn on the view only: PNG and WebP would need a chunk with checksum or header changes
- [x] Files with a gain map, a motion clip or a Live Photo identifier keep them after the write; tests on each
- [x] The three apps show the notice; cards. No playlist shows picture thumbnails, so there is none to refresh
- [x] A turn left a black window on JPEG files with an index of pictures (iPhone, Ultra HDR) and on icons: fixed, with a test on every still format
- [x] Checks in the real Windows app: an iPhone photo turned, saved and opened again; a read-only file (notice, file unchanged); four turns on JPEG, PNG, BMP, TIFF, WebP still and animated, AVIF, JPEG 2000, JPEG XL, EXR, HDR, QOI, TGA, PPM, ICO and CUR
- [x] A HEIC and a TIFF in the real Windows app: turned, saved, opened again
- [ ] The same on macOS and Linux
- [x] `docs/core-spec.md` says that a turned JPEG is saved in the file

#### 7.M.2 Prototype and measures

- [x] Preview shader on Windows with all adjustments at once; times of opening and of one adjustment on a 12 and a 48 megapixel photo
- [ ] The same as an app pass on macOS and Linux
- [x] Choice of the curve and histogram method from those measures
- Measured on Windows (Radeon RX 6700 XT, Ryzen 5 3600, window 1280x720, synthetic photos, PC busy with other work):
  - Opening 23 to 43 ms with the shader cached, 83 to 133 ms the first time on a PC.
  - One adjustment: about 2 ms of graphics card at 12 megapixels, about 7 ms at 48. On screen after about 30 ms, the limit of the probe: one frame is not proven.
  - Saving: 12 megapixels 0.9 to 1.2 s, 48 megapixels 4 to 5 s; three quarters is the JPEG encoder of the `image` crate, which uses one core. A faster one is a new dependency, to be decided.
- Chosen: mpv OUTPUT hook (cost of the screen pixels only), levels computed exactly, curves as a texture of 1024 samples, histogram from about one million pixels, adjustments in the colour space of the file with `gamut-mapping-mode=clip` while the editor is open.

#### 7.M.3 Core

- [x] `core/src/image/edit/`: the list of adjustments, undo and redo, reset; tests
- [x] Comparison with the original
- [x] Editing session in the player with a live preview: mpv hooks on Windows, one pass of the host on macOS and Linux (12 megapixels on Windows: opens in 67 ms, 266 ms the very first time; a change is on screen in 17 to 34 ms)
- [x] Geometry: quarter turns, mirror, straighten, crop free or with fixed shapes (original, 1:1, 4:3, 3:2, 16:9)
- [x] White: automatic, picker on a gray point, temperature, tint
- [x] Light and colour: exposure, contrast, highlights, shadows, saturation, automatic "Enhance"
- [x] Levels and curves: histogram, black, gray and white points, one curve or one for red, green and blue
- [x] Effects with an intensity: black and white, sepia, warm, cool, vintage, vignette
- [x] Full-resolution calculation on all cores, compared by tests with the preview
- [x] Saving with the rules above, shooting data and colour profile kept, safe write (12 megapixel JPEG: about 0.6 s on Windows)
- [x] Saving a copy checked with 15 real HEIC photos on Windows
- [ ] Saving checked with real JPEG XR and JPEG 2000 photos
- [x] Screenshot of a large photo: 0.6 s at 12 MP on Windows instead of 6 to 14 s (fast PNG compression, 16 bits only for sources of more than 8)
- [ ] Pictures the Linux and macOS apps draw themselves (turned photos, 360 view) go through the PNG writers of GTK and ImageIO: measure them there

#### 7.M.4 Apps

- [x] Windows: Edit button in the picture bar, menu entry, key E, panel, crop frame, curve editor, accessibility
- [ ] macOS and Linux: the same
- [x] Text in the ten languages (Codex), specs, cards, `docs/user-checks.md`
- [ ] Targets measured again on the three platforms and recorded here; start-up time and memory of the viewer unchanged; checks with real photos
- Measured on Windows (release, 12 MP photo, 10 runs each, 2026-12-23): first frame 242 ms with the editor in the app, 244.5 ms before it; private memory 375.8 MB and 375.9 MB; exe +0.8 MB. From E to the panel at most 69 ms the first time, 13 to 16 ms later. Real RAW, gain map, WebP, AVIF, TIFF and PNG files: the copy matches the preview. Open: HEIC, macOS, Linux.
- In a window too small for picture and panel (a photo of about 400 x 500 pixels) the panel covers the picture.

## Phase 8 — Android app (`android/`)

- Requested on 2026-12-19. Goal: Lanterna as a player for files on Android phones and tablets, with the same visual design as the desktop apps adapted to touch.
- Architecture: Kotlin + Jetpack Compose interface; shared Rust core through UniFFI Kotlin bindings in a separate crate `android/ffi/` (as `macos/ffi/` does for Swift); libmpv built for Android as LGPL shared libraries (arm64-v8a for devices, x86_64 for the emulator).
- Development on the Windows PC with Android Studio and the emulator; tests on real phones and tablets are done by the user.
- Branch `android-development` from `initial-development`; each step has its own `android-development-stepN-…` branch and a PR to `android-development`. Updates from `initial-development` are merged in (never rebase). Can proceed in parallel with phase 9.
- All Android code lives in `android/`: no changes to `core/`, the root `Cargo.toml` or the root `Cargo.lock` unless necessary (flag it in the PR).
- Distribution, first stage (decided on 2026-12-19): signed APK attached to the GitHub releases. F-Droid and Google Play come later (8.E).
- Out of scope (desktop only): installer, default apps, window size when opening a video, desktop automatic updates.

### 8.0 Prototype and decision

- [ ] Android environment on the Windows PC: Android Studio, SDK, NDK, Rust targets `aarch64-linux-android` and `x86_64-linux-android`, `cargo-ndk`; versions noted here
- [ ] libmpv for Android: build script with pinned versions and SHA-256, LGPL only (as `windows/tools/build-libmpv.sh`), or a verified prebuilt build; license checked
- [ ] Prototype in `prototypes/android-video/`: mpv in a `SurfaceView` (`vo=gpu-next`, `hwdec=mediacodec`) compared with the render API in a `TextureView`; measure app visible, file loaded and first frame (H.264 1080p, HEVC 4K HDR) in the emulator and on a real phone; check picture-in-picture with each path
- [ ] Core built for Android with UniFFI Kotlin bindings: open a file and read its media information from Kotlin
- [ ] Specification in `docs/android-app-spec.md` (layout, touch gestures, integrations, what is left out); the touch gesture section is shared with phase 9
- [ ] Write the 8.A steps using what was learned from the prototype

### 8.A App foundation

- [ ] App with the core: open a file, video, core state, dark theme with values from `shared/theme`
- [ ] Touch controls: tap shows and hides the controls, double tap on the sides −10/+10 s, horizontal swipe to seek with a preview, vertical swipe for volume (right) and brightness (left), pinch to zoom and fill, control lock
- [ ] Control bar and panels (audio and subtitle tracks, speed, aspect ratio) with the desktop visual design
- [ ] Rotation and orientation lock, immersive full screen, display cutouts
- [ ] Resume position and recent files from the core
- [ ] Interface languages from `shared/i18n` (ten languages)
- [ ] Verification: tests and lint, measurements, real-phone test by the user

### 8.B Android integrations

- [ ] Open files from other apps (`ACTION_VIEW` with content URIs) and from Share; file picker (Storage Access Framework); network addresses
- [ ] Picture-in-picture
- [ ] Background audio with a media session: notification and lock-screen controls, audio focus, pause when headphones are unplugged
- [ ] Casting to TV with the core's DLNA and Google Cast (3.L, 3.N)
- [ ] Tablets and foldables: large-screen layout, keyboard and mouse

### 8.C Distribution (signed APK)

- [ ] Dedicated release signing key: GitHub secret plus the owner's backup (every future update must be signed with the same key)
- [ ] Release workflow: signed APK attached to the GitHub release, with license texts, `THIRD-PARTY-NOTICES.txt` and libmpv sources as for desktop (phase 5)
- [ ] Decide how users learn about new versions (a sideloaded APK does not update itself): in-app notice or Obtainium
- [ ] Android section on the site, README and release notes

### 8.D Alignment with the desktop apps

- [ ] List the desktop features and decide which apply on mobile: online subtitles, two subtitles, automatic sync, 360° video and photos, Insta360, images, series and skip intro, A-B repeat and playlist, generated and translated subtitles (on-device models are heavy: maybe online service only), phone remote control (the app could replace the 3.Y web page)
- [ ] Bring them over in the chosen order, one step each

### 8.E Stores (later)

- [ ] F-Droid: build from source, metadata, inclusion policy checked
- [ ] Google Play: developer account (user), privacy policy, target API level, AAB

## Phase 9 — iPhone and iPad app (`ios/`)

- Requested on 2026-12-19. One universal app for iPhone and iPad, same goal as phase 8.
- Architecture: Swift interface (UIKit or SwiftUI, decided in 9.0); core through the UniFFI Swift bindings of `macos/ffi/`, built for `aarch64-apple-ios` and `aarch64-apple-ios-sim`; Swift code shared with the Mac app where it does not depend on AppKit. libmpv for iOS as dynamic frameworks (LGPL: they must remain replaceable), video with `gpu-next` and MoltenVK on Metal (OpenGL ES is deprecated on iOS).
- Development on the Mac with Xcode and the simulator; tests on the user's iPhone and iPad.
- Branch `ios-development` from `initial-development`; each step has its own `ios-development-stepN-…` branch and a PR to `ios-development`. Updates merged in (never rebase). Can proceed in parallel with phase 8.
- All iOS code lives in `ios/`: no changes to `core/`, `macos/` or the root `Cargo.toml` unless necessary (flag it in the PR).
- Distribution, first stage (decided on 2026-12-19): TestFlight. It still needs the Apple Developer Program (99 $/year, account created by the user); external testers go through Beta App Review. Without the account, the app can only be installed from Xcode on the user's own devices, and it expires after 7 days.
- Licensing: the App Store and TestFlight terms are considered incompatible with the GPL (VLC was removed in 2011). The owner is the only copyright holder and can publish anyway, but external contributions would need a contributor agreement or a license exception: decide before the external beta (9.C).
- Out of scope: same as phase 8.

### 9.0 Prototype and decision

- [ ] iOS environment on the Mac: iOS SDK, simulator, Rust targets; versions noted here
- [ ] libmpv for iOS as an xcframework of dynamic frameworks, LGPL, pinned versions (reuse the macOS build script where possible)
- [ ] Prototype in `prototypes/ios-video/`: video with `gpu-next` + MoltenVK in a `CAMetalLayer`, hardware decoding with VideoToolbox; measure app visible, file loaded and first frame on the simulator and a real iPhone
- [ ] Check picture-in-picture feasibility with mpv (it needs `AVSampleBufferDisplayLayer`) and AirPlay (with mpv only audio and screen mirroring; full AirPlay video needs AVPlayer)
- [ ] Core with the `macos/ffi/` bindings on iOS: open a file and read its media information from Swift
- [ ] Specification in `docs/ios-app-spec.md` (touch gestures shared with `docs/android-app-spec.md`); UIKit or SwiftUI decision
- [ ] Write the 9.A steps using what was learned from the prototype

### 9.A App foundation

- [ ] App with the core: open a file, video, core state, dark theme with values from `shared/theme`
- [ ] Touch controls as in 8.A
- [ ] Control bar and panels with the desktop visual design
- [ ] Rotation, full screen, safe areas and Dynamic Island
- [ ] Resume position and recent files from the core
- [ ] Interface languages from `shared/i18n`
- [ ] iPad: Split View, Stage Manager windows, pointer and keyboard shortcuts
- [ ] Verification: tests, measurements, test on the user's iPhone and iPad

### 9.B iOS integrations

- [ ] Open files from Files, Share and "Open in"; app folder visible in Files; network addresses
- [ ] Picture-in-picture (if 9.0 shows it is feasible)
- [ ] Background audio, Now Playing and lock-screen controls
- [ ] Casting to TV with the core's DLNA and Google Cast; AirPlay as decided in 9.0

### 9.C Distribution (TestFlight)

- [ ] Apple Developer Program account (user), App ID, certificates and profiles
- [ ] Licensing decision for TestFlight and the App Store, recorded here before the external beta
- [ ] Build and upload to App Store Connect (from the Mac or a CI macOS runner); internal testing, then external testers after Beta App Review
- [ ] License texts and notices in the app ("Informazioni su Lanterna"), libmpv sources as for desktop
- [ ] TestFlight link on the site, README and release notes

### 9.D Alignment with the desktop apps

- [ ] Same list and decisions as 8.D, keeping Android and iOS aligned with each other
- [ ] Bring them over in the chosen order, one step each

### 9.E App Store (later)

- [ ] App Store review: privacy labels, screenshots, description; licensing confirmed

## Phase 10 — 3D model viewer

- Request from 2026-12-22: open 3D model files (OBJ and the other common formats) to look at them, with orbit, zoom and pan. View only: no editing, no animation playback.
- Goal: a model opens as fast as a picture. Speed stays Lanterna's strength: no parser or renderer may make opening a file feel slower than opening a video.
- Open source: every new dependency has a GPL-3.0-compatible licence (MIT, Apache-2.0, BSD, Zlib) and goes in the About panel list (`core/src/common/components.rs`).
- mpv cannot draw meshes, so a model is the first kind of file that does not go through mpv. This is the main difference from phase 7: the player must be able to hold an open file that mpv never loaded, and each app needs a surface where the model is drawn.
- Order (agreed with the image session on 2026-12-22):
  - 10.A, the isolated core module, starts now: it touches no shared file except `core/src/lib.rs` and `core/Cargo.toml`.
  - 10.B (capabilities instead of "not audio means video") starts after PR 274 (images-info, images-info-panel, images-360) is merged into `initial-development`, in its own PR.
  - 10.C and later, which change the bar, input tables, menus, i18n and the playlist, wait for 7.J (motion photos) too, to avoid conflicts.
  - 10.H (file associations) follows 7.L and reuses its scheme: one ProgID per kind, generated from that kind's extension list in core (`Lanterna.ModelFile` from `MODEL_EXTENSIONS`).
- Sample files: downloaded on 2026-12-22 into `samples/models/` (git-ignored), sources and licences in `samples/models/MANIFEST.md`. Khronos glTF samples (Box, BoxTextured, Duck with glTF, glb and Draco variants, DamagedHelmet, Lantern, Avocado, Sponza, MeshoptCubeTest), common OBJ test models (bunny, teapot, suzanne, armadillo, xyzrgb_dragon), Stanford PLY scans (bunny, dragon up to 871k faces), 3DBenchy (binary STL), McGuire CornellBox and Crytek Sponza (OBJ + MTL + textures). Missing: binary PLY and ASCII STL; tests generate them. Committed tests use only small fixtures built in the test code.

### 10.0 Decisions

- Formats in the first version: OBJ (+ MTL and textures), STL (binary and ASCII), PLY (ASCII, binary little and big endian), glTF 2.0 (`.gltf` with external or data-URI buffers, `.glb`).
  - Later (10.J): Draco (`KHR_draco_mesh_compression`), meshopt (`EXT_meshopt_compression`), KTX2/Basis textures, WebP textures, 3MF. Until then such a file opens with a clear message naming the missing feature, never a crash or an empty view.
  - Not planned in the first version: FBX, USDZ (see 10.J), animations and skinning (the first pose is shown), morph targets.
- Parsers (research of 2026-12-22, Gemini, in the scratchpad; crate claims checked on crates.io before adding):
  - STL, PLY, OBJ and MTL are hand-written in core. They are simple formats, and a parser of our own gives the speed we want: the whole file read at once, parsing split across threads with `rayon` (already a dependency), no copy between parse and GPU buffer, no new dependency. Floats use `str::parse` (Eisel-Lemire in std); a faster float crate is added only if the benchmark shows parsing floats is the bottleneck.
  - glTF uses the `gltf` crate (MIT/Apache) with `default-features = false`, without `import`: buffers and images are resolved by our code, so a `.glb` is read once and textures decode in parallel.
  - Textures: PNG with `png` and JPEG with `image` (both already in core).
- Data shape: one `Scene` with one interleaved vertex buffer and one `u32` index buffer, ready to upload to the GPU as is.
  - `Vertex` is `#[repr(C)]`: position `[f32; 3]`, normal `[f32; 3]`, uv `[f32; 2]`, colour `[u8; 4]`.
  - `Part` is a range of indices with one material. Node transforms (glTF) are applied at load: the viewer is static.
  - `Material`: base colour, base colour texture with optional `KHR_texture_transform`, alpha mode (opaque, mask, blend), double sided, unlit, metallic, roughness, emissive. The first renderer uses base colour, texture, alpha and a simple light; the other values are kept for later.
  - Texture images are not decoded during `load`: the scene keeps where each one is (file path or byte range of the `.glb`), and `decode_texture` decodes it. The apps show the mesh first and add textures as they arrive.
  - Missing normals are generated with a crease angle: smooth on curved surfaces, sharp edges stay sharp (CAD STL files).
  - The up axis is +Y for glTF, OBJ and PLY and +Z for STL. The scene records it; the camera uses it.
  - `bounds` (box and sphere) and counts (vertices, triangles, parts, textures) are part of the scene: the camera fit and a future information panel use them.
  - Warnings (a missing MTL or texture, an ignored extension) are collected in the scene, not printed: the file still opens.
- Camera: `OrbitCamera` in core, pure maths and tested. Turntable orbit around the model, zoom towards the pointer, pan, fit to the model, reset with animation, inertia after a drag. It reuses `video360::look` (`Inertia`, `Sample`, `KEY_STEP_DEG`, `ZOOM_STEP`) instead of copying it. Matrices are hand-written in `model3d/math.rs` (a few functions, column-major `f32`, as the shaders expect), like the rest of core's maths.
- One renderer per graphics API, no copies per app:
  - OpenGL (Linux and macOS both draw with GL 3.2 core): the renderer lives in core, behind a `gl` module that takes the platform's `get_proc_address`, and is called by the Linux app and by Swift through UniFFI. One code path for two apps.
  - Direct3D 11 (Windows): the renderer lives in the Windows app, drawing into a DirectComposition visual below the controls, because mpv owns the `wid` child window.
  - Shaders: one WGSL source in `core/shaders/model.wgsl`. `naga` (a build dependency only, MIT/Apache) turns it into GLSL 1.50 and HLSL at build time, so the platforms never drift apart. (`naga` cannot read the GLSL of OpenGL 3.2, so GLSL is an output.) On Windows `windows/build.rs` also compiles the HLSL to bytecode, so the first model opens without compiling shaders.
  - OpenGL entry points come from `glow` (MIT/Apache/Zlib). The renderer saves and restores the GL state mpv relies on.
  - A frame is drawn only when something changed (camera, size, a texture that arrived, an animation tick): no GPU use at rest.
- Capabilities instead of kind checks (10.B). The apps ask `MediaProfile` what a file can do; they never compare `MediaKind` themselves.
  - New profile fields for the questions the apps ask today with `kind == Audio` / `win.audio`: compact window layout, cover art instead of frames, full screen allowed, gear panel offered, media-session type (video, music, picture) for SMTC, MPRIS and Now Playing, playlist group, resume rule, and the renderer (`Mpv` or `Model`).
  - `KeyScope::Image` stops being read from `zoom_pan`. The profile says which key scope applies, so a model gets its own keys and not the picture keys.
  - `BarMode` comes from the profile, not from the kind.
  - Only `formats.rs` and `profile.rs` may match on `MediaKind`, always exhaustively. A check in `tools/` (run by CI) fails on `MediaKind::` comparisons, `kind == .audio` in Swift, or `win.audio`-style kind flags anywhere else.
  - A file with an unknown extension is handed to mpv, which plays it as video, through one named function (`playback_kind_of_path`). A known kind never gets there.
  - Adding a kind then means: one variant, one extension list, one profile row. The compiler and the check point at anything else.
- Loading without mpv (10.C):
  - `load_plan` recognises a model and parses it there, like a picture that needs converting: before the lock, on the same thread. An unsupported or damaged file is an error from `Player::open`, and the file that was open stays open.
  - `load_file` branches on `MediaProfile.renderer` (`Mpv` or `Model`): the old position is saved, mpv gets `stop`, the generation changes, the model becomes the open file. The loaded event reaches the listener on the events thread, as for any file.
  - While a model is open the engine ignores mpv's end-file, position, duration, path and track events, and transport and track commands do nothing (a pause set then would leak into the next video).
  - `MediaInfo.model` carries the details (format, triangles, vertices, parts, textures, warnings). `Player` owns the camera: drag, pan, zoom, keys, reset, tick, and `model_frame(w, h, depth)`, which gives a renderer all it needs. The apps hold no camera rule.
  - Models have no timeline, so there is no resume position; the recent list still records them.
  - Folder playlist: a model groups with models only.
- Speed targets, measured by a benchmark over `samples/models/` on the Windows PC (Ryzen 5 3600) and recorded in the card:
  - Binary STL or glb up to 1 M triangles: scene ready in under 100 ms.
  - xyzrgb_dragon.obj (250 k triangles, 12 MB ASCII): under 250 ms.
  - First frame drawn: at most 50 ms after the scene is ready. Textures come after the first frame.
  - Memory: 36 bytes per vertex plus 4 per index, nothing kept from the parse.
  - Measured on 2026-12-22 (release, best of the runs): 1 M-triangle binary STL 67 ms, xyzrgb_dragon.obj 31 ms, 3DBenchy.stl 26 ms, dragon_vrip.ply (871 k faces, 34 MB ASCII) 113 ms, Sponza.gltf 13 ms.
- Cards: new `features/model3d` (core `model3d`). The app glue goes in a `features/model-mode` card in 10.D–10.F. Update `features/media-formats`, `features/audio-mode`, `features/image-mode`, `domain/parity-matrix` and `domain/glossary` in 10.B and 10.C.

### 10.A Core module (isolated)

- [x] `core/src/model3d.rs` + `core/src/model3d/`: `Scene`, `Vertex`, `Part`, `Material`, `TextureSource`, `Bounds`, `UpAxis`, `ModelError`, `ModelFormat` with `format_of_path` and content sniffing (glb magic, ASCII vs binary STL, `ply` header)
- [x] Binary and ASCII STL, binary and ASCII PLY (vertex colours, faces as polygons), with crease-angle normals and bounds
- [x] OBJ + MTL: negative indices, polygons, groups and materials, vertex colours, parallel parsing of large files, missing MTL or texture as a warning
- [x] glTF 2.0 and glb: node transforms, indexed and non-indexed primitives, normalized integer attributes (`KHR_mesh_quantization`), sparse accessors, base colour texture and `KHR_texture_transform`, a clear error for Draco and meshopt
- [x] `decode_texture` for PNG and JPEG (file or byte range), in parallel
- [x] `OrbitCamera` and `math.rs`: orbit, zoom at the pointer, pan, fit, reset, inertia, view and projection matrices with near and far planes from the bounds
- [x] Benchmark over `samples/models/` (skipped when the folder is missing) with the times above; tests with small fixtures built in code
- [x] Card `features/model3d`, stamp, index, check; PR into `initial-development`, CI green, merged

### 10.B Capabilities instead of "not audio means video" (after PR 274)

- [x] Core: new `MediaProfile` fields and `KeyScope` from the profile; `BarMode` in core; no default to video for unknown files; tests per kind
- [x] Check in `tools/` that fails on kind comparisons outside `formats.rs` and `profile.rs`, run in CI
- [x] Windows: replace `win.audio`, `win.image` and the kind checks with profile fields
- [x] Linux: replace `is_audio()`, `kind == Audio` and the kind checks with profile fields
- [x] macOS: UniFFI mirror of the new fields; replace `isAudio`, `kind == .audio` and the rebuilt profiles with `controls.profile`
- [ ] Cards and parity matrix; PR into `initial-development`, CI green, merged

### 10.C Core: models as a media kind (after 7.J)

- [x] `MediaKind::Model`, `MODEL_EXTENSIONS`, profile row, sniffing at load
- [x] Loading without mpv (`renderer == Model`), loaded event, close, playlist group, recent list
- [x] UniFFI: kind, profile, scene and camera for Swift

### 10.D Linux

- [x] GL renderer in core (`model3d/gl`), `core/shaders/model.wgsl`; drawn in the existing `GtkGLArea`
- [x] Model mode: bar, keys, orbit with drag, zoom with wheel and pinch, pan, reset, wireframe, auto-rotate
- [x] Open dialog filter, drops, i18n strings

### 10.E macOS

- [x] The core GL renderer in the existing `CAOpenGLLayer`; model mode, trackpad gestures, open panel types

### 10.F Windows

- [x] D3D11 renderer in a DirectComposition visual at the bottom of the tree (above mpv's child window, below the controls); HLSL generated from `model.wgsl` and compiled at build time
- [x] Model mode, keys, pointer and wheel; open dialog filter

### 10.G Information and thumbnails

- [x] Information panel rows for models (format, triangles, vertices, parts, size, warnings), reusing the picture information panel
- [x] Thumbnails of models for the recent list

### 10.H File associations and release (after 7.L)

- [x] `Lanterna.ModelFile` ProgID, `Info.plist` document types, Linux MIME types, `.desktop` and metainfo, consistency tests
- [x] User checks in `docs/user-checks.md`
- [ ] Release notes and website, with the release that ships the viewer

### 10.I Material layers

- Decisions: the viewer also draws relief (normal and bump maps), metal and roughness, glow and baked shadows; each layer the file has can be switched on and off (gear panel, menu, keys 1 to 5). The first model opens with all of them on, the next ones with the last choice while the app runs. A layer that is off is not loaded. Tangents come from the shader, so a vertex stays 36 bytes. Thumbnails do not change.
- [x] Core: materials, texture roles, bump to normal map, texture stream by layer
- [x] Shader and OpenGL renderer
- [x] Commands, menu, gear panel and texts
- [x] Windows: Direct3D renderer and controls
- [x] Linux and macOS
- [x] Pictures compared before and after, opening times unchanged, cards, review, PR merged

### 10.J More formats

- Order and measured size (Windows app, 21 MB): WebP textures (already in the app), Draco (0.4 MB), meshopt (0.02 MB), FBX (0.3 MB, `ufbx`), 3MF (own reader: the `threemf` crate needs 0.7 s for a 5 MB file), point clouds (no library), KTX2 (0.8 MB), USDZ last (own reader, about 1 MB).
- `.blend`: the file holds the starting mesh and the list of modifiers, which Blender computes. Candidate: when Blender is installed, it converts the file in the background (no window, scripts off, temporary glb) and Lanterna shows the result; without it, the starting mesh with a notice. A small reader (`blend` crate, 0.07 MB) opened files from 2.80 to 5.2 in 4 to 7 ms. Tried with Blender 5.3.1: files from 2.80 to 5.2 convert in 1.7 to 2.7 s, of which about 1.5 s is Blender starting; a cube with bevel and array goes from 12 to 900 triangles as it should; a million triangles take 5.5 s. The result is kept in the cache, so the wait is only for the first opening.
- STEP needs a CAD engine (Open CASCADE, about 7.6 MB as WebAssembly): only as an optional download, if it is wanted at all.
- Gaussian splats need a renderer of their own: a separate evaluation, after the other formats.
- [x] WebP textures
- [x] Draco and meshopt
- [x] FBX
- [x] 3MF
- [x] Point clouds
- [x] KTX2 textures
- [x] USDZ: trial on real files, then the decision (own reader: the `openusd` crate adds about 5 MB)
- [x] USD files (`usdz`, `usdc`, `usda`, `usd`) open in the apps, two reviews
- [x] `.blend`: trial of the conversion through Blender
- [x] `.blend`: conversion through the installed Blender with a waiting notice and a cache; the starting mesh with a notice without it
- [x] Gaussian splats: evaluation (a cheap version is not worth it; real ones need sorting by depth and about 4,000 lines, a prototype drew 0.56 to 5.8 M splats at 1080p at 100 to 200 fps on the desktop GPU, integrated ones not measured; the user leaves splats as a point cloud)
