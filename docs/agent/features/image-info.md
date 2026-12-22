---
type: Agent Card
title: Image information
description: What a picture file says about itself (EXIF, XMP), the rows built from it and the information panel of the three apps that shows them.
tags: [image, exif, xmp, metadata, panel, windows, macos, linux]
status: active
source_kind: agent-written
timestamp: 2026-12-22T23:42:09+01:00
covers: [core/src/image/info.rs, core/src/image/meta.rs, core/src/image/meta/**, core/src/engine/player/image_info.rs, windows/src/panels/image_info.rs, windows/src/panels/image_info/**, macos/Sources/Lanterna/panels/image_info/**, macos/Tests/LanternaTests/panels/image_info/**, linux/src/panels/image_info.rs, linux/src/panels/image_info/**]
src_hash: cc73623eeb63
---
PURPOSE: read the metadata of a picture without decoding it, say it in rows an app only has to label, and show them in a panel.
ENTRY: `Player::image_info` (core/src/engine/player/image_info.rs) → `Option<Vec<InfoRow>>`. `image::meta::read(path)` → `ImageMeta { exif, xmp, size, content_id }` (size from JPEG and PNG headers only, `content_id` from an iPhone's MakerNote, features/motion-photos), for any code that needs the XMP packets.
- Panel: I (`KeyScope::Image`), bar button Info, Video menu after Zoom → `App::toggle_image_info` (Windows), `Inner::toggle_image_info` (Linux), `ImageInfoPanel.toggle` (macOS).
FLOW:
1. `image_info` takes identity, generation and shown size under the file lock, then reads the original file (never the converted copy) unlocked; a load that was replaced meanwhile gives `None`.
2. `meta::blocks::read_blocks` picks the container by its first bytes: JPEG segments (extended XMP joined by GUID), PNG and WebP chunks, HEIF and AVIF items (`iinf` + `iloc`), JPEG XL, JPEG 2000 and CR3 boxes, the JPEG inside a RAF, a TIFF, JPEG XR or TIFF-based camera file read in place.
3. `meta::exif::parse` is the one TIFF reader: IFD0, then the EXIF and GPS IFDs it points to, each followed once.
4. `info_rows` turns the facts into rows in the order of `InfoField`; what is unknown has no row.
5. The panel is the row model of the settings in the shared slot (as Statistics), opened empty; the read runs on the player's worker queue and replaces the rows. A new picture reads again and the old rows stay until then; anything else closes the panel.
CONTRACT: `InfoValue::Text` holds names, numbers and units only, nothing to translate. `InfoValue::Present` is a yes the app writes in its language. UniFFI mirrors: macos/ffi/src/address.rs.
RULES:
- The panel never gets coordinates: only whether the picture has a place (latitude and longitude, not both zero). `read_exif_tiff` and `read_shooting_tiff` hand the raw block, place included, only to the saving of an edited copy (features/photo-save).
- Every read goes through `Budget` (core/src/image/meta/io.rs): 16 MiB a block, 64 MiB and 4096 items a call (the picture data chunks of a PNG are not counted, up to 100000 of them, so a metadata chunk after the data is reached). `read` never fails; a damaged file gives what came before the damage.
- An SVG has no size row: the pixels are those of our rendering.
- Call it on a worker: it reads the disk.
- Offered when media is open and `MediaProfile::image_pipeline`. The button is lit while the panel is open; the menu entry is never checked.
- A read is dropped unless the panel is the one it was asked for and its file is still open: token and path on Windows, token and `loaded_at` on Linux, run and `loadID` on macOS.
- Left and Right are not taken by the panel: they step to another picture. The other panel keys work as in Statistics.
GOTCHAS:
- `orientation.rs` keeps its own short IFD walk for the check at load; it does not use this reader.
- Compressed JPEG XL metadata (`brob`) is skipped.
CHANGE: new row → `InfoField`, `info_rows`, the UniFFI mirror, a label in every app. New container → a reader in `meta/blocks/`. Verify: `cargo test -p lanterna-core --lib image::meta`, `image::info`.
SEE: features/image-formats, features/image-mode, features/playback-statistics, features/panels-scaffold
