---
type: Agent Card
title: OpenGL passes over mpv's picture
description: The sphere pass of 360 video and the edit preview pass of the photo editor as core code on glow, and the checks that draw them on a real or software GL context.
tags: [opengl, glow, sphere, edit-preview, parity, llvmpipe]
status: active
source_kind: agent-written
timestamp: 2026-12-26T11:20:35+01:00
covers: [core/src/gl_pass.rs, core/src/gl_pass/**, core/tests/gl_passes.rs, core/tests/fixtures/gl_pass/**, macos/ffi/src/gl_pass.rs]
src_hash: 13bc42a0555e
---
PURPOSE: one implementation of the passes a macOS or Linux host runs on its GL context over the flat picture mpv renders (360 projection, photo-editor preview), replacing a copy per app. Linux draws with them (wrappers `linux/src/view360/sphere.rs` and `linux/src/video/edit_pass.rs`); macOS draws with them too, through `macos/ffi/src/gl_pass.rs` and the wrappers `SpherePass.swift` and `EditPassDrawer.swift`.
ENTRY: `gl_pass::SpherePass::new(get_proc, Rows)` (`.with_max_side(n)` changes the cap), `prepare(video, Format) -> Offscreen`, `draw(&SphereUniforms, target, size, flip)`; `gl_pass::EditPreviewPass::new(get_proc)`, `prepare(&EditPass, Format)`, `draw(&EditPass, target, size, flip)`. All `unsafe`, context current.
FLOW:
1. Host: `prepare` sizes the offscreen picture (`video360::offscreen::texture_size`, capped at 8192 unless the host calls `with_max_side` (macOS passes `i32::MAX`) and at GL_MAX_TEXTURE_SIZE, read once when the program is built; `sphere_source_size` gives a cubemap its strip size) and returns the framebuffer mpv draws into, not flipped. A call that finds the program built, the picture of the wanted size and format and (edit) the curves shown makes no GL call, so a frame that changes nothing costs nothing here.
2. Host: mpv renders the flat picture into `Offscreen::fbo`.
3. Host: `draw` saves all GL state (`state::SavedState`), cleans the switches (`set_clean`), draws one triangle with the shader of `video360::shader` (sphere) or `image::edit::edit_pass_glsl` (edit), restores the state.
DATA: pass objects own their glow context, program, VAO, offscreen texture and framebuffer, curve texture. `is_broken` after a failed build or incomplete framebuffer; `retry` clears it.
CONTRACT:
- `Rows::BottomUp` builds the shader without `uFlip` (desktop only; ES always has it, `draw` sets it 0); `Rows::Either` takes `flip` per draw (a target whose first row is the top, such as a dmabuf).
- `Format::Rgba16f` offscreen for an EDR layer; an ES context without a float colour extension gives an incomplete framebuffer ⇒ `prepare` is an `Err`.
- Edit curves: RGBA16 on desktop, RGBA8 on ES, uploaded when the `Arc` of `EditPass::curves` changes.
- `SphereUniforms` (`video360/shader.rs`) holds the values; `first_eye_only` true when mpv already cropped one stereo eye (Linux), false when the shader crops (macOS).
- Test inputs: `sphere_checks`, `edit_checks`, `edit_pass_for_checks`, `CHECK_CELLS` (public so that the three test hosts draw the same cases).
- macOS: `macos/ffi/src/gl_pass.rs` exposes `SphereGlPass`, `EditGlPass` (its `prepare` asks the core player for the edit pass) and the check lists to Swift; the wrappers keep a failure for the session (`broken`) and tell the layer when the offscreen picture is new (`isEmpty`); the check lists and `EditGlPass.prepareCheck` are for `GLPassTests`.
RULES:
- Every value a shader works out must be finite, also on the side of a branch that is not taken: some drivers (virgl) work out both sides and blend them, and an infinite one (a power of 1.0 / 0.0) turned what was brighter than white black.
- Every method that makes or draws something puts back the GL state it changed (a draw also puts back what `set_clean` forced); mpv's render context and the toolkit share the context.
- The Rust passes never call out while holding a lock; the ffi wrappers hold their own mutex only around the pass.
GOTCHAS:
- The first row of the offscreen framebuffer is the top of the picture: mpv draws it unflipped, and the shader reads v = 0 there.
- llvmpipe and Apple's GL are the only evidence besides this PC's GPU: no real Mac or Linux GPU driver, no dmabuf, no GtkGLArea or CAOpenGLLayer sharing the context with mpv.
CHANGE: shader inputs → `video360/shader.rs` (`SphereUniforms`), `sphere.rs`, the three heads in `core/shaders/`; edit pass → `edit.rs` and `edit_pass_glsl`. Verify: `cargo test -p lanterna-core --test gl_passes` (Windows, real GPU), Linux `cargo test video::gl_passes` (needs Mesa EGL, `CI` set makes a missing context a failure; compares with `core/tests/fixtures/gl_pass/linux/*.png`, `LANTERNA_UPDATE_GOLDEN=1` rewrites them), macOS `swift test --filter GLPassTests` (compares with `core/tests/fixtures/gl_pass/macos/*.png`, same tolerance and `LANTERNA_UPDATE_GOLDEN=1`); pictures of the comparisons: CI artifact `gl-parity-*`.
SEE: features/video-360, features/photo-edit-session, features/model3d-view, features/video-render-linux, features/video-render-macos, integrations/uniffi-bridge
