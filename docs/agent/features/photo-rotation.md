---
type: Agent Card
title: Rotation saved in the photo
description: Turning a JPEG, HEIC or TIFF in the viewer writes its orientation in the file without a new compression - how the bytes are changed safely, when the save runs, what must keep using the orientation the picture was loaded with.
tags: [core, image, rotation, exif, heif, tiff, files]
status: active
source_kind: agent-written
timestamp: 2026-12-25T08:54:24+01:00
covers: [core/src/image/rotate_file.rs, core/src/image/rotate_file/**, core/src/engine/player/rotation_save.rs, core/src/engine/player/rotation_save/**, core/tests/integration/rotation.rs, core/tests/integration/rotation_seek.rs]
src_hash: 3c52205792a9
---
PURPOSE: a turn made in the viewer stays in the photo, at once and without loss. The file is the user's own: every doubt ends in "not saved", with the file as it was and the view turned.
ENTRY: `save_orientation(path, FileIdentity, new)`, `compose(orientation, quarter_turns)` (core/src/image/rotate_file.rs); one format each in `rotate_file/` `jpeg.rs`, `tiff.rs`, `heif.rs`, the TIFF directory in `ifd.rs`; `Shared::rotation_turned`, `check_rotation_save`, `rotation_settle`, `rotation_drain` (core/src/engine/player/rotation_save.rs); `PlayerListener::on_picture_rotation_saved(written)`.
FLOW:
1. Load of a plain JPEG, HEIC (`ImageFormat::Heif`) or TIFF file (`savable_file`; a TIFF only under `.tif`/`.tiff`, so that a camera file is not touched): `rotation_begin` keeps path, identity (size, modification time) and the orientation loaded.
2. `set_rotation` → `rotation_turned`: the net turn is due after `SAVE_DELAY` (700 ms) without another one; at once when the file is left or the player ends.
3. The event thread starts one worker at a time → `save_orientation` → listener. A failure shows `rotation_not_saved` in the apps; a success shows nothing.
4. `rotation_settle(path)` before a load: an unwritten turn of that file is written first, so the load shows it. `rotation_drain` at shutdown waits up to 5 s.
DATA: `save_orientation` picks the format by content (`sniff`); each gives a `Plan`: nothing, `Patch`es in place, or a `Rewrite` (a copy with bytes inserted). In place: all old bytes are verified before the first write, the orientation is read back, everything is put back on failure. A rewrite is a checked copy beside the file, then `ReplaceFileW`, or `rename` after `attributes::carry_over` (owner, ACL, extended attributes, creation date on macOS).
- JPEG, first that applies: Orientation tag there → two bytes in place; EXIF without it → new IFD0 at the end of the same segment (copy); no EXIF → minimal segment after SOI or JFIF (copy).
- TIFF (classic, IFD0 only): tag there → two bytes in place, reading only header and IFD0 (no size limit); missing → copy with a new IFD0 at an even offset at the end, header pointed at it.
- HEIC: the orientation of an item is `irot` then `imir`; only `irot` changes. Items turned: primary, its `thmb` and `auxl` items, a `tmap` made of it (`dimg`) and the map that `tmap` names; each by the same quarter turns from its own value. One byte per distinct property in place. The EXIF Orientation of the primary (`cdsc`) follows when it equals the old one (two bytes).
- HEIC copy, when the primary has no `irot`, or a map has none while the orientation is 1: one new `irot` at the end of `ipco`, essential association (before `imir`) for the items lacking one, sizes of `ipma`, `ipco`, `iprp`, `meta` grown, every `iloc` position at or after the end of `meta` moved. Checked item by item: same data, same properties.
RULES:
- mpv keeps the picture it loaded: nothing reloads and the view rotation stays. Whatever is made later from the loaded file uses `FileCtx::image` (the loaded orientation), which a save never updates, or it would be turned twice.
- Inserted bytes move the motion clip and a JPEG's gain map: `rotation_moved` shifts their offsets (a HEIC map is found by item number).
- Refused everywhere: file changed since it was read, read-only (also a read-only volume or mount, as the Flatpak shows the user's folders; on macOS also a file locked in Finder that needs a copy, asked before `copyfile` gives the lock to the copy, which could then not be removed), over 256 MB when it has to be read whole, an attribute that cannot be kept, two Orientation tags.
- Refused JPEG: not parsing to its end of image, full EXIF segment, picture index (MPF) before the insertion.
- Refused TIFF: BigTIFF, tag not one SHORT, directory out of the file, unsorted directory when the tag is added.
- Refused HEIC: stereo pair (`grpl`/`ster`), a `tmap` without `irot`, `imir` before `irot`, a tile with `irot`, a property shared with an item that must not turn or by items needing different values, duplicate items, boxes that do not parse; for a copy also `moov`, several `meta`, `meta` with size 0 or 64-bit, data inside `meta` or in another file, a position or property number that does not fit, new items needing different values (mirrors differ).
- Only JPEG, HEIC and TIFF. Other formats (AVIF too), converted pictures, animations and the 360 view turn on the view only, with no notice.
GOTCHAS:
- The clip inside a motion photo has its own rotation: opened again, a turned photo plays its clip as it was recorded.
- The rewrite breaks hard links; the in-place change does not.
- A HEIC whose EXIF disagrees with `irot` keeps it until a turn makes them agree; from then on it follows.
- HDR cache names carry the orientation (`hdr_name`), since one file can be rendered with two.
CHANGE: another format → a module in `rotate_file/` with `plan` and `orientation`, its arm in `save_orientation`, `savable_file` and `savable_name`, with byte fixtures for damaged files. Verify `cargo test -p lanterna-core --lib rotat` and `--test integration rotation` (real libmpv; the tests work on copies); phone files: `--lib real_phone -- --ignored --nocapture` with `LANTERNA_HDR_SAMPLES`.
SEE: features/image-mode, features/image-formats, features/hdr-photos, features/motion-photos, features/playback-engine
