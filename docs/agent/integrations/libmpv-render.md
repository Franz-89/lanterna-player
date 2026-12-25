---
type: Agent Card
title: libmpv render API
description: How hosts draw video through libmpv's OpenGL render API (macOS, Linux) versus a native child window (Windows): the Player render methods, the render context lifetime, the callbacks, and the per-platform surfaces.
tags: [libmpv, render, opengl, video]
status: active
source_kind: agent-written
timestamp: 2026-12-24T22:12:11+01:00
covers: [core/src/engine/mpv/render.rs, core/src/engine/player/render.rs, core/tests/rendering.rs, core/tests/integration/render.rs]
src_hash: 24fd7c508196
---
PURPOSE: Two ways to put mpv's picture on screen. Windows gives mpv a child window (`wid`, `vo=gpu-next`). macOS and Linux cannot (mpv ignores `wid` on macOS; GTK cannot hand mpv a surface), so they own a GL surface and ask mpv to render into its framebuffer each frame (`PlayerConfig::render_api = true`, `vo=libmpv`). Core exposes that mode as a small, platform-neutral API.
ENTRY: `Player::attach_gl_renderer`, `render_frame`, `render_still` (a screenshot, engine/player/still.rs), `report_swap`, `detach_renderer` (core/src/engine/player/render.rs); `GlRenderContext` (core/src/engine/mpv/render.rs); hosts: linux/src/video/glarea.rs, linux/src/video/offload.rs, macos/Sources/Lanterna/video/{GLRenderer,GLVideoLayer}.swift, macos/ffi/src/player.rs
FLOW:
1. Host creates the player with `render_api = true` (no `wid`). Until a renderer is attached mpv holds the video output back; the file still opens and reports `FileLoaded`.
2. On the GL thread with the context current, before `open`: `attach_gl_renderer(host)` → `GlRenderContext::new` (`mpv_render_context_create`, api type `opengl`, `get_proc_address` → `RenderHost::get_proc_address`, update callback → `RenderHost::on_frame_ready`). Errors: `InvalidArgument` when `render_api` is off or a renderer is attached; `Unsupported` when the libmpv has no render symbols.
3. mpv signals a frame (any thread) → `on_frame_ready` → host only schedules a redraw (never renders, never calls the player, never blocks on the GL thread).
4. Redraw on the GL thread: `render_frame(fbo, w, h, flip_y)` always draws (no new frame → redraws the last; black before any file) and returns `true` when mpv reported a new frame; then the host swaps and calls `report_swap()` (only when `true`). mpv may change GL state, so the host rebinds what it needs.
5. Teardown, GL thread with context current, before `shutdown`: `detach_renderer()` → clears the host, unregisters the update callback (waits for a running one), clears the `active` gate, frees the context. After it returns the host is never called again. Not callable from inside a `RenderHost` callback.
6. `shutdown`/`Drop` frees a forgotten renderer but without a current GL context: always detach first.
DATA:
- `RenderHost` (trait in core/src/engine/player/types.rs): `get_proc_address(name) -> u64` (0 when missing), `on_frame_ready()`, `save_still(still, path) -> bool` (the host draws and writes a screenshot, features/screenshots); the same trait is a foreign trait in macos/ffi (`HostAdapter`).
- `GlRenderCallbacks` (boxed closures) live in `RenderShared { callbacks, active }`; its address is the libmpv context pointer and stays alive until after unregistering.
- `Shared.render` (context slot) and `Shared.render_host` are mutexes; `render` is declared before `mpv` so it drops first.
- Platform runtime settings through `Player::set_mpv_property`/`mpv_property` (text): macOS switches `target-trc`, `target-prim`, `target-peak`, `dither-depth` for HDR on an EDR screen and reads `video-params/gamma` (`macos/Sources/Lanterna/video/HDR.swift`).
- 360 in render mode: the host reads `Player::shown_projection()`/view and projects the picture itself (a second GL pass renders the flat picture offscreen with `flip_y = false`, then the sphere pass draws it); the core view thread then pushes nothing to mpv.
RULES:
- While `Player::edit_pass` gives a pass, the host draws mpv's picture into a texture of the size it says and then runs the pass; the size given to `edit_pass` is the one of the surface, not that of `render_frame` (features/photo-edit-session).
- libmpv requires create, `update`, `render`, `report_swap` and `free` with the GL context current on the calling thread, and the context freed before the `Mpv` handle.
- `render_frame` calls `update()` before `render()`; a bad target (`width`/`height` <= 0 or `fbo` < 0) is `InvalidArgument`; no renderer → `InvalidArgument`.
- `glFenceSync` is answered with a stub that creates nothing and `vd-lavc-dr=no` is set: libmpv 0.40/0.41 leak one fence per rendered frame in render-API mode (mpv issue 17217; with Mesa virgl each fence is a file descriptor and the process dies after about 35 s). Remove only when every shipped libmpv has the upstream fix.
- Panics in host callbacks are caught (`catch_unwind`); the update trampoline takes the `active` lock so it cannot run after `free`.
- The render API renderer (`vo=gpu` code path) ignores mpv's `lut` and `image-lut` (only `gpu-next` honours them) but runs user hook shaders (`glsl-shaders`), which is how log colour conversion reaches macOS and Linux (features/log-video). `core/tests/integration/still.rs` checks the converted pixels on macOS.
GOTCHAS:
- `flip_y`: Linux `GtkGLArea` and macOS `CAOpenGLLayer` framebuffers arrive upside down for GL, so the host passes `true`; offscreen 360 targets and the Linux dmabuf path pass `false`.
- A render-mode file needs audio to load without a renderer in tests (the 360 samples include a silent track for this).
- Windows never uses this API: `wid` + `gpu-next`; its 360 view is a GLSL shader inside mpv (`glsl-shader-opts` pushed by the view thread).
- Linux default path is `GtkGLArea` (`linux/src/video/glarea.rs`); `LANTERNA_VIDEO=offload` draws into GBM/dmabuf buffers shown through `GtkGraphicsOffload` (`offload.rs`, `dmabuf/`), falling back to the GL area when anything fails.
- Tests: `core/tests/integration/render.rs` (render mode without renderer, runtime property set, projection without shader, `renderer_needs_render_api_mode`, and on macOS an offscreen CGL context test for render/detach/shutdown); `core/tests/rendering.rs` (Windows only, visible window, d3d11, HDR and shader-cache checks, not run in CI).
CHANGE: new render parameter (e.g. another API) → `RenderFns` + `GlRenderContext` in core/src/engine/mpv/render.rs and the Player method; mirror it in macos/ffi/src/player.rs and both hosts. New mpv option the display needs → host calls `set_mpv_property`. Verify with `cargo test -p lanterna-core --test integration render -- --test-threads=1`.
SEE: features/log-video, integrations/libmpv-api, integrations/uniffi-bridge, system/threading, features/video-output, features/video360, features/hdr
