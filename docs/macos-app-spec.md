# Lanterna for macOS — specification (phase 4)

The macOS player: a native Swift + AppKit app built on `lanterna-core`, reached through UniFFI bindings. Same product as the Windows app ([windows-app-spec.md](windows-app-spec.md)): same layout, behaviour, shortcuts and startup goals, but every element uses the materials and components a Mac user expects (blurred materials, SF Symbols, system font, traffic-light buttons, native fullscreen, standard menus). This is production code: structure it in modules, no debug leftovers.

## Goals and limits

- Same functions as the Windows app, and the same startup speed: warm-cache first frame in the same range as Windows (~230 ms for 1080p).
- It must feel like a Mac app, not a Windows port: native window chrome, menu bar, Mac shortcuts, trackpad gestures.
- When speed and look conflict, speed wins, but the look is never neglected: prefer the cheaper effect that still looks finished (for example a static tint instead of a live blur if the blur costs frames or startup time).
- Visual changes made on the Windows app (layout, sizes, colours, animations, new controls) are reviewed as they arrive and brought to the Mac where they fit, translated to native materials rather than copied pixel for pixel.
- macOS 14 or later, Apple Silicon first. Intel and a universal build are decided in 4.C (distribution).
- Do not change `core/` for macOS needs unless unavoidable (the render context chosen in 4.0 is such a case): the Windows side edits it in parallel and every core change must be carried to the other branch. When a core change is unavoidable, keep it small, platform-neutral and covered by core tests, and say so in the PR.
- Anti-goals: an app that imitates Windows visuals; a startup slower than the Windows app; a binary Xcode project that cannot be merged or built from the command line.

## Approaches considered for video output

| | `wid` + `vo=gpu-next` + `gpu-context=macvk` | libmpv render API (OpenGL) |
|---|---|---|
| How | mpv draws into an `NSView` we hand it (Vulkan through MoltenVK onto a Metal layer) | We own a `CAOpenGLLayer` and ask mpv to render each frame into it (what IINA does) |
| Core | Unchanged: `PlayerConfig.wid` already exists and is what Windows uses | Needs a render-context API through the FFI and frame callbacks into Swift |
| HDR | Possible (Metal, EDR) | No (OpenGL is deprecated on macOS, 8-bit) |
| Risk | Newer path in mpv; overlay blur over a Metal layer to be checked | Proven, but deprecated API and more code |

- **Decision (step 4.0, 2026-12-16): the render API.** mpv handles `wid` only on X11, Windows and Android; on macOS 0.42 ignores it and opens its own window. The render API passed blur, live resize, native fullscreen and input; measurements are in the plan. HDR through an EDR `CAOpenGLLayer` is tried in 4.B. The `wid` rows of the table below are kept for the record.
- Pass criteria for `wid`: warm first frame within ~15 % of the Windows app (226 ms 1080p, 290 ms 4K HDR); a blurred overlay renders correctly above the video; live resize and native fullscreen without black frames or crashes; mouse and keys can be kept away from mpv (below). If it fails any of these and the render API passes, the render API is chosen: it needs an `mpv_render_context` wrapper in `core/src/mpv.rs`, which is then an unavoidable core change (platform-neutral, tested, called out in the PR and brought to the Windows branch).
- Input stays with the app, as on Windows (`WS_DISABLED` container): `VideoView` and any subview mpv adds return `nil` from `hitTest(_:)`, so the window and the overlay views receive every mouse, key and gesture event. The core already sets `input-default-bindings=no` and `input-vo-keyboard=no`; the prototype also confirms mpv does not move, resize or retitle the window.

## Project layout

- Everything macOS lives in `macos/`. Nothing in the root `Cargo.toml`, `Cargo.lock` or `core/` changes, so merges from the Windows branch stay clean.
- `macos/ffi/`: Rust crate `lanterna-ffi` with its own `[workspace]` (own `Cargo.lock`, target dir `macos/ffi/target/`), depending on `lanterna-core` by path and on `uniffi`. It builds a `staticlib` for the app and a `uniffi-bindgen` binary for generating Swift. It wraps the core:
  - plain data (`PlaybackState`, `MediaInfo`, `Track`, `Chapter`, `EndReason`, `SeekPrecision`, `Settings`, `WindowGeometry`, `SubtitleMode`) as UniFFI records/enums: mirror types with `From` conversions, or `uniffi::remote` where it works;
  - `Player` as a UniFFI object holding `Arc<lanterna_core::Player>`, exposing the core commands one to one;
  - the listener as a foreign trait implemented in Swift, adapted to `lanterna_core::PlayerListener`;
  - `ThumbnailGenerator`, `Settings::load/save`, `default_dirs`, `os_language`. The thumbnail generator gets its own `MpvLib::load` of the same path: `dlopen` is reference-counted, so the second load is cheap and returns the library already mapped, and the core needs no accessor;
  - one error type mapped from `CoreError`.
- `uniffi` pinned to one exact version in `macos/ffi/Cargo.toml`; the Swift bindings are generated by that same version. Built for `aarch64-apple-darwin` only until 4.C.
- `macos/Package.swift`: SwiftPM package. Targets: a C module for the generated header and modulemap that links the static library, a Swift target with the generated bindings (`LanternaCore`), the app executable (`Lanterna`), and a test target.
- Generated files (header, modulemap, Swift bindings) are written by the build script and are not versioned.
- `macos/build.sh [debug|release]`: builds `lanterna-ffi` for `aarch64-apple-darwin`, runs `uniffi-bindgen` to generate Swift, runs `swift build`, and assembles `macos/build/Lanterna.app` (`Info.plist`, icon, executable, ad-hoc signature). Until 4.C the app loads libmpv from Homebrew (`/opt/homebrew/lib/libmpv.2.dylib`), overridable with `LANTERNA_MPV_DLL`; from 4.C it loads the copy inside `Contents/Frameworks/`.
- `macos/build/`, `macos/.build/` and `macos/ffi/target/` are ignored by git.

## Startup (must match Windows)

- `--measure` flag prints a `LANTERNA_TIMING` line (window visible, file loaded, first frame, in ms from process start) to stdout and `timings.log`, same format as Windows.
- At the start of `main`, on background threads and in parallel with AppKit: create the player (the core loads libmpv), attach the renderer and open the first file (`Startup`); open a CoreAudio output unit and a VideoToolbox session once, to pay their one-time costs early (`Prewarm`). The window is ordered front before the run loop starts.
- Window background black from the first frame, dark appearance forced on the player window (`NSAppearance.darkAqua`), no white flash, no title text drawn by the system.
- Never block the main thread on mpv. Core listener callbacks arrive on the core's event thread; hop to the main thread (`DispatchQueue.main.async`, coalescing state updates so at most one is pending).

## Architecture inside `macos/Sources/Lanterna`

- `main.swift` / `AppDelegate.swift`: arguments (`Lanterna [file] [--measure]`), `application(_:open:)` for files opened from Finder or `open -a`, menu bar, app lifecycle. One window; opening a file while running reuses it.
- `PlayerController.swift`: owns the FFI `Player`, receives listener callbacks, publishes state to the views.
- `PlayerWindow.swift`: `NSWindow` with `fullSizeContentView`, transparent title bar, hidden title, traffic lights that fade with the controls, `contentAspectRatio` set from the video size, minimum size, initial size fitting the video to ~70 % of the screen's visible frame (once known; no jump if the user already resized), native fullscreen (`toggleFullScreen`, its own Space).
- `VideoView.swift`: a layer-backed `NSView` hosting a `CAOpenGLLayer` subclass that asks the core's render context to draw each frame (mpv's update callback marks the layer for display). It never draws controls and returns `nil` from `hitTest(_:)`.
- `Controls/`: overlay views above the video view: bottom bar, top title area, OSD, center play/pause glyph, empty state, seek bar.
- `Input.swift`: key, mouse, scroll and gesture mapping to commands (table below), activity tracking for auto-hide.
- `Theme.swift`: sizes, radii, durations, fonts, colours in one place. `Strings.swift`: all interface text (Italian for now, String Catalog later).

## Interface

Dark, minimal, quiet. The video is the interface; controls appear only when needed. Same structure as Windows, native materials:

- **Bottom bar**: floating, rounded 12 pt, 16 pt from the edges, max width 960 pt, centred; `NSVisualEffectView` with the HUD material (dark, blurred, tinted by the video beneath) and a subtle 1 px border. Contents: play/pause, previous/next in folder (disabled when there is none), current time, seek bar, total time (click toggles remaining time), volume button (click mutes) + volume slider, subtitles button (menu with the tracks), fullscreen button. Icons are SF Symbols; times use the system font with monospaced digits.
- **Seek bar**: custom view (the system slider has no chapters or previews). 4 pt track growing to 6 pt on hover; played part white, buffered white 35 %, rest white 18 %; chapter ticks; hover shows a time tooltip and a thumbnail from the core's thumbnail generator (request debounced ~80 ms, keep the previous thumbnail until the new one arrives, cancel on exit); click seeks; drag scrubs with keyframe seeks and an exact seek on release.
- **Top area**: gradient from black 60 % to transparent with the traffic-light buttons and the title (media title or file name) next to them. Shown and hidden together with the bottom bar.
- **Auto-hide**: show on mouse move, key press or pause; hide after 2 s without activity while playing, never while paused, while the pointer is over a control, while dragging, or while a menu is open. The cursor hides with the controls (`NSCursor.setHiddenUntilMouseMoves`).
- **OSD**: centred pill near the top (same blurred material): volume, seek offset ("+5 s"), speed, track changes, "Ripresa da 12:34"; fades out after 1 s. Large centre play/pause glyph that scales and fades on toggle (200 ms).
- **Empty state**: app name or lantern glyph in a light weight, "Trascina qui un video o premi ⌘O", and an "Apri file…" button. `NSOpenPanel` filtered to video types. Drag and drop of files onto the window in every state (first file opens).
- **Errors**: unplayable file → OSD "Impossibile aprire il file" (held 4 s, like Windows, so it can be read) plus the empty state; no modal alerts.
- **Window title** (used by Mission Control and the Window menu): "<title>", "Lanterna" when empty.
- **Menu bar** (4.A: the base; 4.B: complete): Lanterna (About, Settings… ⌘, from 4.B, Hide, Quit ⌘Q); File (Open… ⌘O, Open Recent from 4.B, Close ⌘W); Riproduzione (play/pause, skip, chapters, speed, next/previous file); Audio (tracks, volume, mute); Sottotitoli (tracks, Add subtitle file…); Video (fullscreen ⌃⌘F, screenshot, aspect ratio from 4.B); Finestra; Aiuto. Menu items show the shortcuts below.

## Input

| Input | Action |
|---|---|
| Space, K, click on video | Play/pause (single click acts after the double-click interval passes without a second click) |
| Double click on video, F, Return, ⌃⌘F, green button | Fullscreen toggle |
| Esc | Leave fullscreen |
| ← / → | Seek −5 / +5 s (`settings.seek_step_secs`) |
| ⇧← / ⇧→ | One frame back / forward when paused, else −60 / +60 s |
| J / L | Seek −10 / +10 s |
| ↑ / ↓, mouse wheel | Volume ± `settings.volume_step` |
| Trackpad two-finger horizontal scroll | Seek proportionally to the scroll distance (OSD shows the offset); vertical scroll changes volume |
| Trackpad pinch | Pinch out enters fullscreen, pinch in leaves it |
| M | Mute |
| [ / ] | Speed −/+ 0.25 (0.25–4); ⌫ resets to 1 |
| PgUp / PgDn (fn↑ / fn↓) | Previous / next chapter |
| N / P | Next / previous file in folder |
| S / A | Cycle subtitle track (including off) / audio track |
| ⌘O | Open file |
| ⌘⇧S | Screenshot to `~/Pictures/Lanterna` (OSD confirms) |
| ⌘W / ⌘Q | Close window / quit |

- Bare Q does not quit (Mac convention; Windows keeps it).
- Dragging the video area (not controls) moves the window when not fullscreen (`performDrag(with:)` after a small threshold, so clicks still toggle pause).

## Persistence

- Window frame (core `WindowGeometry`, in AppKit global screen coordinates in points, rounded; `maximized` means zoomed) and volume restored on the next launch; resume, track choice and folder playlist come from the core.
- The settings file lives in `~/Library/Application Support/Lanterna` and is never shared with Windows. A saved frame that is no longer at least half visible on a connected screen, or is smaller than the minimum size, is ignored and the default size is used.
- 4.A uses the settings defaults; there is no settings window until 4.B (the TOML file can be edited by hand).
- All interface text is Italian, including menu items AppKit would otherwise name (Nascondi Lanterna, Esci da Lanterna, Finestra…), defined in `Strings.swift`; the move to a String Catalog and to the system language comes with the i18n step shared with Windows.

## Phase 4.B (later)

Complete menus and the right-click menu (tracks, subtitles, speed, aspect ratio, float on top), Open Recent, Now Playing and media keys (`MPNowPlayingInfoCenter`, `MPRemoteCommandCenter`), Picture-in-Picture with the I key (native PiP needs `AVSampleBufferDisplayLayer`, which mpv does not draw into: research first; fallback, as on Windows, a borderless 400 pt window floating on all Spaces with a compact bar: back to the window, play/pause, close), settings window (native Settings window opened with ⌘,; same contents as the Windows settings panel), Dock menu, VoiceOver labels and an accessible seek bar (`NSAccessibilitySlider`).

## Phase 4.C (later)

libmpv and its dependencies inside the bundle (relinked to `@rpath`), Intel or universal build, file type associations (`CFBundleDocumentTypes`), Developer ID signing, notarization, DMG.

## Verification required

- `macos/build.sh release` with no warnings; `cargo test` and `cargo clippy --all-targets` in `macos/ffi` with no warnings; `swift test` for the pure logic (time formatting, input mapping, auto-hide timing, seek-gesture maths).
- The core still passes `cargo test -p lanterna-core -- --test-threads=1` on macOS.
- Startup table with `--measure` (first run, median of 7 warm) for `samples/h264-1080p.mp4` and `samples/hevc10-hdr10-2160p.mp4`, compared with the Windows numbers in the plan.
- No CI for `macos/` yet: every check runs on the development Mac, which has a screen and can grant screen recording and accessibility permissions to the scripts.
- Real-input checks with window captures (`screencapture -l <window id>`) opened as images: controls over video, auto-hide and reappear, seek click and drag, volume, keyboard table, fullscreen in/out, empty state, drag and drop, error file, resize. Scripts that drive input (CGEvent) go in `macos/tools/`.
