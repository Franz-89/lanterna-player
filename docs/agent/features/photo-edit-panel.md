---
type: Agent Card
title: Photo editor panel and crop frame
description: Core's model of the editor's panel and of the crop frame over the picture - parts, tabs, sliders, curve graph, questions, pointer, keyboard, screen reader words, and the requests the app runs.
tags: [panels, image, editor, core, windows, macos, linux, accessibility]
status: active
source_kind: agent-written
timestamp: 2026-12-26T16:08:52+01:00
covers: [core/src/panels/photo_edit.rs, core/src/panels/photo_edit/**, windows/src/panels/photo_edit.rs, windows/src/panels/photo_edit/**, linux/src/panels/photo_edit.rs, linux/src/panels/photo_edit/**, macos/ffi/src/photo_edit.rs, macos/ffi/src/photo_edit/**, macos/Sources/Lanterna/panels/photo_edit/**, macos/Tests/LanternaTests/panels/photo_edit/**]
src_hash: dcf38fb995da
---
PURPOSE: one model of the whole interface of the photo editor; an app paints what it lists and forwards pointer and keys.
ENTRY: `EditPanel` (panels/photo_edit.rs): `new(&EditStart, EditState, height, PanelTexts)`; `parts()` → `PartView`s in Tab order; `spoken()` + `newly_spoken(before, after)` → the texts a screen reader reads aloud when they come or change (Windows, Linux; Swift filters `PartView.spoken` itself); `pointer_*`, `key`, `wheel`, `press`, `set_value` (screen readers), `editor_key` (keys of the whole editor); over the picture `set_picture`, `picture_down/move/up`, `picture_cursor`, `crop_frame()` → `CropFrame`. The open editor beside it: `EditFlow` (panels/photo_edit/flow.rs) with `EditOpening`, `EditQueue`, `HistogramThread`; places in place.rs, the painted crop frame in shape.rs (`CropFrame::shape`).
FLOW: input → `EditFlow::input`/`pointer_*`/`picture_*`/`key(&mut panel, ..)` → the requests of the panel go to its `EditQueue`, which merges `Set`s that piled up → `EditTodo` says what is left for the app: `requests` (run `EditQueue::run` on the thread of the player's commands), `histogram` (`HistogramThread::ask`), `picture` (read where the picture lies for `PICTURE_FOLLOW`: every app calls `EditFlow::follow_picture(panel, scale, || player.edit_picture_rect())` on the main thread, at once and on its follow timer; the read is one short lock of the player, never the player's queue), `closed` (take the panel down, then run what waited). The player answers with `EditAnswer`s → `EditFlow::hear`, which drops a state older than the last requests. Closing always through `request_close`; `end(tell)` closes without a question.
- Windows: `App::toggle_photo_edit` (windows/src/panels/photo_edit/open.rs) asks `begin_edit` on the engine worker; the panel opens with the answer (`EditNews::Begun`), if `EditOpening` still wants it. `edit_step` gives input to the flow, `edit_apply` carries out the `EditTodo`; answers come as `EditNews::Answer` with their `SessionId`.
- A save dialog of the app: it runs the queue with `run_asking_place`, so a copy that cannot go beside the picture comes back as `EditAnswer::ChoosePlace`; the panel stays in the saving state until `EditFlow::save_to` (sends `SaveTo`) or `save_dropped` (no message, edits kept, the wait for closing forgotten). Only Linux does (linux/src/panels/photo_edit/place.rs). It also asks when the picture's path is still a document portal path (`portal::is_document`, `host_paths` could not turn it back), writable or not: the dialog then has no initial folder; the dialog is cancelled when the editor closes.
- Linux: `Inner::toggle_photo_edit` (linux/src/panels/photo_edit/open.rs), like Windows on the player's queue of the controller, with `edit_do` and `edit_carry_out`; whoever would leave the picture calls `leave_editor_for` or `after_editor`, and what the desktop asks (a second launch with a file, MPRIS Next, Previous and OpenUri) goes through `open_from_desktop` and `step_from_desktop`. Closing the window from there waits for the main loop: GTK ignores a close asked inside a close request.
- macOS: the bridge object of macos/ffi/src/photo_edit.rs owns the `EditPanel`, its `EditFlow` and the histogram thread; Swift paints its records (`PhotoEditController`, `PhotoEditContentView`, `CropFrameView`) and forwards input. `PlayerController.leaveFirst` holds every step to another file until the question is answered.
RULES:
- What two apps would decide the same way goes in flow.rs, place.rs or shape.rs; an app keeps timers, cursors, focus, windows, colours and what waits for the editor to close (forgotten once `EditFlow::leaving` is false).
- After a save the app shows `saved_text(file, Saved::dropped)` (words.rs). Of the losses of a copy only `Transparency` is in it, and then the app shows it as a warning; a screenshot of the editor has its own message and names none.
- The app carries out an `EditTodo` with the panel and the flow free again: it may close the editor or open another file.
- A drag is `BeginGesture`, `Set`..., `Commit`: one step to undo. A run of keys on one part is one step too; the app calls `settle` `KEY_RUN` after the last key while `settles()`.
- Questions (overwrite, unsaved changes) are a `Page` of the panel; the focus starts on the button that changes nothing.
- `PartId` numbers are the ids for assistive clients: never used again for another part.
- Every `Refusal`, `Dropped` and `EditError` has a text (words.rs, matches without `_`).
- The crop tool is on only while the Crop tab is open; the panel opens on Light.
- A tab row and a group of choices are one Tab stop, the arrows choose.
- The histogram is worked out only while `wants_histogram()`.
- Windows: whoever would close the editor (another panel, another file, closing the window) goes through `leave_editor_for(next)`; `next` runs once the changes are saved or given up, never when the user stays.
- While editing the picture gets the space beside the panel (`picture_width`; Windows `place_container`), so the crop frame is never under it; `MediaProfile::while_editing` switches off rotation, slideshow, 360, fill, aspect and cast for bar, menus and keys.
- The histogram has a thread of its own (flow/histogram.rs) that starts with the first question and ends with the session.
- macOS and Linux draw the preview themselves: `EditPassDrawer` (macos/Sources/Lanterna/video) and linux/src/video/edit_pass.rs, both over core's `gl_pass::EditPreviewPass`, make their GL objects with the first pass and free them when `edit_pass` is `None`; when the shader does not build, the picture shows without the changes and the log says so.
GOTCHAS:
- `EditFlow::hold()` keeps its value after the end, so that Windows can let the mouse go.
- Backspace is the panel's Delete key on macOS only; elsewhere the app sets `EditKeyDown::delete`.
- Windows: the panel lives in the compositor (`SettingsUi::edit`); when that is made again `park_photo_edit` and `restore_photo_edit` carry it over.
- Windows: with unsaved changes several files opened one after the other from Explorer keep only the last.
- Shape and angle fit the crop the user made (`Wish`), so going back restores it; `image/edit/room.rs` says where a crop may be without empty corners.
- Panel coordinates are DIPs, those of the picture physical pixels of the surface.
- In a low panel the footer scrolls with the content (`footer_top()` is `None`).
CHANGE: new adjustment → its slider in sliders.rs, a `PartId` with a new number, the place in layout.rs, texts in `text_ids`. Verify `cargo test -p lanterna-core --lib photo_edit`.
SEE: features/accessibility, features/video-render-macos, features/video-render-linux, features/photo-editor, features/photo-edit-session, features/photo-save, features/panel-models, features/panels-scaffold, features/i18n
