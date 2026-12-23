---
type: Agent Card
title: Photo editor panel and crop frame
description: Core's model of the editor's panel and of the crop frame over the picture - parts, tabs, sliders, curve graph, questions, pointer, keyboard, screen reader words, and the requests the app runs.
tags: [panels, image, editor, core, accessibility]
status: active
source_kind: agent-written
timestamp: 2026-12-23T11:47:07+01:00
covers: [core/src/panels/photo_edit.rs, core/src/panels/photo_edit/**]
src_hash: f748f5e0a3da
---
PURPOSE: one model of the whole interface of the photo editor; an app paints what it lists and forwards pointer and keys.
ENTRY: `EditPanel` (panels/photo_edit.rs): `new(&EditStart, EditState, height, PanelTexts)`; `parts()` → `PartView`s in Tab order; `pointer_*`, `key`, `wheel`, `press`, `set_value` (screen readers), `editor_key` (keys of the whole editor); over the picture `set_picture`, `picture_down/move/up`, `picture_cursor`, `crop_frame()` → `CropFrame`.
FLOW: input → `Vec<EditRequest>` → the app runs them in order on the player (each names its `Player::edit_*`) → `set_state(edit_state())`. `AskLosses` → `edit_will_lack` → `ask_overwrite`; end of a save → `save_finished`; closing always through `request_close`.
RULES:
- A drag is `BeginGesture`, `Set`..., `Commit`: one step to undo. A run of keys on one part is one step too; the app calls `settle` `KEY_RUN` after the last key while `settles()`.
- Questions (overwrite, unsaved changes) are a `Page` of the panel; the focus starts on the button that changes nothing.
- `PartId` numbers are the ids for assistive clients: never used again for another part.
- Every `Refusal`, `Dropped` and `EditError` has a text (words.rs, matches without `_`).
- The crop tool is on only while the Crop tab is open; the panel opens on Light.
- A tab row and a group of choices are one Tab stop, the arrows choose.
- The histogram is worked out only while `wants_histogram()`.
GOTCHAS:
- Shape and angle fit the crop the user made (`Wish`), so going back restores it; `image/edit/room.rs` says where a crop may be without empty corners.
- Panel coordinates are DIPs, those of the picture physical pixels of the surface.
- In a low panel the footer scrolls with the content (`footer_top()` is `None`).
CHANGE: new adjustment → its slider in sliders.rs, a `PartId` with a new number, the place in layout.rs, texts in `text_ids`. Verify `cargo test -p lanterna-core --lib photo_edit`.
SEE: features/photo-editor, features/photo-edit-session, features/photo-save, features/panel-models, features/panels-scaffold, features/i18n
