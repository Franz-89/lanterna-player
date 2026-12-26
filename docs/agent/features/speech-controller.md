---
type: Agent Card
title: Controller of the generated and translated subtitles
description: The pure state machine every app drives for the speech features - inputs and actions, what belongs to a file load, how a run follows the audio, automatic translation, the track swaps - and the driver that carries out the actions without a window.
tags: [speech, state-machine, translation, controller]
status: active
source_kind: agent-written
timestamp: 2026-12-26T12:26:46+01:00
covers: [core/src/subtitles/mod.rs, core/src/subtitles/controller.rs, core/src/subtitles/controller/**, core/src/subtitles/driver.rs, core/src/subtitles/driver/**]
src_hash: 3c3832b498d3
---
PURPOSE: the film subtitles (`core/src/subtitles`) over the recognition and translation of `core/src/speech`: decide once, for Windows, Linux and macOS, what happens when a file loads, the audio changes, a thread answers or the user presses a button. `Controller::on(Input) -> Vec<Action>` has no lock, no thread and no callback, so a test replays any order of events; the apps translate their events into inputs, carry out the actions and own words, dialogs and drawing.
ENTRY: core/src/subtitles/controller.rs (`Controller::on`, file loads, deletion of the models, read-only answers for menus and settings), controller/types.rs (`Input`, `Action`, `Work`, `PlayerWork`, `Notice`, `Change`, `Media`, `Playback`, `Surroundings`, `Abilities`)
- generation: controller/generation.rs (`start_generation`, `follow_audio`, `look_up_generated`)
- not used by subtitles: `SpeechEvent::Cues` and `percent`, `complete` of `Cached`
- translation: controller/translation.rs (`begin_translation`, `text_grew` over `speech::follow::Follow`, `translate_event`)
- automatic translation: controller/automatic.rs (`check`, `Automatic`, `Engine`, `automatic_ended`, `sync_working`); the single rules are in `subtitles/auto_translate.rs`
- one track in the player: controller/swap.rs (`Swap`: wanted, shown, on its way)
- driver: driver.rs (`Driver<P>::{work, job, moved_to, runner}`, `PlayerJob::run`) over `speech::runner::Runner`, needs `pinned-download`
- what the runs are asked with: subtitles/mod.rs `caller` (the words of the download questions, "subtitle lines" for the prompt, the copy next to the video when the run completes)
- what the tracks of the player say: `subtitles/source.rs` (features/speech-generation)
- apps: `speech/speech_ui.rs` (Windows `App::speech_tell`/`speech_do`, Linux `Inner::speech_tell`/`speech_do`), `macos/ffi/src/speech_ctl.rs` (`Shared::tell`/`act`)
FLOW:
1. The app reports `Input::Surroundings` (settings, interface language, casting, a panel open, the models in use elsewhere) before every other input; nothing is copied while they are the ones known. `Input::Playback` comes up to ten times a second: `Controller::notices` says whether more than the position changed, and only then the app needs its settings.
2. `on` updates the state, then lets `follow_audio`, `look_up_generated`, `check` and `sync_working` look at it, whatever the input was: each does nothing until all it waits for is there.
3. Actions are carried out in order, after the app let go of its own state. `Action::Work` goes to `Driver::work`, `Action::Player` to the player's queue as a `PlayerJob`, the rest is the app's (`Notice` kinds are worded and coloured there, `Save(Change)` keeps a setting, `AskAutomatic`, `WithdrawQuestion`, `ConfirmDelete` are dialogs).
4. Answers come back as `Input::Event(SpeechEvent)`. A run is in the state before its start action is returned, so no event can come too early; the driver reports a run that could not start as `Finished`.
RULES:
- File loads: `Input::Opening`, `Loaded` and `Closed` carry the new number of `events::file_changed`. A run ends with the load it started on, a reload of the same path included. An open that is refused (`OpenRefused`; without an `Opening` before it, it is ignored) changes nothing for the file that plays: its runs go on, and what fell into the moment is asked again: a swap (it still selects if it was to select, and removes what an unheard swap may have added: `Swap::interrupt`), a lookup, the source of a translation (`find_source`). A translation that had hidden the original is still selected with its first text.
- `Controller::asks`: an offer, the question before the deletion, or a question of a run (`platform::ask_user` counts them) waits for its answer. The next file does not start by itself meanwhile (features/series-playback).
- The playback known at a load counts only when it already names the new file and the file before had another path (`Now::fresh`); after `UserChoseSubtitle` nothing is decided until the next playback report (`Now::choosing`).
- Audio switch: generated subtitles that are shown and say what the audio said follow it (`source::follows_audio`, `generated_source`: a run that already moved counts, whatever is on screen); what is saved for the new audio shows while the run gets ready (`shows_cached`). An external audio file is no switch. Any other subtitles stay, and so does the run.
- Track: one swap at a time; the text that grew meanwhile makes one more. Language, stream and key are those of the entry the player shows, taken over only when it answered with a track id. `Select` says whether an add selects: the first text of a run the user asked for always, any other only when the player has no such track yet, never against a later choice of the user (`UserChose` is read when the command runs). A swap that fails is tried again with the next text, or at once when one came meanwhile.
- Translation: the latest start wins. A run that ends `UpTo` waits in `Follow` for its generated entry to grow; a run by hand keeps it over a reload of the file, an automatic one does not.
- A new translation model or a processor check made elsewhere (`Settings` changed under the controller) looks at the engine again.
- Automatic: `check` asks for the saved translation first, then the engine (`Work::ProbeEngine`, once until something changes), then decides. No probe when only an offer is left and none may be made. With the option off it offers once per file; with it on it starts when the engine is ready. An opt-in (`opt_in` number) is decided only by a run started under it: refusal, failed download or too slow turn the option off; `NotReady` looks again once; a card not known for sure is read again and never turns the option off. A run with a processor to measure is not silent. When only little free memory stands in the way (`Local::passing`, or a silent start that ends `NotReady`), the engine is looked at again after every 5 s of playback.
- `Input::AutomaticOption` is reported before the surroundings with the changed setting; a run that starts first is not one of the opt-in, and stopping it would leave the option on.
- A cast ends both runs when it begins and nothing comes back by itself. Nothing starts while the models may be deleted; a deletion is refused while a run uses the models or another feature does (`Surroundings::models_in_use`, the transcript's `busy`), also when that began under the open question. `Controller::deleting` tells that feature to start nothing meanwhile.
- While `models_in_use`, `check` does nothing and `check_processor` answers `ModelsBusy`: the runner keeps one run of a kind, so a run started here would end the other feature's. The surroundings that free the models call `check` again, and a pending setup goes on. The app reports the new value right after carrying out the transcript's actions, before the next event.
- `Input::Shutdown` ends everything; later inputs give no action.
- A command made for another file load than the current one does nothing, nor does a question about a track when the player went to another file by itself (`Player::plays`); one the player drops is still answered (`Drop for PlayerJob`).
GOTCHAS:
- `events::file_session` is one number for the whole process: tests with a real player run one at a time.
- `controller/tests/random.rs` plays random orders of everything against a small world and checks what must always hold (one run of a kind, one swap at a time, no work for a dropped run, every text shown, everything ends). A failure names its seed: `LANTERNA_SPEECH_SEED=<n>` prints that one, `LANTERNA_SPEECH_SEEDS=<n>` plays more. A new input or action belongs in it.
- `Verdicts` holds the saved and the session-only processor check; the debug overrides are applied by the runner.
- Inputs that change more than one thing are fine, but an app must not call `on` for its own effect inside an action list and expect the order to hold: the Mac queues actions, the others run them on one thread.
CHANGE: a new rule → the matching file in `controller/` with a test that replays the order of events (`controller/tests*`, words of `tests.rs::word`); a new effect → `Action` or `Work` and all three apps; a new thing the threads say → `run.rs` and `event`/`translate_event`, also of the transcript (features/transcript). A rule both machines need goes in `speech` (`follow`, `restarts_percent`, `rounded_speed`, `models_busy`). Verify: `cargo test -p lanterna-core subtitles`, `cargo test -p lanterna-ffi speech_ctl` (real player).
SEE: features/speech-generation, features/speech-translation, features/speech-ui-windows, features/speech-ui-linux, features/speech-ui-macos, domain/lifecycles
