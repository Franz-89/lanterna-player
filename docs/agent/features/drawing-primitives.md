---
type: Agent Card
title: Drawing primitives and animation
description: How the interface is drawn over the video on each platform (Direct2D and DirectComposition, Core Graphics and Core Animation layers, GTK snapshot with Cairo textures), plus the shared animation and widget model.
tags: [draw, animation, widgets, direct2d, coregraphics, gtk, windows, macos, linux]
status: active
source_kind: agent-written
timestamp: 2026-12-20T15:19:48+01:00
covers: [windows/src/draw.rs, windows/src/draw/**, windows/kit/src/draw.rs, windows/kit/src/draw/**, macos/Sources/Lanterna/draw/**, linux/src/draw.rs, linux/src/draw/**]
src_hash: 4e091804137e
---
PURPOSE: everything over the video (bar, OSD, glyph, tooltip, panels, empty state, audio cover) is custom drawn, not native controls, so one design (glass surfaces, honey accent, hairline rims) reproduces on three platforms and costs almost nothing while playback runs. This card is the drawing toolkit and the animation model; what is drawn where belongs to the feature cards.
ENTRY: Windows `Ui` (windows/src/draw.rs: geometry, widgets, state) + `Scene` (windows/src/draw/scene.rs: compositor layers, `present`) over kit `Gfx`/`Canvas`/`Panel` (windows/kit/src/draw/gfx/). macOS `GlassLayer`/`RimLayer`, `PanelPaint` (macos/Sources/Lanterna/draw/). Linux `Painter` (linux/src/draw/paint.rs) + `raster` textures, drawn by `controls/layer`.
FLOW:
1. State changes mark a part dirty (Windows `bar_dirty`, `empty_dirty`, `settings_dirty`, `tooltip_dirty`, `orient_dirty`; Linux `Layer::queue_draw` only when something is visible; macOS needsDisplay per view). Layout and input work without a device.
2. Windows: `App::flush` → `Scene::present(ui)` redraws only dirty parts (`empty_state`, `audio`, `controls`, `orient`, `feedback`, `working`, `preview`, `settings`) then `Gfx::commit`. The device (Direct3D 11 hardware, WARP fallback; Direct2D; DirectComposition) is created at the first commit that needs pixels.
3. Each floating surface is a `Glass`: `back` visual owns transform/opacity (fade, slide, scale), `front` owns the changing pixels, so a changing label, playhead or thumbnail never repaints the glass. A `Panel` is a visual with a lazily allocated, content-sized surface; it paints through `Canvas` (dip units).
4. `Canvas::glass` = nested offset shadow silhouettes (ambient + contact), smoke tint, light wash, dark inner line, rim brighter at the top. No blur of the video behind: the tint keeps text readable and costs no frames. Same recipe: macOS `GlassLayer` (layers painted once per size, retained), Linux `raster::glass` (Cairo, once, cached as `gdk::Texture`).
5. Linux: Cairo draws only the static pieces (glass panels, icons, medallion, lantern, face) into textures keyed by `Key` (size, tint, scale) in a `Cache`; each frame only places texture nodes and text through `GtkSnapshot`. Path fills, gradient masks and group effects cost an offscreen GPU pass per frame, repeated at video frame rate, so they are avoided.
6. Animation: `Animator` (windows/kit/src/draw/anim.rs, linux/src/draw/anim.rs) runs time-driven items per `Target` (`Controls`, `Osd`, `Glyph`, settings/`Panel`, `Hover(WidgetId)`, `ViewReset`) with cubic ease-out; the owner arms a UI timer / frame-clock callback only while `is_active()`, so an idle player never wakes. `settle` (damped overshoot) is for spatial properties only, opacity stays monotonic; `pulse` for the spinner. macOS uses Core Animation instead: `Motion` (macos/Sources/Lanterna/theme/Motion.swift) plays the same curves on a layer.
7. Widgets: Windows kit `Widget`/`WidgetId`/`Kind` (button, slider, label, text button) + `hit_test`, `track_segments` (chapter ticks), slider geometry; the bar and empty state share them. Linux has the same model in controls/model.rs + layout.rs; macOS in controls views (SliderView, IconButton, HoverControl).
DATA: no persistence. Fonts: Windows `Fonts::for_language` builds the text-format set per UI language (family pick from `UI_FONTS`/`ICON_FONTS`, locale = language code; icon font Segoe Fluent / MDL2 code points); Linux uses the system UI font through Pango; macOS the system font and SF Symbols.
CONTRACT: colours, radii, shadows, font sizes and durations come from the theme (shared/theme/theme.toml + per-platform theme files, features/theme); drawing code never hardcodes a value that two platforms share.
RULES:
- Nothing runs while idle: no periodic redraw, timers only during animations.
- Geometry is in dip (Windows) / logical px (Linux) / points (macOS); only names ending `_px` are physical pixels; hairlines are one physical pixel (`Canvas::hairline`).
- A language change rebuilds text formats and clears cached text widths (`refresh_text_formats`).
- Severity icons use different shapes (triangle, disc) so meaning never depends on colour (features/osd).
GOTCHAS:
- Windows `Ui.prompts` (windows/src/series/prompts.rs) holds the skip pill and the next-episode card: two extra `Glass` layers drawn in `Scene::prompts` at every present while shown, hit first by `Ui::hit` (`WidgetId::is_prompt`), laid out above the bar by `Ui::layout_prompts`.
- Windows `Canvas::glass` is for the retained backing only (`Glass::back`); changing content goes into `front`.
- Linux Cairo is the raster fallback only for static parts; do not move per-frame content (time labels, playhead) into textures.
- macOS has no separate widget layer in `draw/`: slider, buttons, glyph, OSD are views in controls/ (features/controls-bottom-bar, features/osd); `draw/` holds the glass recipe and the side-panel painting helpers (fills, strokes, focus ring, text boxes, scroll thumb, close button).
- Windows draw also hosts empty-state and primary-button drawing in kit `draw/controls.rs` (lantern, honey face, switch, stepper) shared with settings controls.
- The window frame and dialog drawing are elsewhere (features/window-management, features/dialogs).
CHANGE: new shared look (surface, control) → implement in kit `Canvas`/`controls.rs`, mirror in linux `paint.rs`/`raster.rs` (and add its `Key` if cached) and in macOS GlassLayer/PanelPaint with the same numbers. New animated thing → add a `Target` in both `anim.rs` files, drive it from the owner's timer, add a Motion curve on macOS. Verify: windows/kit draw/anim/tests.rs, draw/widgets/tests.rs, windows/src/draw/tests.rs, linux draw/anim/tests.rs.
SEE: features/theme, features/controls-bottom-bar, features/osd, features/panels-scaffold, features/empty-state, features/audio-mode, features/accessibility, features/video-render-windows
