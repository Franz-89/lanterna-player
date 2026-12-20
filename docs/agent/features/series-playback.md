---
type: Agent Card
title: Series playback
description: Episode recognition, skippable chapters, the skip button, the next-episode card and the sleep timer.
tags: [series, episodes, skip, next-episode, sleep-timer, chapters, windows]
status: active
source_kind: agent-written
timestamp: 2026-12-20T15:45:48+01:00
covers: [core/src/library/series.rs, core/src/library/series/**, core/src/media/chapters.rs, core/src/media/chapters/**, core/src/media/skip.rs, core/src/media/skip/**, core/src/media/next_episode.rs, core/src/media/next_episode/**, core/src/media/sleep.rs, core/src/media/sleep/**, windows/src/series.rs, windows/src/series/**]
src_hash: b5f727b2ea56
---
PURPOSE: watching a season without touching the player. Files are recognised as episodes (labels, order), chapters named intro/recap/credits/preview become skippable, the next episode starts by itself with a cancellable card, and a sleep timer stops playback (pause, close, suspend, shut down) with a fade.
ENTRY: core `library::series::{parse_name, parse_path, playlist_label, follows, episode_cmp}`; `media::chapters::{classify_title, skip_segments}`; `media::skip::SkipTracker`; `media::next_episode::NextEpisode`; `media::sleep::SleepTimer`. Windows `App::series_loaded` (new file), `App::on_series_timer` (`TIMER_SERIES`, 250 ms; `series_ensure_timer` starts it only while a skippable chapter with skip ≠ Never, an armed card (setting on, trigger, following episode, not cancelled), a visible prompt or the sleep timer has work; it stops itself, and is re-armed when a file loads, the playlist or repeat changes, or the two settings change), `App::series_file_ended` (end of file), commands `Command::SkipIntro` (X) and `Command::CycleSleepTimer` (T).
FLOW:
1. Load: `App::series_loaded` builds `SkipTracker` from `skip_segments(chapters, duration)` and the setting `skip_intro`; builds `NextEpisode` with `trigger_position`; the candidate is the next playlist item when `series::follows(current, next)`.
2. Tick: `tick_sleep` (timer, power countdown, volume fade), then while the picture is up `tick_skip` and `tick_next`; the clock is `App::epoch` in ms and the position is `st.position`.
3. Skip: `SkipTracker::update` returns the offer, the auto-skip delay (3 s) or a seek (Auto mode); `series/skip.rs` shows the pill (button, "Skipping in N s" or "<x> skipped" + Undo). Ask: the button stays while inside the chapter. Auto: seek after 3 s, Undo for 8 s. Never: no pill; the X key still skips.
4. Next episode: the card (`NextCard`, with a frame of the next file at 15 % of this file's length from `ThumbRequest::Next`) appears at `trigger_position` (start of a credits chapter in the second half of the file, else last 15 s) for 10 s while playing; the countdown ends in `step_file`. No card with repeat-file or an A-B loop. Enter = play now; Esc = cancel, but in full screen the first Esc leaves full screen and the second cancels (when no control has focus); the file then ends and stays at the end. Pause freezes the countdown (and the automatic skip's wait); time with the prompts hidden (PiP, loading, cast) does not count (`hold`, step capped at 500 ms); a seek away hides the card.
5. End of file: `FileEnd::Advanced` (next started), `Stop` (timer ran out or card cancelled: controls shown, no folder-repeat advance), `Continue` (usual rules).
6. Sleep: `set_sleep_timer` → `SleepTimer`; `tick_sleep` fades the volume over the last 10 s (`apply_fade`, user's volume kept in `Fade::base` and restored by `restore_volume`; `save_settings` and `set_volume` use it). Ended → `sleep_fire`: Pause, Close (`request_close`), Suspend/Shutdown → `begin_power_countdown`.
7. Power countdown: a worker thread shows the confirm dialog (`Buttons::SleepCountdown`: Cancel is the default button, "Do it now" the second) through `confirm::show_choice`; the tick shows a per-second OSD and at 30 s sets the stop flag; the answer returns as `CoreEvent::PowerAnswer(PowerAnswer::{Now, Cancelled, Expired})`; `on_power_answer` calls `run_power` for `Now`, or `Expired` when the deadline passed. Enter, Space, Esc and Cancel keep the PC on; a Cancel that arrives with the deadline still cancels. Fade: no end-of-file fade without a finite duration > 0.
DATA: settings `skip_intro` (`SkipMode` ask|auto|never, default ask), `auto_next_episode` (default on), `sleep_action` (default pause). The timer setting itself is not saved. Samples: `tools/make-samples.sh` → `samples/series/` (S01E01 and S01E10 with chapters, S01E02 without).
CONTRACT: `Episode{season,first,last}`; `Parsed{episode,series,series_title,title}`; `ChapterKind{Intro,Recap,Credits,Preview}`; `SkipSegment{kind,start,end}`; `SkipView{offer,auto_in_ms,undo_to,seek_to}`; `NextView{Hidden,Counting,PlayNow}`; `SleepSetting{Off,Minutes,EndOfFile,EndOfPlaylist}`; `SleepAction{Pause,Close,Suspend,Shutdown}`. OS calls sit behind `platform::power::Power` (`SystemPower`; tests use `fake::RecordingPower`); `App.series.power` holds it.
RULES:
- Episode markers: SxxExx (ranges -E02, E02E03), 1x02, "Episode/Episodio/Épisode/Folge/серия 2", 第N話, N화, bare E02, anime " - 02 ". Resolutions, years and codecs never count. Folder order is by episode only when every file parses as one; otherwise natural order.
- Chapter titles are matched whole (normalised: case, accents, digits and filler words dropped) against the ten languages plus release-group spellings; "Chapter 01", "Capitolo 01", release names never match. Caps: segment ≤ 600 s (credits 1200 s), ≥ 1 s; the last chapter ends at the duration.
- Episode ranges need an `E` (`S01E01-E02`) or a follower within 3 (`S01E01-02`); `S01E01-720` and `S01E01-10 Title` are single episodes. A dashed number has at most two digits (`Movie - 300` is a title).
- Prompts show only for local video with media loaded, not in audio mode, PiP, while casting or at end of file.
- Suspend and shutdown never run without the 30 s countdown; the countdown never runs in tests (seam).
- Sleep timer "end of file" stops the next-episode card; "end of playlist" plays through the files.
- Fade is skipped while casting or with passthrough audio.
GOTCHAS:
- The prompts are not in the bar: `Ui.prompts` (`series/prompts.rs`) has own glass layers in `Scene::prompts`, repainted at every present; hit-testing goes through `Ui::hit` first so they work with the controls hidden. Their widgets are `WidgetId::{Skip, NextPlay, NextCancel}` and are exposed to UI Automation as buttons (`App::prompt_ids`, `bar_info`).
- Esc and Cancel both keep the PC on; only an unanswered dialog closed by the stop flag counts as expired.
- The card's picture request shares the one-slot thumbnail worker with the seek tooltip (a newer request replaces a pending one); the worker starts only when a card shows. `SystemPower::suspend` runs on its own thread (the call returns after wake-up), `shutdown` runs `shutdown.exe` without a window and waits for it.
- `Fade::base` is the user's volume while fading: any volume change while fading replaces it.
- Verbose log lines (`--verbose`): `skip: prompt ...`, `skip: seeking to`, `next episode: card shown / cancelled / playing`, `sleep timer: set to / ended / countdown ... started / Suspend|Shutdown`.
CHANGE: new chapter words → `core/src/media/chapters.rs` tables + tests; new episode notation → `core/src/library/series.rs` scanner + tests; new sleep action → `SleepAction`, `series/sleep.rs`, menu, strings. Verify: `cargo test -p lanterna-core --lib series chapters skip next_episode sleep`, `cargo test -p lanterna series`, integration `episode_samples_open_in_season_order_with_their_skippable_chapters`.
SEE: features/playlist, features/settings-core, features/input-shortcuts, features/menus, features/dialogs, features/accessibility, features/osd, features/platform-services, domain/parity-matrix
