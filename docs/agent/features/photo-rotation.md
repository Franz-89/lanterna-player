---
type: Agent Card
title: Rotation saved in the photo
description: Turning a JPEG in the viewer writes its EXIF orientation in the file without a new compression - how the bytes are changed safely, when the save runs, what must keep using the orientation the picture was loaded with.
tags: [core, image, rotation, exif, files]
status: active
source_kind: agent-written
timestamp: 2026-12-24T22:43:30+01:00
covers: [core/src/image/rotate_file.rs, core/src/image/rotate_file/**, core/src/engine/player/rotation_save.rs, core/src/engine/player/rotation_save/**, core/tests/integration/rotation.rs, core/tests/integration/rotation_seek.rs]
src_hash: 81de8fa22d19
---
PURPOSE: a turn made in the viewer stays in the photo, at once and without loss. The file is the user's own: every doubt ends in "not saved", with the file as it was and the view turned.
ENTRY: `save_orientation(path, FileIdentity, new)`, `compose(orientation, quarter_turns)` (core/src/image/rotate_file.rs); `Shared::rotation_turned`, `check_rotation_save`, `rotation_settle`, `rotation_drain` (core/src/engine/player/rotation_save.rs); `PlayerListener::on_picture_rotation_saved(written)`.
FLOW:
1. Load of a plain JPEG file: `rotation_begin` keeps path, identity (size, modification time) and the orientation loaded.
2. `set_rotation` → `rotation_turned`: the net turn is due after `SAVE_DELAY` (700 ms) without another one; at once when the file is left or the player ends.
3. The event thread starts one worker at a time → `save_orientation` → listener. A failure shows `rotation_not_saved` in the apps; a success shows nothing.
4. `rotation_settle(path)` before a load: an unwritten turn of that file is written first, so the load shows it. `rotation_drain` at shutdown waits up to 5 s.
DATA: how the bytes change, first that applies:
- Orientation tag there → its two bytes in place.
- EXIF without the tag → a new IFD0 at the end of the same segment.
- No EXIF → a minimal segment after SOI or JFIF.
- The last two make a checked copy beside the file, then `ReplaceFileW`, or `rename` after `attributes::carry_over` (owner, ACL, extended attributes, creation date on macOS).
RULES:
- mpv keeps the picture it loaded: nothing reloads and the view rotation stays. Whatever is made later from the loaded file uses `FileCtx::image` (the loaded orientation), which a save never updates, or it would be turned twice.
- Inserted bytes move the gain map and the motion clip: `rotation_moved` shifts their offsets.
- Refused: file changed since it was read, read-only (also a read-only volume or mount, as the Flatpak shows the user's folders; on macOS also a file locked in Finder, asked before `copyfile` gives the lock to the copy, which could then not be removed), not parsing to its end of image, two Orientation tags, full EXIF segment, over 256 MB, picture index (MPF) before the insertion, an attribute that cannot be kept.
- Only JPEG. Other formats, converted pictures, animations and the 360 view turn on the view only, with no notice.
GOTCHAS:
- The clip inside a motion photo has its own rotation: opened again, a turned photo plays its clip as it was recorded.
- The rewrite breaks hard links; the in-place change does not.
- HDR cache names carry the orientation (`hdr_name`), since one file can be rendered with two.
CHANGE: another format → its own branch in `save_orientation` and in `savable_file`, with byte fixtures for damaged files. Verify `cargo test -p lanterna-core --lib rotat` and `--test integration rotation` (real libmpv; the tests work on copies).
SEE: features/image-mode, features/image-formats, features/hdr-photos, features/motion-photos, features/playback-engine
