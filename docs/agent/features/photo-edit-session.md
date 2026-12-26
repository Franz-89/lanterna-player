---
type: Agent Card
title: Photo editor session and preview
description: The editing session on the picture on screen - its calls and events, the live preview through mpv hooks or a pass of the host, saving on a worker, what the viewer stops doing meanwhile.
tags: [core, player, image, editor, preview, glsl, hooks]
status: active
source_kind: agent-written
timestamp: 2026-12-25T21:08:29+01:00
covers: [core/src/engine/player/edit.rs, core/src/engine/player/edit/**, core/src/engine/player/shader_lists.rs, core/shaders/edit-host-main.glsl, core/shaders/edit-sample.glsl, core/shaders/edit-screen.glsl, core/tests/edit_preview.rs, core/tests/integration/edit.rs, core/tests/common/icc.rs, core/tests/common/wgl.rs, core/tests/common/window.rs]
src_hash: f7b2abb55c74
---
PURPOSE: edit the photo on screen with every change visible at once. Nothing of it exists before `edit_begin`, and normal viewing pays nothing for it.
ENTRY: engine/player/edit/api.rs, on `Player`: `edit_begin` → `EditStart`; `edit_state`; `edit_set`, `edit_begin_gesture`, `edit_commit`, `edit_undo`, `edit_redo`, `edit_reset`; `edit_compare`, `edit_crop_tool`, `edit_picture_rect`; `edit_histogram`, `edit_auto_white`, `edit_white_at`, `edit_enhance`; `edit_will_lack` (for the warning before an overwrite), `edit_save`, `edit_save_to` (a copy in a file the user chose), `edit_copy_proposal` (`Some` only when the folder of the picture cannot be written), `edit_cancel_save`; `edit_end`; `edit_pass` for hosts. Listener: `on_edit_ready`, `on_edit_saved`, `on_edit_ended`.
FLOW:
1. `edit_begin` writes a waiting turn, asks `save::verdict`, puts the HDR rendering away, opens the session and returns. A worker reads the picture and keeps about one megapixel for the histogram and the automatic values → `on_edit_ready`.
2. A change is stored and wakes the view thread, which pushes the latest one (`push_edit_locked`): many changes become one.
3. `edit_save` runs on its own worker (features/photo-save). Before the first overwrite the original is copied to the folder of the session, and later saves start from it.
4. `edit_end`, another file, or the file changed on disk: mpv's options and the view from before come back; an overwritten file is loaded again.
DATA: preview where mpv draws (Windows): two user hooks, written to a folder of the session in the cache. MAIN places the pixels (mirror, straighten, crop, zoom and pan at the resolution of the window, with `keepaspect=no`), OUTPUT colours them with `Chain::glsl`. Numbers are dynamic parameters; the colour hook is written again only when a curve changes. Quarter turns alone use `video-rotate`.
- Preview where the host draws (macOS, Linux; `render_api`): `edit_pass(width, height)` gives the size of the texture mpv draws into (`flip_y` false), uniforms and the curve table; the shader is `image::edit::edit_pass_glsl(es)`. Upload the table when its `Arc` is another one (`Arc::ptr_eq`): a count would start again with every session.
RULES:
- Locks: `file`, then `v360_apply`, then one leaf of `image_view`, `edit`, `shader_list`. `edit_installed` only with `v360_apply`. `edit` is never held across another lock or an mpv call.
- shader_lists.rs is the only owner of `glsl-shaders` and `glsl-shader-opts`: each user changes its own entries (prefix `edit_`, `eq_`).
- While a session is open the viewer's turn, projection, clip, slideshow, HDR rendering and sharper drawings do nothing.
- Opening the editor stops the preparation of a Blender file: its model would replace the picture later, without a question.
- An unsaved session never stops another file from loading. A save goes on when the file is left, and the end of the player waits for it for a bounded time.
- Screenshots and copies are drawn by core at full size: mpv's own capture has another size with the hooks.
- The pixels mpv holds are never mirrored (features/image-formats): `Decoded.orientation` is only the turn of the file (`file_turn`: mpv's, or core's own for a picture in tiles) plus the one saved since the load.
GOTCHAS:
- mpv keeps the drawn frame of a still and ignores a changed shader parameter: `redraw_still` moves `sigmoid-slope` by millionths, to a value of its own for each request: several requests before one draw would else end on the value drawn last, and the old view would stay on screen.
- mpv keeps a hook by its path ∴ new curves need a new file name.
- `video-crop`, zoom and pan of mpv cut the picture before the hooks ∴ they are not used for the crop.
- Colours outside sRGB are clipped before the edit in the preview and after it in the file: very vivid wide-gamut areas differ.
- The compare button shows the original colours in the edited shape.
CHANGE: new adjustment → features/photo-editor first; the preview takes its numbers from `Chain::uniforms`. New user of a shader list → its own prefix in shader_lists.rs. Verify `cargo test -p lanterna-core --lib edit`, `--test integration edit`; on a graphics card `--test edit_preview -- --ignored` (opens windows of its own).
SEE: features/photo-editor, features/photo-save, features/video-360, features/log-video, integrations/libmpv-render, system/threading
