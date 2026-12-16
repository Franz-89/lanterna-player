# Lanterna for macOS — specification (phase 4)

The macOS player: a native Swift + AppKit app built on `lanterna-core`, reached through UniFFI bindings. Same product as the Windows app ([windows-app-spec.md](windows-app-spec.md)): same layout, behaviour, shortcuts, startup goals and the same in-window visual identity (colours, shapes, sizes, animations, the amber lantern), so Lanterna is recognisable on both systems. What belongs to the system follows macOS: traffic-light buttons at the top left, the menu bar, native fullscreen, standard menus, Mac shortcuts and the system font. This is production code: structure it in modules, no debug leftovers.

## Goals and limits

- Same functions as the Windows app, and the same startup speed: warm-cache first frame in the same range as Windows (~230 ms for 1080p).
- Two layers: the window frame and the system integration are pure Mac (traffic lights, menu bar, native fullscreen, `NSMenu` menus, Mac shortcuts, trackpad gestures); everything Lanterna draws over the video (bars, seek bar, OSD, centre glyph, empty state, settings panel, PiP bar) reproduces the Windows design from `windows/src/theme.rs` and `windows/src/ui/` (chosen 2026-12-16).
- When speed and look conflict, speed wins, but the look is never neglected: prefer the cheaper effect that still looks finished (for example a static tint instead of a live blur if the blur costs frames or startup time).
- Visual changes made on the Windows app (layout, sizes, colours, animations, new controls) are reviewed as they arrive and brought to the Mac with the same values; only the parts listed under "Mac differences" below are adapted.
- macOS 14 or later, Apple Silicon first. Intel and a universal build are decided in 4.C (distribution).
- Do not change `core/` for macOS needs unless unavoidable (the render context chosen in 4.0 is such a case): the Windows side edits it in parallel and every core change must be carried to the other branch. When a core change is unavoidable, keep it small, platform-neutral and covered by core tests, and say so in the PR.
- Anti-goals: a Windows-style window frame or Windows controls on the Mac; an in-window look that drifts from the Windows app; a startup slower than the Windows app; a binary Xcode project that cannot be merged or built from the command line.

## Approaches considered for video output

| | `wid` + `vo=gpu-next` + `gpu-context=macvk` | libmpv render API (OpenGL) |
|---|---|---|
| How | mpv draws into an `NSView` we hand it (Vulkan through MoltenVK onto a Metal layer) | We own a `CAOpenGLLayer` and ask mpv to render each frame into it (what IINA does) |
| Core | Unchanged: `PlayerConfig.wid` already exists and is what Windows uses | Needs a render-context API through the FFI and frame callbacks into Swift |
| HDR | Possible (Metal, EDR) | Yes, through a 16-bit float EDR `CAOpenGLLayer` (step 4.B) |
| Risk | Newer path in mpv; overlay blur over a Metal layer to be checked | Proven, but deprecated API and more code |

- **Decision (step 4.0, 2026-12-16): the render API.** mpv handles `wid` only on X11, Windows and Android; on macOS 0.42 ignores it and opens its own window. The render API passed blur, live resize, native fullscreen and input; measurements are in the plan. HDR is shown through an EDR `CAOpenGLLayer` since 4.B (see HDR below). The `wid` rows of the table below are kept for the record.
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
- `macos/build.sh [debug|release]`: builds `lanterna-ffi` for `aarch64-apple-darwin`, runs `uniffi-bindgen` to generate Swift, runs `swift build`, and assembles `macos/build/Lanterna.app` (`Info.plist`, icon, executable, ad-hoc signature). A release build then runs `tools/bundle-libmpv.py` (see Phase 4.C); `--no-bundle` / `--bundle` override the default (debug builds do not bundle). The app loads libmpv from `LANTERNA_MPV_DLL` if set, else from `Contents/Frameworks/libmpv.2.dylib`; only a debug build falls back to the Homebrew copy (`/opt/homebrew/lib/libmpv.2.dylib`).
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
- `InputMapping.swift` (pure key map, scroll and pinch trackers, track cycling), `InputController.swift` (keys, clicks, window drag, wheel, trackpad gestures to commands; activity for auto-hide stays in `Controls/`), `WindowMemory.swift` (saved frame and volume in the core settings).
- `Theme.swift`: sizes, radii, durations, fonts, colours in one place. `Strings.swift`: all interface text (Italian for now, String Catalog later).

## Interface

Dark, minimal, quiet. The video is the interface; controls appear only when needed. In-window elements use the Windows values below (dips on Windows = points on macOS), drawn with Core Animation layers / AppKit views; `Theme.swift` mirrors `windows/src/theme.rs` constant by constant, with the same names in camelCase, so later Windows changes can be ported line by line.

### Visual identity (shared with Windows)

- **Palette**: dark smoke glass with white text and one warm accent. Text white .98, dim text .76, icons .97 (disabled .37; the subtitles icon turns amber `WARM` with a 1.6-radius dot 13 below the centre while subtitles are on), hover white .13 with a 1 px white .16 border, pressed .23, focus ring amber (1, .83, .52), slider rest white .22 / buffered .34 / played .98, top gradient black .77 / .64 / .30 / 0 at stops 0 / .24 / .68 / 1, thumbnail placeholder black .32, play medallion white .16 with the rim, accent amber `WARM` (1, .76, .39) and its glow (1, .53, .12, .24), button white .085 with border .16, selected segment white .22, settings panel (.045, .052, .073, .91). Video background black.
- **Glass** (bar, message capsule, centre symbol, seek tooltip; one shared layer, `GlassLayer`, painted once per size change and retained): tint (.047, .055, .079) at alpha .68 (bar, symbol) or .78 (message, tooltip); white wash alphas .16 / .045 / 0 / .055 at stops 0 / .24 / .68 / 1; inner 1 pt black .15 stroke; 1 px rim with white alphas .61 / .26 / .11 / .30 at the same stops; soft shadow reaching 16 pt and shifted 4 pt down. No blur of the video.
- **Type**: the system font (SF Pro) in the Windows sizes: body 13, small 12, title 16 semibold, OSD 16, empty-state name 34 light, hint 14; times with monospaced digits.
- **Icons**: SF Symbols in the Windows sizes (bar 16, play/pause 20, centre 30, chevrons 12): `play.fill`, `pause.fill`, `backward.end.fill`, `forward.end.fill`, `speaker.wave.3.fill` / `.2` / `.1` / `speaker.slash.fill` (same thresholds: ≥ 67, 34–66, < 34, muted or ≤ 0.5), `captions.bubble`, `arrow.up.left.and.arrow.down.right` / `arrow.down.right.and.arrow.up.left`, `xmark`, `chevron.left` / `chevron.right`, weight medium so their stroke matches Segoe Fluent.
- **Motion**: ease-out cubic everywhere; controls fade in 220 ms / out 240 ms with an 11 pt slide on the settling curve (`p + 1.55 p^3 (1 - p)`, applied to motion only, never to opacity), hide after 2 s idle; hover 120 ms; OSD in 150 / hold 1000 (errors 4000) / out 250 ms, sliding 5 pt while it fades; centre glyph 260 ms; settings panel 260 ms with a 30 pt slide on the settling curve; a scrubbed position is held 1200 ms while the player catches up. Animations run only while something moves.
- **App icon**: the Windows icon design (dark rounded square, amber lantern with cream flame and radial glow), redrawn at 1024 px on the macOS icon grid for `Lanterna.icns`; the Windows `.ico` stops at 256 px, so it is not upscaled.

### Mac differences

- Window frame: standard macOS window with traffic lights, `fullSizeContentView` and a transparent title bar (Windows: dark title bar with Mica).
- Menus: the menu bar plus a native `NSMenu` context menu with the Windows entries (Windows also uses its native menu).
- Fullscreen: native, in its own Space. Keyboard focus ring drawn only for keyboard navigation, as on Windows.
- Shortcuts use ⌘ where Windows uses Ctrl (table below).

### Elements

- **Bottom bar**: floating glass capsule, max width 960, height 60, 16 from the window edges, padding 12, gap 4. Left: previous (36), play/pause (40, with a medallion: white .16 disc and the rim; the play symbol is shifted 1 pt right), next (36), 8 gap, elapsed time (54 × 24, right-aligned, bright). Centre: seek bar with 8 gap on each side. Right: total time (62 × 24, dim; click toggles remaining time shown as "−m:ss"), 8 gap, mute (36), volume slider (84 wide), subtitles (36, menu of the tracks), fullscreen (36). Hover and pressed fills are capsules (radius half the height). Previous/next disabled without a folder neighbour. The bar sheds controls as it narrows: below 640 pt of bar width the volume slider, below 432 previous, next and mute, below 308 both times; it never goes below 176.
- **Seek bar**: custom view; track 4 pt growing to 6 on hover/press, fully rounded, rest → buffered → played; knob a circle in the played colour with a black .28 shadow, radius 3.5 at rest growing to 6 on hover/press; hit height 28; chapters split the track into segments with a 2 pt gap; disabled at 50 % alpha without a duration. Tooltip 14 pt above the bar, centred on the cursor, kept 8 pt inside the window, max width 232, floating-glass tint (.047, .055, .079, .78), radius min(18, height / 2), padding 7: with a thumbnail (208 wide, max 118 high, aspect kept, radius 11 = radius minus padding, 1 px white .16 hairline) a 32 pt caption row under it, otherwise only the 32 pt caption with width = text width + 32; caption 13 pt semibold, white .98, centred; placeholder black .32 until the thumbnail arrives; glass look on the card (white wash alphas .16 / .045 / 0 / .055 at stops 0 / .24 / .68 / 1, inner 1 pt black .15 stroke, 1 px rim with the same stops and white alphas .61 / .26 / .11 / .30, soft shadow 4 pt down reaching 16 pt). Thumbnail request debounced 80 ms, previous thumbnail kept, cancelled on exit; click seeks, drag scrubs (keyframe seeks while dragging, exact on release).
- **Volume slider**: 84 × 4, grows to 6 on hover, same colours and knob, no buffered part; empty when muted.
- **Top area**: 96 pt gradient (black .77 / .64 / .30 / 0), fading with the controls. The traffic-light buttons sit in it at their standard position (they fade with the controls while playing); the title (16 semibold, white .98, a 1 pt black .65 drop shadow, ellipsis) starts after them instead of at x 24.
- **Auto-hide**: show on mouse move, key press or pause; hide after 2 s without activity while playing, never while paused, while the pointer is over a control, while dragging, or while a menu or the settings panel is open. The cursor hides with the controls (`NSCursor.setHiddenUntilMouseMoves`).
- **OSD**: floating-glass capsule 20 pt below the top (54 when the title would run into it), height 44, padding 20 per side, max width 520, 16 pt semibold text; slides 5 pt down while fading in; volume, seek offset ("+5 s"), speed, track changes, "Ripresa da 12:34". Centre play/pause glyph: glass circle of 80 in a 128 area with a 30 pt icon, over 260 ms scaling from .78 to 1.10 (settling curve) while its opacity falls as 1 − p².
- **Empty state**: the lantern drawn like Windows (`windows/src/ui/empty.rs`): a 448 × 320 block centred in the window; the lantern in a 224 × 224 area, scaled .55–1 so it fits short windows and leaves room for the error pill above the lens; two radial glows (`warmGlow` r 110 at y 111; warm at .26, r 50 at y 99); amber bow (22 × 26, stroke 2.6), 42 × 53 lens (radius 10) with an amber gradient wash (cream, warm, warm, honey) and a 2 pt amber stroke, a cream highlight bar 2 × 23 at .6, a hot core (11 × 25 cream capsule with a 5 × 18 white capsule and a radial glow r 31), 50 × 9 amber capsule caps at y 67 and 121; "Lanterna" 36 light at y 142; the hint "Trascina qui un video o premi ⌘O" in dim 14 at y 190; the "Apri file" button (154 × 44 amber capsule with the same gradient and a hairline rim, folder symbol and 13 semibold ink label, 40 above the block bottom; pressed shrinks by 2 × 1). `NSOpenPanel` (non-modal) filtered to video types. Drag and drop of files onto the window in every state (first file opens; a thin amber outline shows while dragging).
- **Settings panel** (done, step 16): the same in-window panel as Windows, opened and closed with ⌘, (menu "Impostazioni…"; the context menu entry comes with that menu); Esc or a click outside closes it (the click does nothing else). A glass layer (shared `GlassLayer`, radius 24) 360 wide, inset 12 from the right, top and bottom, over the video; padding 24, header 76 with the 16 semibold title and a 36 pt close button, rows 78 (switch rows 64), controls 40 tall with radius 15, switches 46 × 26 (amber when on). Rows in order: preferred audio language and preferred subtitle language (steppers with chevrons; ten languages and "Nessuna", an unknown current language listed first), subtitles Automatico / Sempre / Mai (segmented), remember position and hardware decoding (switches with a hint), seek step 5 / 10 s and volume step 2 / 5 / 10 % (segmented), then the footnote "Solo la lingua audio cambia dal prossimo video." The rows scroll when the window is short. Keys while open: Tab / Shift-Tab and Up / Down move the focus, Left / Right change the value, Space and Return activate, Esc closes; other keys keep their meaning. While it is shown the bar, tooltip, messages and compass lay out in the width left of the panel ((360 + 12) × progress is taken; the bar never goes below the minimum bar), the bar dims to 1 − .58 t and the empty state to 1 − .5 t, and auto-hide is paused. Every change goes to the core's `update_settings` at once (language preferences from the next video, hardware decoding and position memory immediately) and is written to `settings.toml`. The panel is built the first time it opens, never at launch. Files: `Controls/SettingsModel.swift` (rows, layout, keys, mapping to `Settings`; pure, tested), `SettingsPanelView.swift` (drawing, pointer, accessibility), `SettingsController.swift` (open / close, animation, routing).
- **Errors**: unplayable file → the same OSD pill with "Impossibile aprire il file" (held 4 s, no red), plus the empty state; no modal alerts.
- **Window title** (used by Mission Control and the Window menu): "<title>", "Lanterna" when empty.
- **Menu bar** (4.A: the base; 4.B: complete): Lanterna (About, Impostazioni… ⌘,, Hide, Quit ⌘Q); File (Open… ⌘O, Open Recent from 4.B, Close ⌘W); Riproduzione (play/pause, skip, chapters, speed, next/previous file); Audio (tracks, volume, mute); Sottotitoli (tracks, Add subtitle file…); Video (fullscreen ⌃⌘F, screenshot, aspect ratio from 4.B); Finestra; Aiuto. Menu items show the shortcuts below.
- **Menus, 4.B (step 17)**: one model (`MenuModel.swift`) describes the submenus as plain data; the menu bar and the right-click menu are both built from it (`MainMenu.fill`), and `MenuModelTests` check its structure. Submenus are filled when they open (`menuNeedsUpdate`), so start-up builds none. Audio > "Traccia audio" and Sottotitoli (checkmark on the current track, "Disattivati", "Carica sottotitoli…"); Riproduzione > "Velocità" (0,5× 0,75× Normale 1,25× 1,5× 2×, check on the current one; the bracket keys still step by 0,25); Video > "Rapporto d’aspetto" (Automatico, 16:9, 4:3, 21:9, 1:1, via `set_aspect_override`, kept across files) and "Video a 360°"; Finestra > "Sempre in primo piano" (window level `.floating`; like Windows it is not remembered across launches); File > "Apri recenti" (the system recent list, `NSDocumentController`: up to 10 existing files, newest first, "Cancella menu"; also shown by the Dock and Finder; a file is added once it has loaded, one second later, never in a `--measure` run). Subtitle delay and size are not in the menus (Windows has none). Right-click or control-click on the video opens the context menu: Traccia audio, Sottotitoli, Velocità, Rapporto d’aspetto, Video a 360°, separator, Sempre in primo piano, Picture-in-Picture, separator, Apri…, Impostazioni… (the Windows order); it does not open during a 360 drag.

### Accessibility (VoiceOver)

Done in step 18 (the Windows equivalent is `windows/src/uia.rs` and `app/uia_bridge.rs`, same names).
- Every control of the bar is a real view and an accessibility element with role, Italian label and state: previous / next file, play (label switches Riproduci / Pausa), elapsed time (static text, value "1:23"), total (button, label Durata or Tempo rimanente, value the time; a press toggles), mute (Disattiva audio / Riattiva audio), subtitles (value "attivi" / "disattivati"), fullscreen (Schermo intero / Esci dallo schermo intero). Buttons answer the VoiceOver press; disabled ones report it. Frames are the views' own, so they are in screen space (the bar's flipped coordinates need no care; the settings panel's drawn parts convert by hand).
- The seek bar is an `AXSlider` in seconds (min 0, max the duration, value the position) with the value description "1:23 di 4:56". Increment / decrement seek by the seek step of the settings (like the arrow keys, with the "+5 s" message); setting the value seeks exactly. The volume slider is in percent (0 to 100, description "50 per cento", 0 when muted); increment / decrement use the volume step. Both are `SliderView`s (`onAccessibilityStep`, `onAccessibilitySet`, `accessibilityMaximum`, `accessibilityValueText`).
- The controls stay in the accessibility tree while they are faded out (the fade only changes opacity). While VoiceOver is running (`NSWorkspace.isVoiceOverEnabled`) auto-hide keeps the controls shown (`AutoHide.Situation.assistiveTechnology`), because VoiceOver has no pointer to wake them; in addition, assistive focus landing on a control shows them (`onAccessibilityFocus`).
- The video area is an element (`VideoAreaView`, group, role description "video") labelled "Video: <title>", first in reading order, covering the window and taking no pointer. It exists only while a file is open; the empty state's button is "Apri file" (an element). The title text fields of the top bar are not exposed (the video area carries the title).
- OSD messages are also announced: `NSAccessibility.post(.announcementRequested)` with medium priority (`Announcer`). While the volume slider is dragged only the final value is announced. Windows has no live region for them.
- Verified by `Tests/LanternaTests/AccessibilityTests.swift` (roles, labels, values, states, frames against `convertToScreen`, increment / decrement / set value, announcements, auto-hide). Not verified: a real VoiceOver session and the live tree from another process (the scripts have no accessibility permission).

## Input

| Input | Action |
|---|---|
| Space, K, click on video | Play/pause (single click acts after the double-click interval passes without a second click) |
| Double click on video, F, Return, ⌃⌘F, green button | Fullscreen toggle (in Picture-in-Picture: back to the window) |
| Esc | Leave fullscreen, or Picture-in-Picture |
| I, Video > Picture-in-Picture | Picture-in-Picture on / off |
| ← / → | Seek −5 / +5 s (`settings.seek_step_secs`) |
| ⇧← / ⇧→ | One frame back / forward when paused, else −60 / +60 s |
| J / L | Seek −10 / +10 s |
| ↑ / ↓, mouse wheel | Volume ± `settings.volume_step` |
| Trackpad two-finger horizontal scroll | Seek proportionally to the scroll distance (OSD shows the offset); vertical scroll changes volume |
| Trackpad pinch | Pinch out enters fullscreen, pinch in leaves it (on 360 video it zooms instead) |
| Drag on a 360 video | Look around, with inertia (see "360 video"); the window is not dragged |
| ⌘ + scroll / trackpad pinch (360 video) | Narrower / wider field of view (×1.1 per notch, 30–120°); OSD "Campo visivo N°". The plain wheel stays the volume |
| ⌘+ / ⌘− (360 video) | Narrower / wider field of view |
| ⌥ + arrows (360 video) | Turn the view 15° (left/right = heading, up/down = pitch). Not ⌃ + arrows: Mission Control uses them for spaces |
| R (360 video), compass click, Video > Video a 360° > Ripristina vista | Reset the view (animated, 250 ms) |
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

## Picture-in-Picture (4.B, step 20)

- **Choice**: a compact always-on-top window, as on Windows, not the system's native Picture-in-Picture. Native PiP (`AVPictureInPictureController` with `ContentSource(sampleBufferDisplayLayer:playbackDelegate:)`, macOS 12+; Apple, AVKit documentation) plays only what an `AVSampleBufferDisplayLayer` shows, so every decoded frame would have to leave mpv's OpenGL render API (a GPU read-back and copy into `CMSampleBuffer`s), the HDR/EDR and the 360 passes would have to be redone on that path, and the PiP window would be the system's, with its own controls instead of the Windows glass bar. The small window reuses the layer, the renderer and the controls as they are: no second render context, no copy.
- **Same window, restyled** (`PlayerWindow.enterPip` / `leavePip`): the one `PlayerWindow` becomes compact instead of moving the video to a second window. It keeps the title bar style but loses close / minimise / zoom (buttons hidden, mask `[.titled, .resizable, .fullSizeContentView]`), gets level `.floating` and `collectionBehavior` `[.canJoinAllSpaces, .fullScreenAuxiliary]` (visible on every Space and over fullscreen apps), and is placed by `PipGeometry`: 400 pt wide with the video's shape, 16 pt from the bottom right corner of the usable area on the first opening; later openings in the same session reuse the last place if it is still on a screen. Resizing is the system's own edge and corner drag, locked to the video's shape (`contentAspectRatio`, minimum 240 pt wide). A 360 video is not locked (shown as 16:9 at first). Another file while compact keeps the width and the bottom right corner and follows the new shape.
- **Controls**: `BarMode.pip`, the Windows PiP bar: 48 pt tall, at most 240 wide, 8 pt from the bottom, with Restore (`pip.exit`), play/pause and Close (`xmark`); no title, no times, no compass; the message sits 8 pt from the top. The bar shows while the pointer is inside the window (also when another app is active: a tracking area with `.activeAlways`; the first click is not lost either) and hides a moment after the pointer leaves, or after the usual idle time while a pause is not holding it. The settings panel closes when PiP starts and does not open while compact. "Sempre in primo piano" is shown checked and disabled while compact.
- **Leaving**: Restore, I, Esc, F / Return / double click on the video, the fullscreen menu entry or ⌃⌘F, and the Picture-in-Picture menu entry all return to the window as it was (frame, level, buttons). Starting from fullscreen first leaves fullscreen, and Restore goes back into it. Close closes the window, which quits the app, as on Windows. The window frame remembered at quit is the one before PiP.
- **Tests**: `PipGeometryTests` (placement, aspect, clamping, refit, reopening), `PipBarLayoutTests`, the menu and key tests.

## 360 video

Same behaviour as Windows (`docs/windows-app-spec.md`, "360 video"); only the way the picture is projected and the shortcuts differ.

- **Projection**: the core detects the projection and keeps the view (`Player.projection()`, `view()`, `rotateView`, `zoomView`, `setView`, `resetView`, `initialView(projection:)`; `PlayerListener.onProjectionChanged` after a menu choice; `MediaInfo.projection` at load). With `render_api = true` the core sets no shader: the libmpv OpenGL render API uses mpv's old renderer, which rejects the shader's `//!TYPE DYNAMIC float` parameters. Instead `SpherePass.swift` projects: while the projection is 360, mpv renders the flat picture into an offscreen texture at the video's size (capped at the GL maximum), and the layer draws it through a GLSL 150 port of `core/shaders/equirect.glsl` (same parameters and maths; first eye of stereo files). The texture is recreated only when its size changes, mpv renders only when it announced a new frame (a view change alone reuses the texture), and view changes redraw the layer also while paused. Flat video keeps the single pass. The offscreen texture is 8-bit, or 16-bit float while the HDR output is on (below), so HDR 360 video is shown in EDR too.
- **Compass**: 56 pt glass circle, 16 pt from the top right of the video, hidden for flat video, fading and sliding with the controls; wedge for the field of view, ticks every 30°, N/E/S/O turning with −yaw (N amber), centre dot, hover fill, click resets the view. Accessibility label "Ripristina vista", value "Direzione N°, campo visivo N°". Redrawn only on view or hover changes (`Controls/CompassView.swift`, geometry in `View360.swift`).
- **Drag**: the press that passes the drag threshold looks around instead of moving the window (also in fullscreen); the maths and the inertia (τ 0.35 s, stop below 3°/s, cap 600°/s, none if the pointer rested 60 ms) are those of `windows/src/look360.rs` (`Look360`). Inertia and the reset run on a display link that exists only while they move.
- **Menu**: Video > "Video a 360°": Automatico / Attivo / Attivo (180°) / Disattivato (radio, for the current file), separator, "Ripristina vista" (R, enabled while 360 is active). OSD "Video a 360°" / "Video normale" when the mode changes; "Proiezione a 360° non supportata" once at load for cube maps and meshes.
- **Window**: as on Windows, only the first size follows the video's aspect ratio; for a 360 video the window does not keep that ratio afterwards (`PlayerWindow.setAspectLocked`), because the perspective view fills any shape.

## HDR

- **When**: an HDR video (mpv's `video-params/gamma` is `pq` or `hlg`) on a screen with EDR headroom (`NSScreen.maximumPotentialExtendedDynamicRangeColorComponentValue` > 1). Otherwise the 8-bit SDR path is unchanged and mpv tone-maps HDR down as before. The pure decisions are in `HDR.swift` (`HDRPolicy`, tested).
- **Layer**: the EDR layer asks for a 16-bit half-float pixel format (`kCGLPFAColorFloat`, `kCGLPFAColorSize` 64), sets `wantsExtendedDynamicRangeContent` and the colour space `displayP3_PQ`. The OpenGL context stays the one made from the 8-bit format (the layer's buffer follows the format the layer asks for: verified `GL_FLOAT`, 16 bits per channel), so mpv's renderer is never recreated. A layer's format is fixed, so switching output replaces the layer (`VideoView.replaceLayer`, one transaction).
- **mpv options** (set at runtime through `Player.setMpvProperty`): EDR `target-trc=pq`, `target-prim=display-p3`, `target-peak` = headroom x 100 nits (macOS maps 100 nits of PQ to SDR white), `dither-depth=no` (mpv cannot see the float buffer and would dither to 8 bits); SDR puts the four back to `auto`. Display P3 is the gamut of Apple's EDR screens: mpv maps wider BT.2020 colours itself instead of leaving them to be clipped.
- **When it is decided**: the colours are known only once mpv has decoded the first frame (not at `FileLoaded`). After a file loads, the first new frame triggers a query of `video-params/gamma` on a background queue. The draw renders the frame as usual (mpv's video thread waits for that render, and so does a property read), then waits up to 30 ms for the answer: when the output stays (SDR files, or HDR after HDR) the frame is shown in that same draw; when it changes, the frame is replaced by black, mpv's options are set, the layer is replaced and mpv redraws the frame in the new output. No SDR flash before an HDR picture. Without an EDR screen there is no query at all.
- **Screens**: `NSWindow.didChangeScreenNotification` and `NSApplication.didChangeScreenParametersNotification` re-run the decision with the new headroom (moving to or from an EDR screen, HDR switched on or off in System Settings); full screen keeps the same screen and output.
- **Measured** (2026-12-16, MacBook Pro XDR screen, headroom 16 potential, 1.2 at rest, ~7.2 while the EDR picture shows): warm first frame of the 4K HDR sample ~207 -> ~240 ms (one extra layer and render when switching to EDR), SDR 1080p unchanged (~217 ms). A PQ test pattern with known levels (grey 5/20/50/100 nits, BT.709 colours inside BT.2020) captures within 2 levels of the Display P3 values expected for 100 nits = SDR white; the old path showed the same greys at 47/88/129/163.

## Persistence

- Window frame (core `WindowGeometry`, in AppKit global screen coordinates in points, rounded; `maximized` means zoomed) and volume restored on the next launch; resume, track choice and folder playlist come from the core.
- The settings file lives in `~/Library/Application Support/Lanterna` and is never shared with Windows. A saved frame that is no longer at least half visible on a connected screen, or is smaller than the minimum size, is ignored and the default size is used.
- 4.A uses the settings defaults; there is no settings window until 4.B (the TOML file can be edited by hand).
- All interface text is Italian, including menu items AppKit would otherwise name (Nascondi Lanterna, Esci da Lanterna, Finestra…), defined in `Strings.swift`; the move to a String Catalog and to the system language comes with the i18n step shared with Windows.

## Phase 4.B (later)

Complete menus and the right-click menu (tracks, subtitles, speed, aspect ratio, float on top), Open Recent, Now Playing and media keys (`MPNowPlayingInfoCenter`, `MPRemoteCommandCenter`), Picture-in-Picture with the I key (built, see above), Dock menu.

## Phase 4.C (in progress)

- **libmpv in the bundle (step 21, done)**: `macos/tools/bundle-libmpv.py <app>` copies libmpv and the whole closure of its non-system dylibs (`otool -L` recursively, skipping `/usr/lib` and `/System`; 50 dylibs, about 63 MB in `Contents/Frameworks`) from Homebrew, once per real file (symlink names such as `libavcodec.62.dylib` become symlinks), rewrites every install name and dependency to `@rpath/<name>`, drops Homebrew rpaths, adds `@executable_path/../Frameworks` to the executable, then signs each dylib and the app ad hoc. It fails on a missing dependency, two different libraries with one name, or any leftover non-system path. Start-up is unchanged (h264 1080p median first frame 226 ms before, 223 ms after). The bundled copy is the Homebrew build (GPL, see licences in phase 5); it is arm64 only, like the app. Libraries mpv loads with `dlopen` at runtime are not followed by `otool`; none are needed for playback so far.

Still to do: Intel or universal build, file type associations (`CFBundleDocumentTypes`), Developer ID signing, notarization, DMG.

## Verification required

- `macos/build.sh release` with no warnings; `cargo test` and `cargo clippy --all-targets` in `macos/ffi` with no warnings; `swift test` for the pure logic (time formatting, input mapping, auto-hide timing, seek-gesture maths).
- The core still passes `cargo test -p lanterna-core -- --test-threads=1` on macOS.
- Startup table with `--measure` (first run, median of 7 warm) for `samples/h264-1080p.mp4` and `samples/hevc10-hdr10-2160p.mp4`, compared with the Windows numbers in the plan.
- No CI for `macos/` yet: every check runs on the development Mac, which has a screen and can grant screen recording and accessibility permissions to the scripts.
- Real-input checks with window captures (`screencapture -l <window id>`) opened as images: controls over video, auto-hide and reappear, seek click and drag, volume, keyboard table, fullscreen in/out, empty state, drag and drop, error file, resize. Scripts that drive input (CGEvent) go in `macos/tools/`.
