---
type: Agent Card
title: Saving an edited photo
description: How core reads a picture at full resolution, runs the editor chain and writes a copy or replaces the original, and which metadata comes along.
tags: [core, image, editor, save, exif, xmp, files]
status: active
source_kind: agent-written
timestamp: 2026-12-27T10:24:23+01:00
covers: [core/src/image/save.rs, core/src/image/save/**, core/examples/picture_encoders.rs, core/examples/picture_encoders/**]
src_hash: 6123e6575a70
---
PURPOSE: turn a photo and its `Adjustments` into a file. The original is the user's own: every doubt ends in a refusal with the file untouched, and what the new file lacks is always reported.
ENTRY: the reading (`source::read`, `Facts`, `carry`) is shared with picture conversion (features/picture-conversion): `Env::kept` gives it a libmpv kept between pictures and `Env::whole` refuses a cut JPEG, `Env::converting` reads what the editor refuses (all off for the editor). `save(&SaveRequest, &AtomicBool)` → `Saved` (path, format, size, `dropped`, identity); `copy_proposal(path, stays_beside)` → folder, free `-edited` name and format for a save dialog, `None` when the copy can go beside the picture; `can_edit`, `can_overwrite` → `Refusal` with the reason for the apps; `will_lack(path, &Adjustments)` → what the new file will lack, for a warning before an overwrite (save.rs, policy.rs).
- `save/alpha.rs` joins the alpha plane of a HEIC or AVIF to its colour: picture conversion through the `Decoder` it keeps, the editor (save, analysis, its screenshot) through `join_alone`, which starts a second libmpv only when `plane` finds one in the headers. Turns, mirror, straighten and crop move it with the colour, the other edits leave its values. A plane the editor cannot read (the tracks of an animation, a decoder error) does not fail the save: the picture is written without it with `Dropped::Transparency`; `will_lack` says it for the first case, the only one the headers show. mpv does not join the plane, so the view and the preview show these pictures opaque.
- `core/examples/picture_encoders.rs` compares picture encoders (JPEG, WebP, AVIF, PNG) on one thread: time, size at equal SSIM, alpha, odd sizes. Release build; `--long` for every picture and level, AVIF read back by `ffmpeg`, libjpeg-turbo behind `picture-trial-turbojpeg` (cmake, nasm). `jpeg-encoder`, libwebp, `ravif`, `rav1e` and `avif-serialize` are the product's too (features/picture-conversion); the others are dev-dependencies or optional.
- `picture_encoders/svt_avif.rs` makes AVIF through the SVT-AV1 of an `ffmpeg` with `libsvtav1`: netpbm in, a fragmented MP4 out whose `mdat` is the AV1 data (`image2pipe` wraps AV1 in AVIF, which the build cannot), `avif-serialize` around it. SVT-AV1 has 4:2:0 only, no ICC, nothing under about 3 pixels in all or over 16384×8704; its alpha is not monochrome as AVIF asks (`rav1e` makes one that is, much slower). An EXIF item in two extents, which a bare TIFF block gives the crate (and `ravif`), stops `ffmpeg` from opening the file: pass it with the 4 byte offset in front (`tiff_item`). Neither `ravif` nor `rav1e` can stop inside a picture; only the `ffmpeg` process can be killed.
FLOW: facts of the file → refusals → temporary file beside the target → source.rs reads the upright pixels, colour space and EXIF → `Chain::render` → jpeg_out.rs or png_out.rs → flush → copy under a new name, a rename onto the file the user chose (`Mode::Chosen`), or the replacement shared with the rotation (`rotate_file::install`).
RULES:
- JPEG gives JPEG; HEIC and camera RAW give JPEG, but a HEIC whose alpha plane can be read gives PNG (`Facts::output_format`, the presence of the plane decides, not its values); everything else gives PNG (16 bit stays 16 bit).
- A copy is `<stem>-edited.<ext>`, then `-edited-2`; it is made with a link or `create_new`, never over an existing file.
- Overwriting is refused for RAW, a JPEG with a gain map (a HEIC is refused for its format), motion photo, Live Photo, a JPEG with other pictures in its MPF index (depth map, second view), a damaged file, another output format or a wrong extension, a file or folder that cannot be written (`is_writable`: `access`, so a read-only mount too; always yes on Windows) and a file changed since it was read.
- `Mode::Chosen` replaces an existing file, never the original (canonical path, device and number, or name, size and time, which is all the document portal of a Flatpak keeps), and only under a name that says the format (`BadTarget`): a portal path cannot be renamed afterwards. The temporary file lies beside the target, which the portal allows.
- The folder of a file lent by a document portal is a view of that file: a new file there never reaches the host, so the app says `stays_beside = false` and the proposal has no folder.
- A read-only file system (EROFS) is `NotWritable` like a missing permission.
- Sources: JPEG and PNG in core; JPEG XL, SVG, ICO, JPEG XR, JP2 and RAW through prepare.rs; the rest through a headless libmpv (`vo=image`, core/src/image/decoder.rs, shared with the HDR rendering), which turns the picture upright (one in tiles with a filter that also names its colours, as features/image-formats says ∴ HDR in tiles is refused like any other) but does not apply the profile ∴ containers.rs reads the ICC of WebP, AVIF, HEIF and TIFF. EXR, Radiance, DPX, PFM and HDR video colours are not editable.
- A still WebP has a second reader, libwebp (`read_still_webp`, `save/source/webp_in.rs`), for the conversion of files only (features/picture-conversion): the editor decodes it with libmpv.
- A TIFF has no code points: the gamma 2.2 libmpv puts on a grey one is taken for sRGB (`save/source.rs`); primaries libmpv reports are kept (the bundled build reports none for a TIFF).
- A grey ICC profile is refused (`Env::converting` off); picture conversion turns it on and converts (features/picture-conversion).
- EXIF is changed in place so that maker note offsets stay valid: orientation 1, new sizes, no thumbnail, no Live Photo identifier. RAW, TIFF, JPEG XL, JPEG XR and JP2 get a small new block from an allow-list (meta/exif/shooting.rs). GPS stays.
- XMP (xmp.rs) is edited by name in plain well-formed XML: orientation, sizes, no `crs:`. A packet about a gain map, a clip or an extended part, or one the parser does not take, is left out whole.
- IPTC captions, comments and PNG texts stay. A HEIC gain map that is recognised is `Dropped::GainMap` and does not count as another picture. What is left out is in `Saved::dropped`; `carry` in save.rs decides it for `save` and `will_lack` alike.
- When the geometry changes, what says where things were goes: face and image regions and `GPano:` in the XMP (`Dropped::Regions`), SubjectArea and SubjectLocation in the EXIF.
- A picture only made smaller (picture conversion) keeps those places: `rescale` in save.rs, called after `carry` when the source was upright already, brings SubjectArea and SubjectLocation, the pixel fields of `GPano:` and `mwg-rs:AppliedToDimensions` to the new size; an mwg or IPTC region given in pixels goes (`Dropped::Regions`). Other regions are parts of the picture and stay.
- `picture_samples` (edit/pixels.rs) limits a picture to 2 GiB, before the rows of a PNG are read and before the result is made.
GOTCHAS:
- Not reported: other APP segments of a JPEG and bytes after its end; maker notes and technical fields of the formats with an allow-list. `will_lack` does not see PNG texts over the budget or what only a converter shows.
- JPEG XR is refused outside Windows (`Refusal::System`): only the Windows imaging component decodes it.
- `encode_jpeg` hides the encoder of the `image` crate: one core, more than half of the time of a save.
- A JPEG cut short is noticed only by its missing end, not by decoder warnings.
- The profile of a BMP, JP2 or PSD is not read: they count as sRGB.
CHANGE: new source format → source.rs and policy.rs with a test in save/tests; new metadata → keep it or add a `Dropped` value, never lose it silently. Verify `cargo test -p lanterna-core --lib image::save` with `LANTERNA_MPV_DLL`, `LANTERNA_HDR_SAMPLES`, `LANTERNA_RAW_SAMPLES`; `save/tests/perf.rs` (ignored, release) prints times.
SEE: features/photo-editor, features/photo-rotation, features/image-formats
