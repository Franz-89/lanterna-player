---
type: Agent Card
title: Video render (Linux)
description: Linux video output in GTK4: GtkGLArea default path, optional Wayland dmabuf offload path with automatic fallback.
tags: [linux, video, gtk, wayland]
status: active
source_kind: agent-written
timestamp: 2026-12-25T18:39:23+01:00
covers: [linux/src/video/**, linux/src/video.rs]
src_hash: cfabdcb49b03
---
PURPOSE: show libmpv frames in a GTK4 window with the render API, by default through a `GtkGLArea`, optionally as dmabuf textures GTK can hand to a Wayland compositor without a copy.
ENTRY: linux/src/video.rs `VideoView::new`, `set_player`, `release`, `redraw`, `new_file`, `set_video_size`, `set_model_error_handler`; backends `glarea::GlAreaView`, `offload::OffloadView`; GL lookup linux/src/video/gl.rs; player created in linux/src/app/startup.rs `create_player` (`render_api = true`).
FLOW:
1. `VideoView::new` picks the backend: `LANTERNA_VIDEO=offload` → `use_offload`, anything else → `use_glarea` (default).
2. GLArea: renderer attaches once the area is realized and the player is set (whichever is last); mpv's frame signal (its own threads) becomes `queue_render` on the main loop; the `render` handler asks the core to draw into the framebuffer GTK bound; the renderer is detached before the area's GL context goes away.
3. Offload: `setup` checks the display is Wayland, makes an own GL context from the window surface, allocates a ring of GBM buffers (`dmabuf/gbm.rs`), imports them as EGL images/GL textures (`dmabuf/egl.rs`), tests the chain once with a black buffer; mpv draws into the next free target (`dmabuf/targets.rs`), GTK shows it as `GdkDmabufTexture` in a `GtkPicture` inside `GtkGraphicsOffload`.
4. Any offload failure (setup or after frames) is reported once from the main loop → `Inner::fall_back` prints `video offload unavailable (...)`, switches to GLArea, keeps file and position; the video track is re-selected (`restore_video`) because freeing mpv's renderer turns video off.
5. `Hooks` give the backends: `new_frame`, `attached` (player may open files; `attached_once` stops a re-attach from re-opening), `failure`, `video_size` (offscreen size for the 360 pass), `generation` (a failed 360 pass retries for each new file), `model_error` (the renderer of a 3D model failed; the app shows the open error once).
6. Screenshots the app draws (`still.rs`, features/screenshots): both backends register a handler on `VideoFrame` (`set_still_handler`) that makes their context current and draws off screen.
7. 3D model: when `Player::model()` is Some, both backends draw it with `video/model.rs::ModelPass` (core `GlRenderer`) instead of mpv: GLArea into GTK's framebuffer, offload with `draw_flipped` into the dmabuf (first row on top). The renderer is made on the first model draw with the context current and deleted in `release` with it current; a render with no model calls `clear_scene` (mesh and textures freed, renderer kept). The mesh is uploaded once per scene (identity by `Weak::ptr_eq`, so the pass does not keep the model alive); the textures arrive through a `TextureStream` whose wake only sets `redraw_pending` and queues a redraw from weak refs, and each render polls it until empty. The first good frame of a model calls `Hooks::new_frame`. A renderer failure clears to black and goes to `Hooks::model_error` once per model.
8. While the model animates (`model_is_animating`: inertia, turntable, reset) `keep_ticking` runs an `add_tick_callback` on the area (GLArea) or the `VideoFrame` (offload) that calls `model_tick(model_mode::seconds())` and redraws; it removes itself when the animation ends. Nothing else draws at rest.
DATA: `Backend` enum (None, GlArea, Offload); `VideoFrame` custom widget wraps the child and sizes it.
CONTRACT: core `Player::attach_gl_renderer`, `render_frame`, `report_swap` (features/playback-engine); `gl.rs` answers mpv's GL symbol lookups from the same API as GTK's context (GLX on X11 when GTK uses it, EGL otherwise).
RULES:
- The model pass never calls mpv; a model frame is not reported as an mpv swap (`report_swap`).
- On a CPU rasterizer (`gl::is_software_renderer` on `GL_RENDERER`: llvmpipe, softpipe, software) the GLArea path sets the `SOFTWARE_RENDERER_OPTIONS` mpv options (glarea.rs) before attaching: `fbo-format=rgba8` (with the default 16-bit float buffer about one start in 25 under llvmpipe drew black frames for the whole run) and `scale`/`dscale`/`cscale=bilinear` (mpv's default upscaler draws dark lines on pictures and video enlarged from about 300%, its downscaler on pictures of about 2400x1600 or more, and the default chroma scaler sometimes leaves a 360 photo green with a per-pixel hatch). A real graphics card keeps mpv's defaults. Not applied on the offload path.
- GTK sets the viewport of the GLArea only on a resize and `render` reads the size of its buffer from it, so `render` puts the framebuffer and the viewport back after every draw: mpv leaves those of the last picture it drew, which is the offscreen one of a pass.
- libgbm and all EGL extensions are resolved at run time; the binary starts where they are missing and the GLArea path is used.
- Everything in dmabuf lives on the main thread; GTK may drop a texture on another thread, which only lowers the buffer use count, and the buffer is freed on main later.
- A buffer is reused only after GTK released every texture made from it and the compositor finished reading (sync files in `targets.rs`).
- The 360 sphere pass is core's `gl_pass::SpherePass` (features/gl-passes) behind the wrapper in `view360/sphere.rs`: `render` is core `prepare`, mpv's draw into the framebuffer `prepare` returns, then core `draw`. The wrapper keeps what is the app's: `Rows::Either`, RGBA8, one eye (`first_eye_only`), one new try after a failure for each file generation (`sync_generation`), and the offscreen picture freed for a flat video. A failed pass is logged (`lanterna: 360 view: ...`) and the flat picture is drawn.
- Photo editor: while `Player::edit_pass` is `Some`, `EditPassGl` (edit_pass.rs, over core's `gl_pass::EditPreviewPass`) has mpv draw offscreen and draws that picture over the target with the changes, in both video paths; the core pass saves and restores the GL state GTK relies on and makes no GL call on a frame that changes nothing. A failure frees the pass until the session ends.
GOTCHAS:
- No HDR handling: mpv defaults only (macOS has EDR, Windows none).
- Offload needs a Wayland session; on X11 it refuses and GLArea is used.
- Offload is opt-in by env var only; nothing selects it automatically.
- Tests: linux/src/video/dmabuf/tests.rs; `render_sphere_png` helper reuses the 360 test renderer.
CHANGE: new backend behaviour → keep the `Hooks` contract in video.rs; fallback rules in `Inner::fall_back`. Verify: `cargo test -p lanterna-linux` (needs GL/libmpv, headless limits apply). `video/gl_test.rs` makes a surfaceless EGL context (llvmpipe in CI, GL 3.2 core and ES 3.0; without one the checks skip locally and fail when `CI` is set); `video/gl_passes.rs` draws a synthetic picture through this app's sphere pass and core's edit pass and compares the pixels with the reference pictures in `core/tests/fixtures/gl_pass/linux` (at most 3 a channel, at most 0.2 percent of the pixels off by more than 1; `LANTERNA_UPDATE_GOLDEN=1` rewrites them from the desktop flavour), and checks the GL state each pass gives back (see features/gl-passes); the new, reference and difference pictures go to `LANTERNA_GL_PARITY_OUT`.
SEE: features/gl-passes, features/playback-engine, features/video-render-windows, features/video-render-macos, features/video-360, features/audio-mode, integrations/libmpv-render, system/build-linux
