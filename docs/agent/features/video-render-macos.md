---
type: Agent Card
title: Video render (macOS)
description: macOS video output: libmpv render API into a CAOpenGLLayer, EDR/HDR switching, video view hosting, cover art and artwork generation.
tags: [macos, video, hdr, opengl]
status: active
source_kind: agent-written
timestamp: 2026-12-25T18:39:23+01:00
covers: [macos/Sources/Lanterna/video/**, macos/Tests/LanternaTests/video/**]
src_hash: 675404136a8c
---
PURPOSE: draw mpv frames on macOS with the render API (no mpv window), keep HDR videos in extended dynamic range (EDR) on capable screens, and supply cover art for audio files and artwork for Now Playing.
ENTRY: macos/Sources/Lanterna/video/VideoRenderer.swift `makeVideoRenderer` (called in app/Startup.swift off the main thread); GLRenderer (`LanternaGLRenderer`), GLVideoLayer, VideoView (created in app/AppDelegate.swift), CoverArtLoader (AppDelegate `covers`), ArtworkGenerator.shared, LibMpv.path.
FLOW:
1. Startup: `makeVideoRenderer()` finds `LanternaGLRenderer` by name (so only GLRenderer.swift carries the OpenGL deprecation). `attach(player:)` makes the CGL context (GL 3.2 core, 8-bit) and calls `player.attachGlRenderer(host:)`; must run before `Player.open`.
2. `VideoView.show(renderer:)` adds `GLVideoLayer` (a `CAOpenGLLayer`, not asynchronous) as sublayer; `onFrameReady` (RenderHost callback from mpv threads) marks `frameReady` and `setNeedsDisplay` on main.
3. `GLVideoLayer.draw` → `player.renderFrame(fbo, w, h, flipY: true)` into the layer's framebuffer. For 360 (`shownSphere()`: the projection only for a sphere, nothing for a flat frame) mpv renders the flat picture into `SpherePass`'s offscreen texture (`SpherePass.sourceSize`, using `Projection.eac` for GoPro MAX) only when a new frame arrived, then the pass draws the perspective view (features/video-360).
4. HDR: `fileLoaded(hasVideo, headroom)` marks colours unknown; the first frame triggers `checkColour` on `colourQueue` (reads `video-out-params/gamma`, the picture after the video filters; `logColorsChanged()` repeats the check when the log colour conversion has changed in mpv's output) → `decide` → `HDRPolicy.output(gamma, headroom)`. EDR → set mpv `target-trc=pq`, `target-prim=display-p3`, `target-peak=<headroom*100 nits, 101..10000>`, `dither-depth=no`; SDR → all `auto`. Pixel format changes (8-bit ↔ 16-bit float) → `onLayerChange` → `VideoView.replaceLayer` swaps the layer in one transaction.
5. `VideoView` observes screen changes (`didChangeScreen`, `didChangeScreenParameters`) → `screenChanged(headroom:)`; headroom is the screen's `maximumPotentialExtendedDynamicRangeColorComponentValue`.
6. Screenshots the app draws (`GLRenderer+Still.swift`, features/screenshots): on main, into an 8-bit framebuffer.
7. 3D models: `onFileLoaded` calls `modelShown(true)`: colour state is reset and an EDR output goes back to SDR (mpv's SDR options on `colourQueue`, then `onLayerChange` swaps the layer; the one CGL context keeps the GL objects). `GLVideoLayer.draw` asks `GLRenderer.drawModel` first: it makes the `ModelRenderer` (macos/ffi/src/model_render.rs) on the first model, draws into the layer's framebuffer and skips mpv, the colour check and the sphere pass; false (no model open) falls through. `modelShown(false)` frees the scene buffers; the renderer stays.
8. A moving model (`modelIsAnimating`) → `onModelAnimating` → `VideoView` runs a `CADisplayLink` that sets the layer dirty; nothing runs at rest. A renderer or scene failure → `onModelFailure` once per model (features/model3d-app).
9. Shutdown: `detach()` frees the model renderer and the sphere pass and the render context with the GL context current, before `Player.shutdown`.
DATA: `ColourOutput` (`sdr`, `edr(peakNits)`), `ColourCheck` state machine (decided, unchecked, querying, switching, switched) under `frameLock`.
CONTRACT: core Player render API (`attachGlRenderer`, `renderFrame`, `detachRenderer`, `mpvProperty`, `setMpvProperty`, `shownProjection`, `view`) through the UniFFI bridge; `RenderHost.getProcAddress` resolves GL symbols with `dlsym` on OpenGL.framework. `LANTERNA_MPV_DLL` overrides `LibMpv.path`; else the bundled `Contents/Frameworks/libmpv.2.dylib`; debug builds fall back to Homebrew, release never does.
RULES:
- Never call mpv from `onFrameReady` (libmpv forbids it): the colour query runs on `colourQueue`.
- While colours are pending or the output switches (`colourPending`), frames are rendered but not shown, so an HDR video never flashes SDR; `waitForColour(timeout: 0.03)` bounds the wait on the main thread.
- A paused video keeps its old picture while a log colour conversion is put in place, since mpv applies the hook at once and the retag only with the frame it decodes again: `holdPicture` (`ControlsController.setLogColors`) makes `GLVideoLayer.canDraw` refuse for the layer on screen, which keeps its contents (stretched on a resize). `releasePicture` runs after the command, whatever its result, behind the colour check, so a layer swapped for EDR or SDR draws first; the hold also ends on a new file, a model, playback resuming and after `holdLimit` (2.5 s). While held, `drawUnseen` renders each announced frame off screen and reports the swap, or mpv's video thread would make the change late. A playing video is never held.
- No EDR screen (headroom ≤ 1) → no colour check at all; mpv tone-maps HDR down.
- Layer is opaque; `needsDisplayOnBoundsChange = true` because every draw gets a fresh buffer.
- `VideoView` and `VideoAreaView` take no pointer events (`hitTest` nil). `VideoAreaView` only gives VoiceOver one group element named after the file.
- `CoverArtLoader`: embedded picture, else `cover|folder|front|albumart` image next to the file (core ThumbnailGenerator.coverArt), decoded ≤ 1600 px with orientation; generation counter drops stale answers.
- `ArtworkGenerator`: one shared `ThumbnailGenerator` (one libmpv instance), `MissCache` (256) remembers files without picture.
- A photo's picture can turn HDR or back with no file load: `hdrPictureChanged(shown:)` waits for the new transfer curve, then `decide`; leaving HDR waits `HDRPolicy.captureGrace` (features/hdr-photos).
- Photo editor: while the bridge's `EditPassSource` gives a pass, `EditPassDrawer` has mpv draw into a texture (16-bit float on the EDR layer) and draws it into the layer with the changes.
GOTCHAS:
- Apple marks OpenGL as obsolete, but mpv's render API on macOS uses it.
- Context is made from the 8-bit pixel format; the EDR layer asks for the float format, so one context serves both.
- mpv's video thread waits for each frame to be rendered; property reads on it can stall up to mpv's 200 ms timeout if frames are held back.
- Tests: macos/Tests/LanternaTests/video (HDRTests for `HDRPolicy`, ArtworkGeneratorTests for `MissCache`, PictureHoldTests for the hold).
CHANGE: HDR policy → HDR.swift + HDRTests; new render behaviour → GLVideoLayer.draw/GLRenderer; cover sources → core thumbnails `coverArt`. Verify: `swift test` in macos/ (needs the Rust FFI build). `GLPassParityTests` prints what `CGLChoosePixelFormat` gives (accelerated, any, Apple software renderer), then compares `SpherePass` and `EditPassDrawer` with the passes of `core::gl_pass` through `SphereGlPass` and `EditGlPass`; with no GL context it is reported as skipped. `EditPassDrawer.prepare(pass:float:)` takes the edit data directly for that test.
SEE: features/gl-passes, features/playback-engine, features/video-render-windows, features/video-render-linux, features/video-360, features/audio-mode, features/thumbnails, features/media-session, integrations/libmpv-render, integrations/uniffi-bridge, features/hdr-photos
