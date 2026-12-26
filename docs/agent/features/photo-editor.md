---
type: Agent Card
title: Photo editor maths
description: The colour chain, geometry, history and analysis of the photo editor in core, one definition for the preview shader and the saved file.
tags: [image, editor, colour, icc, glsl]
status: active
source_kind: agent-written
timestamp: 2026-12-26T16:04:06+01:00
covers: [core/src/image/edit.rs, core/src/image/edit/**, core/src/image/matrix.rs]
src_hash: c1c5526e1f0e
---
PURPOSE: basic corrections of a photo. No player, file or UI here: the apps preview with the GLSL and the numbers of this module, and saving runs the same chain on every pixel.
ENTRY: `Adjustments` (adjustments.rs, `Default` changes nothing), `Chain::new(adjustments, color_space, source_size)` → `render`, `uniforms`, `curve_table`, `glsl` (chain.rs, render.rs, glsl.rs); `History`; `histogram`, `auto_white`, `white_from_point`, `auto_enhance`; `largest_crop`, `fit_shape`; `ColorSpace::from_icc`.
FLOW: geometry (turns, mirror, straighten, crop as one affine map) → white and exposure in linear light → in the encoding of the file: contrast, highlights and shadows, saturation, clamp to 0..1, levels, curves (table of 1024 samples per channel), effect, vignette.
RULES:
- Every formula exists once in Rust (chain.rs) and once in GLSL (glsl.rs), with the same names and order; constants reach the shader as uniforms.
- A stage with neutral values is skipped ∴ an untouched picture comes out bit for bit. The clamp after saturation always runs: without it a skipped stage would change what the next ones receive.
- The chain works in the colour space of the file, so a wide-gamut photo keeps its colours. A preview that gets sRGB from the renderer converts to the primaries of the file and back.
- ICC bytes are untrusted: matrix profiles whose curve is sRGB or a power are read, anything else is `ProfileError`, never an approximation. A grey profile gives its `kTRC` as a table to sRGB grey (`grey_levels`); `is_sound` tells a whole profile that is not followed from a damaged one; both are used by picture conversion only.
- `render` works a row at a time, one stage over the whole row, with `power` (power.rs) in place of `powf`, so that the compiler makes SIMD code: about 160 ms for 12 megapixels on 12 threads. Keep the loops free of calls and branches per pixel.
- Turns, mirror and crop move pixels without loss; only straightening resamples (bicubic).
- A fourth channel is the alpha: geometry moves it with the colour, no other stage changes it. The alpha plane of a HEIC or AVIF is in what is analysed and saved (features/photo-save) and not in what mpv shows: the preview of such a picture is opaque.
GOTCHAS:
- mpv hooks: an OUTPUT hook sees screen pixels in display encoding and a position inside the picture. MAIN sees linear light when the picture has an ICC profile and encoded values when it has none.
- The preview of a wide-gamut photo matches the file only with `gamut-mapping-mode=clip`: mpv's default mapping also moves colours that the screen can show.
- A uniform must not have the name of a GLSL function.
CHANGE: new adjustment → field with range in `Adjustments::clamped`, stage in chain.rs and glsl.rs, uniform, a case in the test that skipping neutral stages changes nothing. Verify `cargo test -p lanterna-core --lib image::edit`; `edit/tests/gpu.rs` (ignored) writes the data to compare the shader on a graphics card, `edit/tests/perf.rs` (ignored, release) prints times.
SEE: features/photo-edit-panel, features/photo-edit-session, features/photo-save, features/image-formats, features/hdr-photos, features/photo-rotation
