# Photo Eraser Implementation Plan

**Status: not started. Nothing here is built, and no step begins before the owner says so.** The design is part of this file; there is no separate spec.

**Goal:** in the photo editor the person paints over an object, a spot or a watermark, and the hole is filled from the rest of the photo, on Windows, macOS and Linux.

**Architecture:** a new crate, `fill/`, turns pixels and a mask into pixels and knows nothing of Lanterna. Core keeps each result as a patch in the editing session, shows it, undoes it and puts it in the saved file. The panel model in core holds the tool; the three apps draw the brush and forward the pointer.

**Tech stack:** Rust 2024, `rayon`; the present libmpv swap of a picture for the preview; UniFFI and AppKit, GTK 4, Win32.

**Branches:** `initial-development-photo-eraser` from `initial-development`; one branch and one pull request into it per phase; the last pull request goes to `initial-development`. The Mac session writes, a Windows session tests on a real PC, as for the command line. Every commit is signed off (`git commit -s`).

## What the person sees and does

- A sixth tab in the editor, **Erase**, after Crop: a short hint, the slider **Brush size**, the button **Try again**.
- Over the picture the pointer is a ring as large as the brush. The size is on screen: zooming in makes the brush finer on the photo. `[` and `]` change it too.
- Press and paint: a translucent colour shows what will go. A click without a movement is one spot.
- On release the fill starts by itself. A stroke begun before the result is there joins the one before: the fill stops and starts again on both. This is how a large object is covered in several strokes.
- A small spot is there at once. When it takes longer the paint stays, and after half a second the panel says **Erasing…** with **Cancel**. The rest of the window never stops.
- **Undo** and **Redo** work as for every change: one fill is one step. Undo while it works stops it. **Try again** replaces the last result with a different one, for the same paint.
- **Compare** shows the photo with the object. **Reset** takes the fills away with the rest.
- **Save a copy** and **Overwrite** are the present ones. The original pixels stay available until the editor closes, as today.
- The wheel still zooms. With the Erase tab open, the left button paints and the middle button moves the picture.

## Not included

- Neural models, automatic search for watermarks or objects, fills on several photos at once, animations, videos, the 360 view.
- Choosing the source by hand (clone stamp), lasso, feather and hardness settings, pen pressure.
- An eraser in the command line or in Convert.

## Decisions

- **Exemplar filling after Criminisi** (Microsoft's US6987520 and US7551181 have ended), written by us from the published paper: the best result of the methods tried that needs no model.
- **A smooth fill plus grain** for small holes on smooth ground: exemplar filling is slower there and can leave marks on a sky or a wall.
- **Not PatchMatch:** US8285055 (Adobe) is active until 2031-04-09. No random first guess improved by passing matches between neighbours, not even as a refinement.
- **Not a map enlarged from a reduced picture:** US9396530 (Adobe), active until 2034-10-15, claims a map of patch coordinates made on a reduced picture, enlarged, and used to copy pixels of the original size. Phase 1 chooses another way before any code depends on it.
- These are a developer's readings of patents, **not legal advice**.
- **No code from Resynthesizer** (GPL-3.0) **or Krita** (GPL-2.0-or-later), and whoever writes `fill/` does not work from their sources: the crate is shared with pdfapp, which is 0BSD.
- **The crate is 0BSD**, with its own `LICENSE`, and only permissive dependencies. The owner is the sole author and licenses it for both apps.
- **No model now:** the licence of LaMa's weights is unclear and they weigh 37 to 208 MB; MI-GAN's are not free. The crate's entry takes a method, so one can be added.
- **A fill lives in the history as a patch** (place, mask, pixels) in the upright photo at full size, before turn, crop and colours: a slider moved later acts on it like on the rest, and turning or cropping never computes it again.
- **The session owns the patches.** The panel sends whole `Adjustments` (`EditRequest::Set`), and one written before a fill ended would delete it: `edit_set` keeps the patches of the session whatever it receives.
- **The preview is a picture swapped in mpv** (`swap_in` in `core/src/engine/player/refine.rs`, which HDR, camera files and SVG use): one way on three systems, with the same pixels the save writes. The other way, a texture over the picture, needs one form for the OpenGL pass and one for mpv's hooks on Windows, where a texture travels as text inside the shader. It is the fallback if the swap is too slow.
- **Nothing is paid by who does not use it:** no full-size picture in memory, no thread, until the Erase tab opens.
- This changes an older decision: the first version of the editor left retouching out.

### Still the owner's

- When it starts, and whether before or after background removal. Advice: before; the brush and the mask are of use there too.
- Fill on release, or a button **Erase** after painting. Advice: on release, with strokes that join.
- Where the shared crate lives. Advice: `fill/` in this repository, taken by pdfapp from there; a repository of its own only if outsiders start to contribute to it.
- Whether a professional reads the two Adobe patents before a release. Advice: only if the way chosen in phase 1 is not clearly outside them.
- The photos and the judgement of the gate in phase 1.

## Quality and times to reach

- Good: small things over texture, wall, sky, grass, sand; a straight edge is mostly kept. Bad: large objects (a whole tree left visible pieces), faces, text in the photo. The site and the notes say so plainly.
- Measured on an M4 Pro, 2026-12-31, 12 MP photo: a 330x300 hole takes about 0.2 s and one of 800x650 about 2 s when reduced 3 to 4 times; 3 s and 60 s at full size, not optimised; smooth fill 10 to 300 ms. Take the reduced times as those of the small step alone: the way back to full size is still to be chosen, and has its own cost.

| From release to the result on screen, 12 MP | Mac M4 Pro | Ryzen 5 3600 PC |
|---|---|---|
| Spot up to 100x100 px | 0.3 s | 0.6 s |
| 330x300 px | 0.8 s | 1.6 s |
| 800x650 px | 3 s | 6 s |

- The paint follows the pointer within a frame (16 ms). Cancel answers within 100 ms. Undo is on screen within 0.3 s at 12 MP. A save takes at most 5% longer. The app grows by at most 300 KB.
- These are targets, not measures.

## Phase 1: Throwaway trial, with a gate

Outside the repository, in a temporary folder. Nothing of it is committed; the winning way is written again in phase 2.

- [ ] Collect 20 photos with a mask each: 12 small (spot on skin, wire on sky, sign on brick, litter on sand and on grass, date stamp, watermark on a plain and on a busy ground, dust, post across a horizon, object at the border), 4 middle, 4 expected to fail (tree, face, text, crowd); at least one 48 MP, one 16 bit, one Display P3, one noisy, one PNG with transparency; from the owner or free to use
- [ ] Read the claims of US9396530 and US8285055 in full with their families and status, and write in this file, for each way below, which element of the claims it does not have
- [ ] Try way A: fill small, enlarge the *picture* as a blurry guide, then fill at full size with matches searched afresh on full-size pixels, the likeness to the guide counting in the choice; no coordinates pass from the small step to the large one
- [ ] Try way B: fill at full size only, with a bounded number of candidates in a ring around the hole; no reduced picture at all
- [ ] Try way C, the simplest: enlarge the small result and add grain from around it; judge how soft it looks at 100%
- [ ] Do not try "match again near the enlarged match" unless the reading of the claims says it is clear: the enlarged map is what the patent describes
- [ ] Decide when the smooth fill is used: a number for how plain the ring around the hole is, checked on the 20 photos
- [ ] Decide what **Try again** changes (advice: exclude the area most of the last result came from, then another patch size), so that the same request always gives the same answer
- [ ] Measure times and peak memory of each way, on one core and on all, on the Mac and in the Linux VM; ask the Windows session for the PC
- [ ] Measure the preview: write a 12, 48 and 100 MP picture as uncompressed PNG with its profile, `video-add` it, time until it shows, on the three systems; look for a flash or a colour step at the swap
- [ ] **Gate:** show the owner the 20 results beside the originals, with the times. Go on only if at least 10 of the 12 small ones pass at normal size without knowing where to look, the times of the table are within reach, and one way is outside the claims. Otherwise stop, and write here why

## Phase 2: The crate `fill/`

- Entry: a picture (`&[u8]` or `&[u16]`, 3 or 4 channels, width, height), a mask, a method, a variant number and a cancel flag; result: the rectangle changed, its mask and its pixels, or cancelled, or "nothing to copy from". No files, no log, no threads of its own beyond `rayon`.
- The mask given is grown by a few pixels, for the soft edge and the JPEG marks of the object. The grown mask is part of the result: outside it no value changes.

- [ ] Create `fill/Cargo.toml` (package `lanterna-fill`, `license = "0BSD"`, a version of its own, no `workspace = true` keys so that pdfapp can build it alone), `fill/LICENSE`, `fill/README.md`, `fill/src/lib.rs`; add it to `members` in the root `Cargo.toml`; add one line to `CONTRIBUTING.md`: contributions to `fill/` are under 0BSD
- [ ] Window: cut the hole with a border around it, reduce by a whole number when it is large; test holes at each border and corner, one that touches two sides, one pixel, and a picture smaller than the window
- [ ] Smooth fill with grain from the ring, from a fixed seed; test on a gradient (no step at the edge) and on noise (same spread as around)
- [ ] Exemplar fill: priority from known pixels and edges, best match by squared difference, copy, update; test on stripes, bricks and a straight edge, which must continue
- [ ] The way back to full size chosen in phase 1, with full-size and 16-bit values copied, never computed from 8 bits
- [ ] Several separate holes in one mask: each has its own window, and no hole is a source for another
- [ ] Transparency: colours count by their alpha, the alpha is copied with the colour, hidden colours of clear pixels never appear
- [ ] Same result on every machine: whole numbers for distances, ties settled by position, no order from `rayon` or from a hash map, no `sin`, `exp` or `powf`; one test with fixed checksums, run by CI on Windows, macOS and Linux, on one thread and on many
- [ ] Cancel is looked at in every loop; test that it answers within 100 ms on the largest window
- [ ] Limits: refuse a mask with too few known pixels around it, and sizes whose product overflows; test hostile sizes and masks (empty, full, wrong length)
- [ ] An ignored test that prints times in release, like `core/src/image/edit/tests/perf.rs`
- [ ] CI: clippy and `cargo test -p lanterna-fill` in the Windows, macOS and Linux jobs of `.github/workflows/ci.yml`, `fill/**` in the two `paths` lists of `.github/workflows/linux.yml` (the Flatpak build), `fill` in the folders of `agent_docs.py check --uncovered` in `ci.yml` and `AGENTS.md`; `tools/check-versions.sh` stays as it is, because the crate has its own version
- [ ] `tools/gen-rust-notices.py`: check that the crate is not listed as someone else's; update `Cargo.lock`, `linux/Cargo.lock`, `macos/ffi/Cargo.lock`, and `linux/flatpak/cargo-sources.json` if a dependency is new
- [ ] Agent card `docs/agent/features/photo-fill.md`, stamped and indexed

## Phase 3: Core

### 3.1 Patches in the edits

- [ ] New `core/src/image/edit/retouch.rs`: `Patch` (rectangle, mask, samples of the photo's own depth, kept in an `Arc`) and the ordered list of them; equality by identity, not by pixels
- [ ] Field for the list in `Adjustments` (`edit/adjustments.rs`): in `Default`, `clamped` and `is_identity`, not in `has_colour` or `moves_pixels`; `turned` and `mirrored` in `edit/turn.rs` carry it already through `..self.clone()`
- [ ] `edit/history.rs`: a fill is one step and waits for a slider drag to end; a limit in bytes on the patches kept (advice: 256 MB, oldest steps dropped first, each patch counted once), beside the 200 steps
- [ ] Tests in `edit/tests/history.rs`, `turn.rs` and `identity.rs`

### 3.2 The save

- [ ] One function that puts the patches into the upright pixels, called in `core/src/image/save.rs` after the picture is read and before `Chain::render`, in both `save` and `write_png` (the screenshot of the editor)
- [ ] An erased face must not stay in the metadata: with a patch over them, regions go as after a crop (`Dropped::Regions`, through `carry` and `save/xmp.rs`), and `will_lack` says it before an overwrite; test that thumbnails in EXIF, XMP and Photoshop data, gain map and other pictures of the file still do not come along
- [ ] Tests in `save/tests/save.rs`: a PNG saved after a fill is equal to the original outside the mask, value by value, at 8 and 16 bits, with and without alpha; the same after a turn and a crop; for a JPEG the comparison is on the pixels given to the encoder, because the whole file is compressed again, as for every edit
- [ ] HEIC, AVIF, WebP, TIFF, camera files and pictures with alpha: a fill made from `save::read_picture` lands on the same pixels when the save reads the file again, also after an overwrite (`Session::original`)

### 3.3 The session

- [ ] `core/src/engine/player/edit/api.rs`: `edit_erase_tool(open)`, `edit_erase(strokes)`, `edit_erase_again`, `edit_cancel_erase`; `edit_set` keeps the patches of the session, with a test for a `Set` sent before a fill ended
- [ ] `edit/session.rs`: the state of the tool, the running fill, the last mask and variant; `EditState` says erasing, can try again, tool ready; `shown()` and `frame()` leave the patches out while comparing
- [ ] `edit/work.rs`: a worker reads the full picture with `save::read_picture` when the tab opens and keeps it until the tab is left and no fill runs; a second one fills. Both hold the player weakly, catch panics and stop with the session, like the present two; `edit_drain` waits for them
- [ ] Memory: before the reading, count the picture (`picture_samples`) and refuse the tool above 1 GiB with a text of its own; the window for a fill is cut from the original with the earlier patches laid on it, so a second full copy is never held
- [ ] From the paint to the photo: strokes in the picture as shown go through `Geometry` (`edit/geometry.rs`) to upright pixels; the brush keeps its size under turn, mirror, straighten, crop, zoom and screen scale. Pixels outside the crop may be a source
- [ ] A result is dropped when the session, the file or the paint is no longer the one it was made for
- [ ] The histogram, automatic white, Enhance and the gray point use the reduced picture (`Reduced`): lay the patches on it, so that an erased red sign no longer counts
- [ ] `on_edit_erased` in the listener (`core/src/engine/player/types.rs`) with its implementers: `windows/src/video/engine.rs`, `linux/src/app/controller/bridge.rs`, `macos/ffi/src/listener.rs`, `macos/Sources/Lanterna/app/PlayerController.swift` and the tests that implement it
- [ ] Tests in `edit/session/tests.rs` and `core/tests/integration/edit.rs`: fill, undo, redo, try again, reset, cancel, save while a fill runs, another file opened, file changed on disk, player closed

### 3.4 The preview

- [ ] Write the retouched picture in the session's `Folder` (`edit/folder.rs`) as PNG without compression (`core/src/image/convert/png_out.rs` always compresses today), with the profile of the photo, row by row; keep at most two files; a full disk is an error that is told, with the photo unchanged
- [ ] Put it on screen through `swap_in`, with a track slot of its own beside `Sharper.track` in `refine.rs`: undoing every fill, Compare and the end of the editor bring back what was there before, which may itself be an HDR, SVG or camera rendering
- [ ] A development of a camera file that ends later (`check_development`), or a sharper SVG, must not cover the retouched picture
- [ ] The swapped picture is upright, the original may not be: set `Decoded` again (size, orientation, turned, converted), and check the mirror (`flip_rows`) and tiles (`sync_swapped_turn`) of `mirror.rs`
- [ ] Zoom, pan and the crop frame do not move at the swap; the paint stays until the new picture is on screen (`edit_rendering_shown`, which today reports only a change of size)
- [ ] Extend `core/tests/edit_preview.rs` and `core/tests/gl_passes.rs`: what is seen is what is saved after a fill, in the eight orientations, with a wide-gamut profile, a HEIC in tiles, a straightened crop; no visible step outside the mask at the swap
- [ ] Cards `photo-editor`, `photo-edit-session`, `photo-save`, `image-formats`

## Phase 4: The panel, in core

- [ ] `core/src/panels/photo_edit/parts.rs`: `Tab::Erase`, `EditIcon::Erase`, and `PartId`s with numbers never used: `TabErase` 15, the brush over the picture 18, hint, size and Try again from 90; the icon in `shared/icons/material/` (an eraser with the same licence as the others)
- [ ] `layout.rs` (`TABS` goes from 5 to 6: check the width at 360 dip), `view.rs` (names), `actions.rs` (`select_tab` opens and closes the tool, `enabled`), `sliders.rs` (size, 8 to 200 dip, equal steps are equal factors; it is not an adjustment and makes no undo step), `place.rs` (`needs_picture`), `focus.rs`
- [ ] New `core/src/panels/photo_edit/brush.rs`: strokes kept in the coordinates of the photo, thinned while painting, with their shape on the surface for the apps to draw (one path, so that crossing strokes do not get darker), and the ring
- [ ] `picture.rs` and `pointer.rs`: `picture_down`, `picture_move`, `picture_up`, `picture_cursor` for the brush; a new `Held` value; a stroke that leaves the picture is cut at its edge; losing the pointer drops the stroke
- [ ] `flow.rs`: the pointer over the picture with no button held moves the ring, which `pointer_move` ignores today
- [ ] `EditRequest`s for the tool, the fill, Try again and Cancel (`photo_edit.rs`), carried out in `flow/requests.rs`, and the answer in `EditAnswer`
- [ ] Keyboard (`keyboard.rs`): the brush is a stop like the crop frame; arrows move it, Shift by ten, Space puts a spot, Space held with the arrows paints, Enter fills; `[` and `]` change the size before the app takes them for the speed; Esc drops the stroke, then the fill, then closes
- [ ] Screen readers: name, size and place of the brush in words; "Erasing…", "Erased" and errors are spoken (`is_spoken`, `newly_spoken`), once each
- [ ] Texts (`words.rs`, `core/src/panels/text.rs`, `shared/i18n/*.toml`), in the ten languages, translated by Codex: tab, hint, size, try again, erasing, erased, cancelled, not enough picture around it, picture too large. They speak of objects and spots, not of watermarks
- [ ] Questions: closing, saving or opening another file while a fill runs; a save uses the fills that are finished, an unsaved fill counts as an unsaved change
- [ ] Tests beside the present ones in `core/src/panels/photo_edit/tests/` and `flow/tests.rs`; card `photo-edit-panel`

## Phase 5: The three apps

Each app only draws the paint and the ring over the picture, where the crop frame is, and forwards the pointer.

### 5.1 macOS

- [ ] Bridge: `macos/ffi/src/photo_edit.rs` and `photo_edit/view.rs` (`EditorView`, `EditorCursor`) carry the shape of the brush, the hover and the new state
- [ ] A view beside `CropFrameView.swift`, placed by `PhotoEditController+Picture.swift`; ring and hover in `PhotoEditController+Input.swift`; icon in `PhotoEditIcons.swift`; VoiceOver element for the brush
- [ ] Middle button moves the picture while erasing (`InputController.swift`, where today it serves 3D models only); on a trackpad, check that two fingers can do it
- [ ] Swift tests in `macos/Tests/LanternaTests/panels/photo_edit/`

### 5.2 Linux

- [ ] A drawing beside `linux/src/panels/photo_edit/crop.rs`, input in `input.rs`, cursor in `geometry.rs`, icon in `icons.rs`, middle button in `linux/src/controls/connect.rs`
- [ ] AT-SPI node of the brush in `linux/src/a11y/edit.rs`; pen and touch screen: one finger paints, two zoom
- [ ] Tests in `linux/src/panels/photo_edit/tests.rs`; try X11, Wayland and the Flatpak

### 5.3 Windows

- [ ] A layer beside `CropLayer` in `windows/src/panels/photo_edit/crop.rs`, with high contrast (`Look::now`); input in `input.rs`, icon in `icons.rs`, middle button in `on_middle_down` and `on_middle_up` of `windows/src/model_view/input.rs`, which serve 3D models only today
- [ ] UI Automation of the brush in `windows/src/a11y/bridge/photo_edit.rs`; the painted layer survives `park_photo_edit` and `restore_photo_edit`
- [ ] Tests in `windows/src/panels/photo_edit/tests.rs`; the Windows session tries it on a real PC, with the times of the table

## Phase 6: Checks, documents, release

- [ ] The 20 photos of the gate once more in the three apps: same result as the trial, times recorded here
- [ ] Peak memory with a 48 and a 100 MP photo, with 50 fills in a row, and that it goes back after the tab and after the editor
- [ ] Without the Erase tab, opening the editor, moving a slider and saving take the same time and memory as before
- [ ] Keyboard only, then VoiceOver, Orca and NVDA or Narrator
- [ ] `docs/user-checks.md` (section Photo editor), `docs/core-spec.md`, the three app specs, `docs/agent/domain/parity-matrix.md`, and `python3 tools/agent_docs.py check`
- [ ] Release note, and the site where it lists what the editor does (`site/index.html`, `site/compare.html`), with what the eraser is not good at
- [ ] Last pull request into `initial-development`; the owner tries it before it is merged

## Easy to forget

- The object's shadow or reflection stays if it is not painted: the hint says to paint it too.
- What is left of an object just outside the paint can be copied back into the hole: the grown mask helps, joining strokes helps more.
- A second fill over a first one uses the first result as ground, and undoing goes back in order.
- A photo open in the editor that another program changes ends the session, fills included, as today.
- An HDR photo is edited as its SDR picture and saved without the gain map; it cannot be overwritten. A motion photo and a Live Photo the same. The eraser adds no rule.
- An SVG, an icon or a camera file is erased on its rendered picture and saved as PNG or JPEG, as today.
- A picture two pixels high, a hole as wide as the photo, a mask on the border of the crop.

## Risks

- **Way A or B is too slow or too soft at full size.** This is the main unknown: the gate comes before any code of ours depends on it.
- **The swap costs too much on 48 MP or shows a step in colour**, because mpv scales the colour of a JPEG in its own way: measured in phase 1; the fallback is the texture over the picture.
- **People expect what a neural model does.** Plain words on the limits, a quick undo, Try again.
- **Patents:** other active ones may exist beyond those read. The reading in phase 1 is a developer's, not a lawyer's.
