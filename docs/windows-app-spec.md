# Lanterna for Windows — specification (phase 3)

The Windows player: a native Rust executable built on `lanterna-core`, drawing its interface with Win32 + DirectComposition + Direct2D/DirectWrite (the approach was validated first with throwaway prototypes, since removed from the repository: video hosting, overlay composition, input routing through a `WS_DISABLED` video container, cursor hiding and fullscreen). This is production code: structure it in modules, no debug leftovers.

## Project layout

- Cargo workspace at the repository root: `Cargo.toml` with `members = ["core", "windows", "windows/kit", "windows/setup"]`, shared `target/`, `resolver = "3"`, release profile `opt-level = 3`, `lto = true`, `codegen-units = 1`, panic strategy left at the default (unwind), because core wraps its callbacks and workers in `catch_unwind`.
- `windows/` is a binary crate `lanterna` (exe `lanterna.exe`), depending on `lanterna-core` by path and on Microsoft's `windows` crate. `build.rs` embeds an application manifest (PerMonitorV2 DPI awareness, long paths, Common Controls v6, supportedOS Windows 10/11) and an icon resource, and copies `vendor/libmpv/libmpv-2.dll` next to the exe.
- Target Windows 10 (1809+) and Windows 11. Use Windows 11 features (Mica title bar, rounded corners, `Segoe UI Variable`, `Segoe Fluent Icons`) only when available, falling back to `Segoe UI` / `Segoe MDL2 Assets`.

## Startup (must not regress)

- Measured target, same method as the prototype (`--measure` flag, `LANTERNA_TIMING` line to stdout and `timings.log`): warm-cache median first frame no worse than the prototype's ~210 ms (1080p) / ~190 ms (4K HDR) on this machine, window visible in under ~70 ms.
- Start loading `libmpv-2.dll` on a background thread at the first line of `main` (the OS keeps it loaded; `Player::new` then finds it already mapped). Create the window, then `Player::new` with `wid`, then `open`. Never block the UI thread on mpv.
- Black window background from the first paint; no white flash; dark title bar (`DWMWA_USE_IMMERSIVE_DARK_MODE`) from creation.

## Architecture inside `windows/src`

The sources follow the same feature folders as the macOS and Linux apps. The app crate keeps its entry point in `main.rs`; the drawing foundation lives in the `windows/kit` crate (`lanterna-kit`, shared with the installer) and the installer in `windows/setup`.

- `main.rs`: argument parsing (`lanterna.exe [file]`, `--measure`), single-instance hand-off, message loop.
- `app/`: application state, start-up and tear-down (`lifecycle.rs`), draw and animation timers, single-instance hand-off (`single.rs`) and the shell integrations driven by the playback state (`integrations.rs`).
  - `app.rs`: the state itself; owns `Arc<Player>`; receives core listener callbacks on the event thread and posts them to the UI thread (`PostMessageW` with a custom message + a lock-free or mutex-protected queue). The UI never calls blocking core methods in a way that can deadlock with callbacks.
- `window/`: top-level window, video container child, window procedure (`wndproc.rs`) and geometry glue (`geometry.rs`).
  - `window.rs`: top-level window, video container child (`WS_DISABLED`), fullscreen enter/leave (restore previous placement), DPI changes (`WM_DPICHANGED` uses the suggested rect), minimum size, video-aware size from the `window_size` setting, applied in `on_loaded` before the first frame: Original (default) = 1 video pixel per screen pixel, Half = 0.5×, Double = 2×, always capped to the monitor work area minus the frame with the aspect kept and never below the minimum size, keeping the window centre and clamped inside the work area (centred on the monitor when no geometry was saved); every newly loaded video refits, but not while maximized, fullscreen or in Picture-in-Picture; Custom keeps the size and position the user chose (first run without saved geometry: ~70 % of the work area, centred).
- `video/`: the bridge to the core (`engine.rs`), playback events (`core_events.rs`) and screenshots.
- `controls/`: bottom bar, seek and volume sliders with thumbnails (`scrub.rs`, `thumb.rs`), on-screen display, auto-hide.
- `input/`: the key map (`types.rs`, `table.rs`, `map.rs`), keyboard, pointer and command execution.
- `panels/`: `settings/`, `about/`, `shortcuts/` and `playlist/`, each with its panel and its glue to the application.
- `empty_state/`, `dialogs/` (dark confirm dialog, file picker, open files), `menus/`, `tracks/`, `view360/`, `pip/`, `audio_mode/`, `cast/`, `media_session/` (SMTC), `a11y/` (UI Automation providers and bridge), `i18n/`, `updates/`, `speech/` (generation, translation and their glue) and `platform/` (log, timing, taskbar, sleep guard, file associations, helpers).
- `draw/`: the compositor (`Ui`) that places the panels on DirectComposition; the panel code of each feature sits in its folder:
  - one DComp target (topmost) with a visual tree; each panel (bottom bar, top bar, OSD, empty state, menus later) is its own visual with its own surface so redrawing one does not repaint the others;
  - widgets: icon button, slider (seek and volume), text label, panel; layout in device-independent pixels scaled by the window DPI; hit testing, hover and pressed states, keyboard focus ring for later accessibility;
  - animations: opacity and offset driven by a timer only while something animates (no permanent 16 ms timer when idle); easing cubic-out;
  - icons from the icon font (Segoe Fluent Icons / MDL2 Assets) via DirectWrite.
- `lanterna-kit` (`windows/kit/src`): `draw/` (`gfx`, `anim`, `widgets`, `controls`), `theme/` (colours, sizes, durations, fonts, notices), `i18n/` (strings, language), `a11y/` and `platform/`; the old paths (`lanterna_kit::gfx`, `::strings`, ...) are re-exported from the crate root.

## Interface

Dark, minimal, quiet. The video is the interface; controls appear only when needed.

- **Bottom control bar** (floating, rounded 12 dip, 16 dip from the edges, max width 960 dip, centered; background black at 55 % with a subtle 1 px white 8 % border): play/pause, previous/next in folder (disabled when there is none), current time, seek slider, total time (click toggles remaining time), volume button (click mutes) + volume slider, subtitles button (opens track menu in phase B; until then cycles subtitle tracks), fullscreen button.
- **Seek slider**: 4 dip track, grows to 6 dip on hover; played part white, buffered part white 35 %, rest white 18 %; chapter ticks; hover shows a time tooltip above the cursor and a thumbnail from `ThumbnailGenerator` (request debounced ~80 ms, show the previous thumbnail until the new one arrives, cancel on leave); click seeks, drag scrubs (seek on drag with `seek_absolute`, keyframe-only while dragging and exact on release if supported by the core; add a core method if needed).
- **Top bar**: gradient from black 60 % to transparent, file title (media title or file name) on the left. Shown and hidden together with the bottom bar.
- **Auto-hide**: show on mouse move, key press or pause; hide after 2 s of no activity while playing, never while paused, while the pointer is over a control, or while dragging. Cursor hides with the controls (only over the client area).
- **Subtitles clear of the bar**: while the control bar is shown (fade-out included, and in Picture-in-Picture), subtitles are lifted so their bottom sits 8 dip above the bar's top edge (mpv `sub-pos`, computed from the bar's real pixel rectangle and the window height, so it follows DPI, resizes, fullscreen and PiP; the settings panel changes only the bar's width, not its height). They return to mpv's normal position once the bar has fully hidden. It applies to text subtitles and to ASS lines placed by their style; ASS lines with an explicit `\pos` are not moved. Nothing is sent to mpv unless the wanted value changes.
- **OSD feedback** (center top, pill): volume level, seek offset ("+5 s"), speed, subtitle/audio track change, "Ripresa da 12:34" (resume) — fades out after 1 s. Large center play/pause glyph that scales and fades on toggle (200 ms).
- **Empty state** (no file): centered lantern-like glyph or the app name in light weight, "Trascina qui un video o premi Ctrl+O", and an "Apri file" button. Open via `IFileOpenDialog` with filters "Tutti i file multimediali", "Video", "Audio", "Tutti i file"; the video and audio filters use the extension lists in `core/src/media/formats.rs`. Drag and drop of files onto the window works in all states (`IDropTarget` or `DragAcceptFiles`; first file opens, the rest are ignored for now).
- **Errors**: unplayable file → OSD message "Impossibile aprire il file" plus the empty state; no modal dialogs.
- **Window title**: "<title> — Lanterna"; "Lanterna" when empty.
- All interface text in Italian for now, centralised in one `strings.rs` module (an i18n step will come later).

## Subtitles

### Automatic translation

When a selected embedded, external or generated text track has a known language and no track is available in the preferred subtitle language (or interface language by default), Lanterna offers to translate it. **No** dismisses the question for that file in the current session. **Don't ask again** suppresses future questions. **Yes, translate** enables **Translate subtitles automatically** in Settings. Turning it on from either place runs any required setup. Cancelling setup turns the option off again. Translation is done on this PC only.

Automatic translation hides the original subtitles until the first translated lines arrive, then selects the translated track. A spinner above the subtitle area shows when the current position is still being translated, including after a seek. The original remains available in the subtitle menu. A manual track selection or stopping the translation restores subtitle visibility and leaves further track choices to the user for that playback.

Saved translations are added when the source track becomes available. With the option on, Lanterna selects the saved translation and translates any missing parts. With it off, the saved track is available in the subtitle menu.

### Translation models

Translation is local only: the online services (and their API keys and credit) no longer exist. Subtitle text never leaves the PC; for translation Lanterna contacts only `127.0.0.1` (its own `llama-server`). The internet is used only to download the models and the engine, after asking. Keys saved by earlier versions are deleted from Windows Credential Manager once, at the first start of this version (logged, no dialog; retried at the next start if the deletion fails).

- **Hardware reading**: once per session, on a background thread, Lanterna reads the graphics card through Vulkan (name, kind, largest device-local memory heap; with several cards, the discrete one with the most memory) and the processor (logical processors, total and available RAM, AVX2). Integrated GPUs count as "no graphics card" for translation; speech recognition keeps its own rule. The card Lanterna chose is the one `llama-server` uses (`GGML_VK_VISIBLE_DEVICES`); on the processor path every GPU is hidden (`-ngl 0 --device none`).
- **Models**, downloaded after a confirmation that lists the sizes and where they are saved: **Hy-MT3 1.8B** ("Light", 1.35 GB) and **Hy-MT3 7B** ("Accurate", 5.15 GB), both Apache 2.0. A Gemma model left by an earlier version is deleted only after the new model has been downloaded and verified (the confirmation says so).
- **Translation model** (Settings ▸ Subtitles): Automatic / Light / Accurate. Light runs on a discrete card with at least 2 GiB, otherwise on the processor when the processor checks pass. Accurate needs a discrete card with at least 7.5 GiB (an "8 GB" card reports slightly less than 8 GiB); below 10 GiB it shows the note that it may slow down while subtitles are being generated. Automatic picks Accurate on a discrete card with at least 10 GiB (room for the speech model and the player), else Light on the card, else Light on the processor, else local translation is unavailable. A choice that does not fit is greyed out, cannot be selected (also through UI Automation) and the row's hint gives the reason (for example "needs a dedicated graphics card with 7.5 GB"); a saved choice that no longer fits acts as Automatic without rewriting the setting.
- **Graphics card** row: information only ("name · size GB", or "No graphics card for AI: translation runs on the processor", or "Checking PC…" while it reads).
- **Processor path**: before any download, it needs AVX2, at least 4 logical processors, at least 4 GiB of RAM and at least 2 GiB available; otherwise nothing is downloaded and the message names the missing requirement (low free RAM is temporary and is not saved). After the download, before the first use, a calibration translates a fixed batch of 10 lines; it passes in 20 s or less. The result (seconds, CPU name, model) is saved and shown in the **Processor check** row ("N s per 10 lines: OK / too slow", with "Run again"; shown whenever the processor path applies, with no film open too). It runs again only if the processor or the model changes or the user asks. A failure turns automatic translation off and asks "Delete the model" (default) or "Keep it"; the file is deleted only after the server has stopped. An interrupted or otherwise failed calibration saves nothing. The graphics card paths are not calibrated.
- **Generated subtitles model**: Automatic keeps its rule; Accurate can be chosen only with a graphics card with at least 2 GiB (the reason is the hint); a saved Accurate that no longer fits acts as Automatic.
- A complete saved translation is served from the cache before any hardware, model or calibration check. The cache does not depend on the model that made it.

## Audio mode

When the file has no real video track (embedded cover art does not count), switch to a compact client area of 440 × 160 DIP. Its width is resizable (minimum 360 DIP), its height is fixed, and changing mode changes only the size, keeping the window position. Remember audio width separately from video geometry. Opening a video again returns to the size fitted to the video.

Show a square cover on the left, or the Lanterna symbol when missing; show the title, "Artist · Album", a seek bar with times, and previous, play/pause, next and volume controls. Controls stay visible, there is no top title bar, and the cursor is never hidden. In fullscreen, center a large cover with title and artist below it and keep the normal bar visible.

Disable Picture-in-Picture, 360 view, seek thumbnails, aspect ratio and screenshots in audio mode: grey out their menu items and make their keys do nothing. SMTC uses Music type with title, artist, album and cover for audio; video keeps Video type.

## Input

| Input | Action |
|---|---|
| Space, K, click on video | Play/pause (single click toggles after the double-click time passes without a second click) |
| Double click on video, F, Enter | Fullscreen toggle |
| Esc | Leave fullscreen (or close an open menu) |
| ← / → | Seek −5 / +5 s (`settings.seek_step_secs`) |
| Shift + ← / → | Seek −1 / +1 frame when paused (`frame-back-step` / `frame-step`), else −60 / +60 s |
| J / L | Seek −10 / +10 s |
| ↑ / ↓, mouse wheel | Volume ± `settings.volume_step` |
| M | Mute |
| [ / ] | Speed −/+ 0.25 (min 0.25, max 4); Backspace resets to 1 |
| PgUp / PgDn | Previous / next chapter |
| N / P | Next / previous file in folder |
| S | Cycle subtitle track (including off) |
| A | Cycle audio track |
| Ctrl+O | Open file |
| Ctrl+S or PrtSc inside the window | Screenshot to `Pictures\Lanterna` (OSD confirms) |
| Q, Ctrl+W | Quit |
| Left-button drag on a 360 video | Look around (see "360 video" below) |
| Ctrl + wheel, Ctrl + Plus / Minus (360 video) | Narrower / wider field of view (x1.1 per step, 30-120 degrees); OSD "Campo visivo N°". The plain wheel stays the volume |
| Ctrl + arrows (360 video) | Turn the view 15 degrees (left/right = heading, up/down = pitch) |
| R (360 video) | Reset the view (animated, 250 ms) |

Window drag: dragging on the video area (not on controls) moves the window when not fullscreen (`WM_NCHITTEST` → `HTCAPTION` is not possible with the disabled child approach; use `SendMessage(WM_NCLBUTTONDOWN, HTCAPTION)` after a drag threshold).

## 360 video

Active when the core reports `projection().is_360()` (metadata, or a manual choice); flat video ignores all of the below. Unsupported projections (cube map, mesh) show the OSD "Proiezione a 360° non supportata" once at load.

- **Drag**: left-button drag past `SM_CXDRAG` turns the view so the scene follows the cursor; degrees per pixel = horizontal field of view / client width (vertical: the implied vertical field of view / client height). The mouse is captured; the cursor is size-all. A click without movement still pauses, a double click is still fullscreen. In Picture-in-Picture the drag moves the window as usual.
- **Inertia**: on release the view keeps turning at the release speed (measured over the last 100 ms; none if the pointer rested for 60 ms), speed decaying exponentially with a time constant of 0.35 s, stopping below 3 degrees per second. It runs on the animation timer, which stops when nothing moves. Any new drag, any key or a reset cancels it.
- **Compass**: round glass widget at the top right (fades with the controls, hidden for flat video and in PiP): a dial that turns opposite to the heading (N = the file's initial direction, E, S, O) and a wedge for the field of view. Clicking it (or R, or the menu entry) animates the view back to the initial one. Redrawn only when the view changes while visible.
- **Menu**: context menu "Video a 360°": Automatico / Attivo / Attivo (180°) / Disattivato (radio, the manual choice for the current file) and "Ripristina vista" (enabled while 360 is active). OSD "Video a 360°" / "Video normale" when the mode changes.
- **Accessibility**: the compass is a UIA button "Ripristina vista" (automation id `Compass`) with value "Direzione N°" and help text "Direzione N°, campo visivo M°". Keyboard rotation, zoom and reset work without the mouse.
- **Debug**: with `--verbose`, the log gets "frame counters" lines (mpv dropped and delayed frames) at drag start and end.

## Persistence

- Window size/position and volume restored from settings on the next launch (add fields to core `Settings` with defaults; keep the settings file backwards compatible).
- Resume, track choice and folder playlist come from the core.

## Phase B (later, separate brief)

Single instance hand-off, SMTC media keys and "now playing", taskbar thumbnail buttons and progress (green while playing, yellow when paused, none when idle, ended, failed or of unknown duration; per-mille value, updated at most every 500 ms), Picture-in-Picture, context menu (tracks, subtitles, speed, aspect ratio, always on top), settings panel, file associations, UI Automation, installer.

## About panel

- **Entry**: last item of the context menu, "Informazioni su Lanterna" (after "Impostazioni..."; no shortcut).
- **Panel**: the settings panel's glass overlay on the right edge (same width, corners, shadow, fade/slide, close button, Esc closes, click outside closes). It shares the overlay slot: opening it closes the settings and vice versa (also Ctrl+, while it is open), and the control bar shrinks the same way (`content_width_px`). Not available in Picture-in-Picture.
- **Content**: the lantern of the empty state (scaled), "Lanterna", "Versione <CARGO_PKG_VERSION>", "Lettore video basato su mpv e FFmpeg.", then two buttons, "Apri le licenze" (opens `licenses\` next to the exe in Explorer through `ShellExecuteW` "open") and "Note sulle terze parti" (opens `THIRD-PARTY-NOTICES.txt` next to the exe; hidden when the file is missing; "Apri le licenze" is hidden when the folder is missing), and the list "Componenti di terze parti": one entry per component line of `licenses\README.txt` (`name version (licence) url`; name, version and the first licence of the parenthesis). Without the file the list shows "Licenze non disponibili". Everything below the header scrolls (wheel, Up/Down, PgUp/PgDn, Home/End).
- **Layout of files**: the installer puts `licenses\` and `THIRD-PARTY-NOTICES.txt` in `{app}`; `windows\build.rs` copies the same two next to the exe in `target\<profile>\` so development builds match.
- **Keyboard**: Tab / Shift+Tab / Left / Right move the focus among close and the buttons, Enter / Space activate, arrows scroll the list.
- **UI Automation**: pane "Informazioni su Lanterna" with the close button, the version text, the invokable buttons and one text item per component.

## Verification required

- `cargo build --release`, `cargo test` (workspace) and `cargo clippy --all-targets` with no warnings.
- Startup timing table with `--measure` (first run, median of 5) for `samples/h264-1080p.mp4` and `samples/hevc10-hdr10-2160p.mp4`, compared with the prototype.
- Real-input checks with `SendInput`-based scripts (based on the scripts of the earlier throwaway prototypes) and DPI-aware window captures opened as images: controls visible over video, auto-hide and reappear, seek click and drag, volume, keyboard table, fullscreen in/out, empty state, drag-and-drop (simulate by launching with a file and by `WM_DROPFILES` if needed), error file, resize. Keep these scripts in `windows/tools/`.
