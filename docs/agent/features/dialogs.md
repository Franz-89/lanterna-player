---
type: Agent Card
title: Dialogs
description: Open-file pickers and the dark two-button confirmation dialogs on each platform, with the shared set of questions they ask.
tags: [dialogs, open, confirm]
status: active
source_kind: agent-written
timestamp: 2026-12-21T19:36:02+01:00
covers: [windows/src/dialogs/**, windows/src/dialogs.rs, macos/Sources/Lanterna/dialogs/**, linux/src/dialogs/**, linux/src/dialogs.rs]
src_hash: 4077737b09f0
---
PURPOSE: let the user pick media (several files make one playlist) or a subtitle file, enter a direct HTTP(S) address on Windows and Linux, and answer a yes/no style question in the app's own dark look instead of a light system message box. Questions come from other features (speech download, model deletion, translation offer, cast firewall).
ENTRY: Windows `dialogs::{pick_file, take_picked, ask, ask_with_check, ask_unless_stopped}` (`windows/src/dialogs.rs`, `dialogs/picker.rs`, `dialogs/confirm/show.rs`); Linux `Inner::{open_dialog, pick_file}` (`linux/src/dialogs/ui.rs`), `confirm::{ask, ask_linked, ask_with_check}`; macOS `AppDelegate.chooseFile` (`macos/Sources/Lanterna/app/AppDelegate+Open.swift`), `ConfirmDialog` (`macos/Sources/Lanterna/dialogs/ConfirmDialog.swift`).
FLOW:
1. Open (Windows): `pick_file(hwnd, message, PickKind::{Media, Subtitles})` spawns thread `lanterna-open-dialog` (COM apartment, `IFileOpenDialog`, multi-select, file-system paths only), stores the choice in `PICKED`, posts `message`; the UI thread calls `on_file_picked` → `take_picked` → `open_paths` (media) or `load_subtitles` (first file only). Paths are kept as the file system holds them (NTFS allows unpaired surrogates).
2. Open (Linux): `gtk::FileDialog` built by `open::dialog()` (filters Video/Audio from `VIDEO_EXTENSIONS` / `AUDIO_EXTENSIONS`, the same lists as the folder playlist), modal to the window; `dialog_open` flag blocks a second one; a non-local result (sftp://, trash://) shows the `not_local` error, cancel does nothing. Drops: `open::` picks every video/audio file (several become a playlist) else the first file.
3. Open (macOS): non-modal `NSOpenPanel` (playback keeps running), multi-select, no directories, accessory `FilterPopUp` (all media, video, audio, every file); `MediaFiles.request(from:)` turns URLs into an open request.
4. Confirm: caller passes text and `Buttons`; the dialog returns the answer (agree = first, default button).
5. Windows `confirm::show*` builds a modal child-window dialog owned by the caller's window with its own message loop on the calling thread (real child controls, so focus, hit testing and screen readers work; composition layer paints it); `ask` blocks, so call it from a worker thread. On failure it falls back to the system task dialog `system_ask` with the same words.
6. `ask_unless_stopped(…, stop)`: for a question belonging to a cancellable worker run; when the flag is set the dialog is not opened, or closes within a fraction of a second, answer no.
7. Explicit Insta360 LRV open with a complete original. Windows: `ask_full_resolution` in `dialogs/open_files.rs` runs `ask_unless_stopped` on a dialog worker; closing the dialog keeps the preview; engine shutdown withdraws the question. macOS: `AppDelegate.open` (every route: Finder, Dock, drop, recents, panel, address bar, command line) looks the original up off the main thread (`Insta360FullResolution`, core `full_resolution_for_lrv` through the bridge) and asks in an `NSAlert` sheet of the window (`ConfirmButtons.fullResolution`); nothing plays before the answer, Esc keeps the preview, and a later open ends the question and wins (`openGeneration`; the sheet of an ended question is waited for, so a second preview is asked about too), as does another route starting a file (`PlayerController.onStartingFile`: folder step, playlist item, next episode) and quitting (`dropPendingOpen`). The pointer and controls are shown and a minimised window restored before the sheet. With another sheet up or no visible window the preview plays unasked. A command-line preview waits as `pendingFile` only when its original is really there (an address never does).
8. Windows Open Address uses the same modal dark frame, focus loop and button layout with a native edit child. The composition layer leaves the edit rectangle transparent for the caret, selection and IME. The worker catches an unwinding panic and posts an error result so `on_address_picked` always clears the open flag.
DATA: none stored. `ask_with_check` returns the answer and the state of an initially unticked box (for "do not ask again" style options).
CONTRACT: button sets: `OkCancel`, `YesNo`, `Download` ("Download"/"Cancel"), `Translate` ("Yes, translate"/"No"), `DeleteKeep` (Windows and Linux: "Delete the model"/"Keep it", the default is delete). macOS `ConfirmButtons` has `okCancel`, `yesNo`, `download`, `translate`, `fullResolution` and uses the Windows wording. Labels come from `i18n` keys, so a language switch applies at once.
- `FullResolution` (Windows, macOS `fullResolution`): "Play at full resolution" (default) / "Keep the preview". No remembered choice.
- Windows `SleepCountdown`: "Cancel" (default) / "Do it now" for the sleep timer's suspend or shutdown countdown, read through `confirm::show_choice` (the pressed button, `None` for Esc or withdrawn); the caller closes it with the stop flag when the 30 s run out (features/series-playback).
RULES:
- Windows `open_paths_from` marks loading and dismisses the gear before requesting the new file.
- Explicit file opens cancel the current subtitle sync run as the new load begins.
- Never show a light system message box: Windows draws its own, Linux forces the dark `AdwAlertDialog`, macOS forces the dark appearance on `NSAlert`.
- Linux has no firewall prompt; its questions are speech-component download, speech-model deletion and the translation notices (`ask_linked` adds a link to the text).
- The Windows firewall/cast prompts and speech/translation questions are asked through `dialogs::ask*`; keep one wording across platforms.
- Linux Address (`Inner::address_dialog`, `dialogs/address.rs`) is an `adw::AlertDialog` with an entry that takes the focus and activates Open; a guard keeps one dialog open.
- File pickers accept local files. Windows Address submits HTTP(S) separately via `App::on_address_picked`. Typed and pasted addresses share the 8 KiB validation limit. Cancel and Esc keep playback untouched.
- Linux `confirm::ask_power` is the 30 s sleep-countdown `adw::AlertDialog` (Cancel default, "Do it now"); the caller closes it at the deadline and reads the answer with `PowerChoice`.
GOTCHAS:
- `windows/src/dialogs/open_files.rs` holds `App::open_paths*` (resets recent resume, thumbnails, AB loop, shows controls) and is the common entry for drops, command line, other instances and the picker; `open_external_paths` joins a burst of paths from another process.
- macOS `DebugAsk.swift` implements `--debug-ask`: shows every confirmation one after the other without the conditions that lead to them.
- Windows `ask` blocks the thread: never call it on the UI thread.
CHANGE: new question → add a `Buttons` variant and its label keys on the three platforms (`confirm::label_keys`, `Buttons::labels`, `ConfirmButtons.labels`) + strings in `shared/i18n`; new file type → `core/src/media/formats.rs` lists + the Linux filters + `MediaFiles.Filter` on macOS. Verify the `confirm/tests.rs`, `dialogs/tests.rs`, `open/tests.rs` unit tests and `--debug-ask`.
SEE: features/series-playback, features/network-playback, features/media-formats, features/playlist, features/speech-ui-windows, features/cast-ui-windows, features/i18n, features/drawing-primitives
