---
type: Agent Card
title: Image information
description: What a picture file says about itself (EXIF, XMP) and the rows of the information panel built from it.
tags: [image, exif, xmp, metadata, panel]
status: active
source_kind: agent-written
timestamp: 2026-12-22T10:19:53+01:00
covers: [core/src/image/info.rs, core/src/image/meta.rs, core/src/image/meta/**, core/src/engine/player/image_info.rs]
src_hash: c48e17c117a6
---
PURPOSE: read the metadata of a picture without decoding it, and say it in rows an app only has to label.
ENTRY: `Player::image_info` (core/src/engine/player/image_info.rs) → `Option<Vec<InfoRow>>`. `image::meta::read(path)` → `ImageMeta { exif, xmp }`, for any code that needs the XMP packets.
FLOW:
1. `image_info` takes identity, generation and shown size under the file lock, then reads the original file (never the converted copy) unlocked; a load that was replaced meanwhile gives `None`.
2. `meta::blocks::read_blocks` picks the container by its first bytes: JPEG segments (extended XMP joined by GUID), PNG and WebP chunks, HEIF and AVIF items (`iinf` + `iloc`), JPEG XL and CR3 boxes, the JPEG inside a RAF, a TIFF or TIFF-based camera file read in place.
3. `meta::exif::parse` is the one TIFF reader: IFD0, then the EXIF and GPS IFDs it points to, each followed once.
4. `info_rows` turns the facts into rows in the order of `InfoField`; what is unknown has no row.
CONTRACT: `InfoValue::Text` holds names, numbers and units only, nothing to translate. `InfoValue::Present` is a yes the app writes in its language. UniFFI mirrors: macos/ffi/src/address.rs.
RULES:
- Coordinates are never exposed: only whether the picture has a place (latitude and longitude, not both zero).
- Every read goes through `Budget` (core/src/image/meta/io.rs): 16 MiB a block, 64 MiB and 4096 items a call. `read` never fails; a damaged file gives what came before the damage.
- An SVG has no size row: the pixels are those of our rendering.
- Call it on a worker: it reads the disk.
GOTCHAS:
- `orientation.rs` keeps its own short IFD walk for the check at load; it does not use this reader.
- Compressed JPEG XL metadata (`brob`) is skipped.
CHANGE: new row → `InfoField`, `info_rows`, the UniFFI mirror, a label in every app. New container → a reader in `meta/blocks/`. Verify: `cargo test -p lanterna-core --lib image::meta`, `image::info`.
SEE: features/image-formats, features/image-mode, features/playback-statistics
