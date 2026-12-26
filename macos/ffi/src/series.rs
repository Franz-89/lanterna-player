//! Series playback for the Swift app: the skip button, the next-episode countdown, the sleep timer with its
//! power countdown and the intro found by sound are one object, [`SeriesSession`], around the core's
//! `SeriesSession`. Swift tells it what happens and what it knows ([`SeriesFacts`]) and runs the
//! [`SeriesEffect`]s it returns, in order. The intro side (files, reports) is in `intro.rs`.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use lanterna_core as lc;
use lanterna_core::controls::notice::Severity;
use lanterna_core::media::chapters::ChapterKind as CoreKind;
use lanterna_core::media::intro::session::IntroReport;
use lanterna_core::media::series_session as ss;
use lanterna_core::media::{next_episode, prompts, skip, sleep};

use crate::mirror::mirror_enum;
use crate::strings::by_id;
use crate::sync::lock_unpoisoned;
use crate::*;

/// What a skippable chapter holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ChapterKind {
    Intro,
    Recap,
    Credits,
    Preview,
}

mirror_enum!(CoreKind, ChapterKind; Intro, Recap, Credits, Preview);

/// What "Skip intro and credits" does in a skippable chapter: ask, skip by itself, or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SkipMode {
    Ask,
    Auto,
    Never,
}

mirror_enum!(lc::SkipMode, SkipMode; Ask, Auto, Never);

/// What the sleep timer does when it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SleepAction {
    Pause,
    Close,
    Suspend,
    Shutdown,
}

mirror_enum!(sleep::SleepAction, SleepAction; Pause, Close, Suspend, Shutdown);

/// What the sleep timer waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SleepSetting {
    Off,
    Minutes { minutes: u32 },
    EndOfFile,
    EndOfPlaylist,
}

impl From<sleep::SleepSetting> for SleepSetting {
    fn from(s: sleep::SleepSetting) -> Self {
        match s {
            sleep::SleepSetting::Off => SleepSetting::Off,
            sleep::SleepSetting::Minutes(minutes) => SleepSetting::Minutes { minutes },
            sleep::SleepSetting::EndOfFile => SleepSetting::EndOfFile,
            sleep::SleepSetting::EndOfPlaylist => SleepSetting::EndOfPlaylist,
        }
    }
}

impl From<SleepSetting> for sleep::SleepSetting {
    fn from(s: SleepSetting) -> Self {
        match s {
            SleepSetting::Off => sleep::SleepSetting::Off,
            SleepSetting::Minutes { minutes } => sleep::SleepSetting::Minutes(minutes),
            SleepSetting::EndOfFile => sleep::SleepSetting::EndOfFile,
            SleepSetting::EndOfPlaylist => sleep::SleepSetting::EndOfPlaylist,
        }
    }
}

/// The length of the next-episode countdown in milliseconds.
#[uniffi::export]
pub fn next_episode_countdown_ms() -> u64 {
    next_episode::COUNTDOWN_MS
}

/// Whether `next` is the episode that follows `current` in the same series.
#[uniffi::export]
pub fn episode_follows(current: String, next: String) -> bool {
    lc::library::series::follows(Path::new(&current), Path::new(&next))
}

/// The playlist row text of an episode (`S01E04 · Title`); `None` for a file that is not one.
#[uniffi::export]
pub fn episode_label(path: String) -> Option<String> {
    lc::library::series::playlist_label(Path::new(&path))
}

/// The minutes the sleep timer offers, shortest first.
#[uniffi::export]
pub fn sleep_minutes() -> Vec<u32> {
    sleep::SLEEP_MINUTES.to_vec()
}

/// Whether a chapter of this kind sits at the end of the video (credits, preview).
#[uniffi::export]
pub fn chapter_is_end(kind: ChapterKind) -> bool {
    CoreKind::from(kind).is_end()
}

/// What the person did with the countdown dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PowerChoice {
    Now,
    Cancel,
    Closed,
}

mirror_enum!(sleep::PowerChoice, PowerChoice; Now, Cancel, Closed);

/// The keys that can act on the next-episode button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NextKey {
    Escape,
    Enter,
}

mirror_enum!(prompts::NextKey, NextKey; Escape, Enter);

/// What a key does to the next-episode button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PromptKeyAction {
    Cancel,
    PlayNow,
}

mirror_enum!(prompts::PromptKeyAction, PromptKeyAction; Cancel, PlayNow);

/// What a key does to the next-episode button; `modified`: a modifier key is down.
#[uniffi::export]
pub fn next_prompt_key(
    key: Option<NextKey>,
    modified: bool,
    repeat: bool,
    has_focus: bool,
    prompt_active: bool,
) -> Option<PromptKeyAction> {
    prompts::next_prompt_key(
        key.map(Into::into),
        modified,
        repeat,
        has_focus,
        prompt_active,
    )
    .map(Into::into)
}

// MARK: The session

/// What the skip button shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SkipShown {
    Hidden,
    /// The button for a chapter of this kind.
    Offer {
        kind: ChapterKind,
    },
    /// The message and the undo button after an automatic skip.
    Undo {
        kind: ChapterKind,
    },
}

impl From<skip::SkipShown> for SkipShown {
    fn from(s: skip::SkipShown) -> Self {
        match s {
            skip::SkipShown::Hidden => SkipShown::Hidden,
            skip::SkipShown::Offer(kind) => SkipShown::Offer { kind: kind.into() },
            skip::SkipShown::Undo(kind) => SkipShown::Undo { kind: kind.into() },
        }
    }
}

/// What the app knows at the moment of a call. The playback state is the player's in this window, also while
/// a TV plays. The system can always suspend and shut down.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct SeriesFacts {
    /// The app's monotonic clock, in milliseconds.
    pub now_ms: u64,
    pub position: f64,
    pub paused: bool,
    pub eof_reached: bool,
    /// The sound goes to a receiver undecoded: its volume cannot fade.
    pub passthrough: bool,
    /// A file is open.
    pub has_media: bool,
    /// Another file was asked for and is not open yet.
    pub loading: bool,
    /// The open file has series features (its profile).
    pub series_profile: bool,
    pub pip: bool,
    pub casting: bool,
    /// A panel is open or still fading out.
    pub overlay_open: bool,
    /// A modal question about the open file waits for its answer.
    pub question_open: bool,
    /// The file is the last one a step forward can reach.
    pub is_last: bool,
    /// A step forward reaches a file with the repeat mode as it is.
    pub can_step: bool,
    /// The files of the playlist were chosen together.
    pub selection: bool,
    pub repeat: Repeat,
    /// An A-B loop, or its first point, is set.
    pub ab_loop: bool,
    pub skip_mode: SkipMode,
    /// The setting "next episode automatically".
    pub auto_next: bool,
    pub sleep_action: SleepAction,
    /// A batch of file conversions runs or is about to.
    pub converting: bool,
}

impl From<SeriesFacts> for ss::Facts {
    fn from(f: SeriesFacts) -> Self {
        ss::Facts {
            now_ms: f.now_ms,
            position: f.position,
            paused: f.paused,
            eof_reached: f.eof_reached,
            passthrough: f.passthrough,
            has_media: f.has_media,
            loading: f.loading,
            series_profile: f.series_profile,
            pip: f.pip,
            casting: f.casting,
            overlay_open: f.overlay_open,
            question_open: f.question_open,
            is_last: f.is_last,
            can_step: f.can_step,
            selection: f.selection,
            repeat: f.repeat.into(),
            ab_loop: f.ab_loop,
            skip_mode: f.skip_mode.into(),
            auto_next: f.auto_next,
            sleep_action: f.sleep_action.into(),
            can_suspend: true,
            can_shutdown: true,
            converting: f.converting,
        }
    }
}

/// How serious a notice is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SeriesSeverity {
    Info,
    Warning,
    Error,
}

impl From<Severity> for SeriesSeverity {
    fn from(severity: Severity) -> Self {
        match severity {
            Severity::Info => SeriesSeverity::Info,
            Severity::Warning => SeriesSeverity::Warning,
            Severity::Error => SeriesSeverity::Error,
        }
    }
}

/// A message over the video, in words.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SeriesNotice {
    pub text: String,
    pub severity: SeriesSeverity,
    /// How long it stays, in seconds, when not as long as others of its severity.
    pub hold_seconds: Option<f64>,
}

impl From<ss::Notice> for SeriesNotice {
    fn from(notice: ss::Notice) -> Self {
        SeriesNotice {
            text: notice.text(&by_id),
            severity: notice.severity().into(),
            hold_seconds: notice.hold_ms().map(|ms| ms as f64 / 1000.0),
        }
    }
}

/// The next-episode button while its countdown runs.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NextButton {
    /// What was left of the countdown when the effect was made.
    pub remaining_ms: u64,
    /// The countdown moves; otherwise its fill stands still.
    pub running: bool,
    /// The label of the following episode.
    pub episode: String,
    /// The button was not on screen before: a screen reader hears of it.
    pub appeared: bool,
}

impl From<ss::NextButton> for NextButton {
    fn from(b: ss::NextButton) -> Self {
        NextButton {
            remaining_ms: b.remaining_ms,
            running: b.running,
            episode: b.episode,
            appeared: b.appeared,
        }
    }
}

/// Something the app does now. `load` is the app's own number of a load of a file.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SeriesEffect {
    /// Shows, changes or removes the skip button.
    Skip {
        shown: SkipShown,
        /// Whole seconds until the automatic skip.
        auto_in_secs: Option<u64>,
        /// The button was not on screen before: a screen reader hears of it.
        appeared: bool,
    },
    /// Shows, changes or removes the next-episode button.
    Next {
        button: Option<NextButton>,
    },
    /// Seeks in this load; nothing happens when another file is open by then.
    Seek {
        load: i64,
        target: f64,
    },
    /// Plays the file after this load, unless another file is open by then.
    PlayNext {
        load: i64,
        at_end: bool,
    },
    /// The question that held the end of the file on the TV was answered: the app does what it does when a
    /// cast file ends.
    CastNext,
    /// Asks the player for this fraction of the user's volume (1: the user's volume).
    FadeGain {
        gain: f64,
    },
    Pause,
    /// Closes the player.
    Close,
    /// Shows the question before suspend or shutdown. Its answer comes back with this `id`, through
    /// `power_answered`; a dialog that cannot be shown answers cancelled.
    AskPower {
        id: u64,
        text: String,
    },
    /// The text of the open question with the seconds left.
    PowerSeconds {
        text: String,
    },
    /// Closes the question from the app: closed without a button, it reads as withdrawn.
    ClosePower {
        id: u64,
    },
    /// Saves what a computer that goes down would lose, then suspends or shuts down.
    RunPower {
        action: SleepAction,
    },
    Notice {
        notice: SeriesNotice,
    },
}

fn effect(effect: ss::Effect<i64>) -> SeriesEffect {
    match effect {
        ss::Effect::Skip {
            shown,
            auto_in_secs,
            appeared,
        } => SeriesEffect::Skip {
            shown: shown.into(),
            auto_in_secs,
            appeared,
        },
        ss::Effect::Next(button) => SeriesEffect::Next {
            button: button.map(Into::into),
        },
        ss::Effect::Seek { load, target } => SeriesEffect::Seek { load, target },
        ss::Effect::PlayNext { load, at_end } => SeriesEffect::PlayNext { load, at_end },
        ss::Effect::CastNext => SeriesEffect::CastNext,
        ss::Effect::FadeGain(gain) => SeriesEffect::FadeGain { gain },
        ss::Effect::Pause => SeriesEffect::Pause,
        ss::Effect::Close => SeriesEffect::Close,
        ss::Effect::AskPower {
            id,
            action,
            seconds,
        } => SeriesEffect::AskPower {
            id,
            text: ss::power_question(&by_id, action, seconds),
        },
        ss::Effect::PowerSeconds { action, seconds } => SeriesEffect::PowerSeconds {
            text: ss::power_question(&by_id, action, seconds),
        },
        ss::Effect::ClosePower { id } => SeriesEffect::ClosePower { id },
        ss::Effect::RunPower(action) => SeriesEffect::RunPower {
            action: action.into(),
        },
        ss::Effect::Notice(notice) => SeriesEffect::Notice {
            notice: notice.into(),
        },
    }
}

pub(crate) fn effects(list: Vec<ss::Effect<i64>>) -> Vec<SeriesEffect> {
    list.into_iter().map(effect).collect()
}

/// Told, from a worker thread, that reports of the intro search wait: the app calls `intro_reports` on the
/// main thread.
#[uniffi::export(with_foreign)]
pub trait SeriesObserver: Send + Sync {
    fn reports_waiting(&self);
}

/// Series playback of one window.
#[derive(uniffi::Object)]
pub struct SeriesSession {
    pub(crate) inner: Mutex<ss::SeriesSession<i64>>,
    /// Reports of the intro session that were not handed to the core yet.
    pub(crate) reports: Arc<Mutex<VecDeque<IntroReport>>>,
    pub(crate) observer: Arc<dyn SeriesObserver>,
    pub(crate) attached: AtomicBool,
}

impl SeriesSession {
    /// Runs one call of the core session and turns its effects into the app's.
    pub(crate) fn run(
        &self,
        call: impl FnOnce(&mut ss::SeriesSession<i64>) -> Vec<ss::Effect<i64>>,
    ) -> Vec<SeriesEffect> {
        let list = call(&mut lock_unpoisoned(&self.inner));
        effects(list)
    }
}

#[uniffi::export]
impl SeriesSession {
    #[uniffi::constructor]
    pub fn new(observer: Arc<dyn SeriesObserver>) -> Arc<SeriesSession> {
        Arc::new(SeriesSession {
            inner: Mutex::new(ss::SeriesSession::default()),
            reports: Arc::default(),
            observer,
            attached: AtomicBool::new(false),
        })
    }

    /// A new file is open. `following`: the label of the next file of the playlist when it is the following
    /// episode.
    pub fn loaded(
        &self,
        load: i64,
        chapters: Vec<Chapter>,
        file: IntroInput,
        following: Option<String>,
        facts: SeriesFacts,
    ) -> Vec<SeriesEffect> {
        let chapters: Vec<lc::Chapter> = chapters
            .into_iter()
            .map(|c| lc::Chapter {
                title: c.title,
                start: c.start,
            })
            .collect();
        let intro = file.core();
        self.run(|s| {
            let open = ss::OpenFile {
                load,
                path: Path::new(&file.path),
                series: facts.series_profile,
                duration: file.duration,
                chapters: &chapters,
                intro: intro.as_ref(),
            };
            s.loaded(open, following, &facts.into())
        })
    }

    /// The open file reloaded as its preview: the same file under a new load.
    pub fn preview_loaded(&self, load: i64) {
        lock_unpoisoned(&self.inner).preview_loaded(load);
    }

    /// The file went away: it failed, or nothing is open any more.
    pub fn closed(&self) -> Vec<SeriesEffect> {
        self.run(|s| s.closed())
    }

    /// Another file was asked for, or a request for one was refused or failed.
    pub fn file_requested(&self) -> Vec<SeriesEffect> {
        self.run(|s| s.file_requested())
    }

    /// A TV plays now.
    pub fn cast_started(&self) -> Vec<SeriesEffect> {
        self.run(|s| s.cast_started())
    }

    /// The playlist changed (a file opened, shuffle, repeat, rows added, removed or moved).
    pub fn playlist_changed(
        &self,
        following: Option<String>,
        facts: SeriesFacts,
    ) -> Vec<SeriesEffect> {
        self.run(|s| s.playlist_changed(following, &facts.into()))
    }

    /// A setting the buttons depend on changed: skip mode, automatic next episode, repeat, A-B loop.
    pub fn settings_changed(&self, facts: SeriesFacts) -> Vec<SeriesEffect> {
        self.run(|s| s.settings_changed(&facts.into()))
    }

    /// Playback was paused or resumed, or reached or left its end.
    pub fn state_changed(&self, facts: SeriesFacts) -> Vec<SeriesEffect> {
        self.run(|s| s.state_changed(&facts.into()))
    }

    /// Whether the clock has work.
    pub fn needs_clock(&self, facts: SeriesFacts) -> bool {
        lock_unpoisoned(&self.inner).needs_clock(&facts.into())
    }

    /// One beat of the clock.
    pub fn tick(&self, facts: SeriesFacts) -> Vec<SeriesEffect> {
        self.run(|s| s.tick(&facts.into()))
    }

    /// What the skip button shows.
    pub fn skip_shown(&self) -> SkipShown {
        lock_unpoisoned(&self.inner).skip_shown().into()
    }

    /// The skip key, or the button.
    pub fn skip_now(&self, facts: SeriesFacts) -> Vec<SeriesEffect> {
        self.run(|s| s.skip_now(&facts.into()))
    }

    /// The button, or Enter: starts the following episode now, after checking that it is still due.
    pub fn next_play_now(
        &self,
        following: Option<String>,
        facts: SeriesFacts,
    ) -> Vec<SeriesEffect> {
        self.run(|s| s.next_play_now(following, &facts.into()))
    }

    /// Escape: the file plays to its end and playback stops there.
    pub fn next_cancel(&self, facts: SeriesFacts) -> Vec<SeriesEffect> {
        self.run(|s| s.next_cancel(&facts.into()))
    }

    /// The open file reached its end here.
    pub fn file_ended(&self, following: Option<String>, facts: SeriesFacts) -> Vec<SeriesEffect> {
        self.run(|s| s.file_ended(following, &facts.into()).1)
    }

    /// The file being cast reached its end on the TV: whether the next one goes there now.
    pub fn tv_ended(&self, facts: SeriesFacts) -> bool {
        lock_unpoisoned(&self.inner).tv_ended(&facts.into())
    }

    pub fn sleep_setting(&self) -> SleepSetting {
        lock_unpoisoned(&self.inner).sleep_setting().into()
    }

    /// Whole minutes left of a timer set in minutes.
    pub fn sleep_minutes_left(&self, now_ms: u64) -> Option<u32> {
        lock_unpoisoned(&self.inner).sleep_minutes_left(now_ms)
    }

    pub fn set_sleep(&self, setting: SleepSetting, facts: SeriesFacts) -> Vec<SeriesEffect> {
        self.run(|s| s.set_sleep(setting.into(), &facts.into()))
    }

    /// The sleep key: the next setting of the ladder.
    pub fn cycle_sleep(&self, facts: SeriesFacts) -> Vec<SeriesEffect> {
        self.run(|s| s.cycle_sleep(&facts.into()))
    }

    /// The question `id` closed. `withdrawn`: the app closed it (`ClosePower`); read at the moment it closed.
    pub fn power_answered(
        &self,
        id: u64,
        choice: PowerChoice,
        withdrawn: bool,
        facts: SeriesFacts,
    ) -> Vec<SeriesEffect> {
        let answer = sleep::read_power_answer(choice.into(), withdrawn);
        self.run(|s| s.power_answered(id, answer, &facts.into()))
    }

    /// Whether a suspend or a shutdown is on its way: the Mac is kept awake meanwhile.
    pub fn power_pending(&self) -> bool {
        lock_unpoisoned(&self.inner).power_pending()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Quiet;

    impl SeriesObserver for Quiet {
        fn reports_waiting(&self) {}
    }

    fn session() -> Arc<SeriesSession> {
        SeriesSession::new(Arc::new(Quiet))
    }

    fn facts() -> SeriesFacts {
        SeriesFacts {
            now_ms: 1_000,
            position: 0.0,
            paused: false,
            eof_reached: false,
            passthrough: false,
            has_media: true,
            loading: false,
            series_profile: true,
            pip: false,
            casting: false,
            overlay_open: false,
            question_open: false,
            is_last: false,
            can_step: true,
            selection: false,
            repeat: Repeat::Off,
            ab_loop: false,
            skip_mode: SkipMode::Ask,
            auto_next: true,
            sleep_action: SleepAction::Pause,
            converting: false,
        }
    }

    fn file() -> IntroInput {
        let path = std::env::temp_dir().join("Show S01E01.mkv");
        IntroInput {
            path: path.to_string_lossy().into_owned(),
            duration: 600.0,
            tracks: Vec::new(),
            audio_track: None,
            series_profile: true,
            insta360_preview: false,
        }
    }

    fn chapter(title: &str, start: f64) -> Chapter {
        Chapter {
            title: title.into(),
            start,
        }
    }

    fn open(session: &SeriesSession, f: SeriesFacts) {
        let chapters = vec![chapter("Intro", 10.0), chapter("Episode", 100.0)];
        session.loaded(1, chapters, file(), None, f);
    }

    #[test]
    fn the_skip_button_is_offered_in_a_chapter_and_the_seek_names_the_load() {
        let session = session();
        let at = SeriesFacts {
            position: 20.0,
            ..facts()
        };
        open(&session, at);
        assert!(session.needs_clock(at));
        let list = session.tick(at);
        assert!(list.iter().any(|e| matches!(
            e,
            SeriesEffect::Skip {
                shown: SkipShown::Offer {
                    kind: ChapterKind::Intro
                },
                appeared: true,
                ..
            }
        )));
        assert_eq!(
            session.skip_shown(),
            SkipShown::Offer {
                kind: ChapterKind::Intro
            }
        );
        let list = session.skip_now(at);
        assert!(list.contains(&SeriesEffect::Seek {
            load: 1,
            target: 100.0
        }));
    }

    #[test]
    fn a_timer_that_ends_the_file_asks_before_it_suspends() {
        let session = session();
        let f = SeriesFacts {
            sleep_action: SleepAction::Suspend,
            ..facts()
        };
        open(&session, f);
        session.set_sleep(SleepSetting::EndOfFile, f);
        let list = session.file_ended(None, f);
        assert!(list.contains(&SeriesEffect::Pause));
        let id = list
            .iter()
            .find_map(|e| match e {
                SeriesEffect::AskPower { id, .. } => Some(*id),
                _ => None,
            })
            .expect("the question");
        // Esc closes it without a button: nothing goes down.
        let closed = session.power_answered(id, PowerChoice::Closed, false, f);
        assert!(
            !closed
                .iter()
                .any(|e| matches!(e, SeriesEffect::RunPower { .. }))
        );
        assert!(
            closed
                .iter()
                .any(|e| matches!(e, SeriesEffect::Notice { .. }))
        );

        open(&session, f);
        session.set_sleep(SleepSetting::EndOfFile, f);
        let list = session.file_ended(None, f);
        let id = list
            .iter()
            .find_map(|e| match e {
                SeriesEffect::AskPower { id, .. } => Some(*id),
                _ => None,
            })
            .expect("the question");
        let now = session.power_answered(id, PowerChoice::Now, false, f);
        assert!(now.contains(&SeriesEffect::RunPower {
            action: SleepAction::Suspend
        }));
    }

    #[test]
    fn a_notice_that_counts_down_stays_a_short_while() {
        let notice = SeriesNotice::from(ss::Notice::SleepIn {
            action: lc::media::sleep::SleepAction::Suspend,
            seconds: 5,
        });
        assert_eq!(notice.hold_seconds, Some(1.5));
        assert_eq!(notice.severity, SeriesSeverity::Info);
        let failed = SeriesNotice::from(ss::Notice::PowerFailed);
        assert_eq!(failed.severity, SeriesSeverity::Error);
        assert_eq!(failed.hold_seconds, None);
    }

    #[test]
    fn episode_names_follow_each_other() {
        assert!(episode_follows(
            "/tv/Show.S01E01.mkv".into(),
            "/tv/Show.S01E02.mkv".into()
        ));
        assert!(!episode_follows(
            "/tv/Show.S01E01.mkv".into(),
            "/tv/Show.S01E03.mkv".into()
        ));
        assert_eq!(
            episode_label("/tv/Show.S01E04.Cancer.Man.mkv".into()).as_deref(),
            Some("S01E04 · Cancer Man")
        );
        assert_eq!(episode_label("/tv/holiday.mkv".into()), None);
        assert_eq!(sleep_minutes(), vec![15, 30, 60, 90]);
    }

    #[test]
    fn the_next_episode_key_rule_reaches_swift_unchanged() {
        assert_eq!(
            next_prompt_key(Some(NextKey::Escape), false, false, true, true),
            Some(PromptKeyAction::Cancel)
        );
        assert_eq!(next_prompt_key(None, false, false, true, true), None);
    }
}
