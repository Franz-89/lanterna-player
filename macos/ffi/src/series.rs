//! Series playback for the Swift app: skippable chapters, the skip and next-episode trackers and the
//! sleep timer. The rules live in the core; these are thin handles the app drives with its own clock.

use std::path::Path;
use std::sync::Mutex;

use lanterna_core as lc;
use lanterna_core::media::chapters::{self as chapters, ChapterKind as CoreKind};
use lanterna_core::media::{file_end, next_episode, prompts, skip, sleep, volume_fade};

use crate::mirror::mirror_enum;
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

/// A stretch of the file that can be skipped, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct SkipSegment {
    pub kind: ChapterKind,
    pub start: f64,
    pub end: f64,
}

impl From<chapters::SkipSegment> for SkipSegment {
    fn from(s: chapters::SkipSegment) -> Self {
        SkipSegment {
            kind: s.kind.into(),
            start: s.start,
            end: s.end,
        }
    }
}

impl From<SkipSegment> for chapters::SkipSegment {
    fn from(s: SkipSegment) -> Self {
        chapters::SkipSegment {
            kind: s.kind.into(),
            start: s.start,
            end: s.end,
        }
    }
}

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

/// The skippable stretches of a file: its chapters named intro, recap, credits or preview.
#[uniffi::export]
pub fn skip_segments(chapters: Vec<Chapter>, duration: f64) -> Vec<SkipSegment> {
    let chapters: Vec<lc::Chapter> = chapters
        .into_iter()
        .map(|c| lc::Chapter {
            title: c.title,
            start: c.start,
        })
        .collect();
    chapters::skip_segments(&chapters, duration)
        .into_iter()
        .map(Into::into)
        .collect()
}

/// Where the next-episode countdown starts, or `None` when the file is too short for one.
#[uniffi::export]
pub fn next_episode_trigger(segments: Vec<SkipSegment>, duration: f64) -> Option<f64> {
    let segments: Vec<chapters::SkipSegment> = segments.into_iter().map(Into::into).collect();
    next_episode::trigger_position(&segments, duration)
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

/// Seconds the Mac waits, with a way to cancel, before it sleeps or shuts down.
#[uniffi::export]
pub fn sleep_power_countdown_secs() -> u32 {
    sleep::POWER_COUNTDOWN_SECS
}

/// What the skip button shows now.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct SkipView {
    /// The stretch being offered, if any.
    pub offer: Option<SkipSegment>,
    /// Milliseconds until the automatic skip, when the mode is automatic.
    pub auto_in_ms: Option<u64>,
    /// Where an undo goes back to, while the undo is on offer.
    pub undo_to: Option<f64>,
    /// A skip to carry out now.
    pub seek_to: Option<f64>,
}

impl From<skip::SkipView> for SkipView {
    fn from(v: skip::SkipView) -> Self {
        SkipView {
            offer: v.offer.map(Into::into),
            auto_in_ms: v.auto_in_ms,
            undo_to: v.undo_to,
            seek_to: v.seek_to,
        }
    }
}

/// Follows the position through the skippable chapters of the open file.
#[derive(uniffi::Object)]
pub struct SkipTracker {
    inner: Mutex<skip::SkipTracker>,
}

#[uniffi::export]
impl SkipTracker {
    #[uniffi::constructor]
    pub fn new(segments: Vec<SkipSegment>, mode: SkipMode) -> Self {
        let segments = segments.into_iter().map(Into::into).collect();
        SkipTracker {
            inner: Mutex::new(skip::SkipTracker::new(segments, mode.into())),
        }
    }

    pub fn set_mode(&self, mode: SkipMode) {
        lock_unpoisoned(&self.inner).set_mode(mode.into());
    }

    pub fn set_paused(&self, paused: bool) {
        lock_unpoisoned(&self.inner).set_paused(paused);
    }

    /// The prompt was not shown: the automatic skip does not use up its delay.
    pub fn hold(&self, now_ms: u64) {
        lock_unpoisoned(&self.inner).hold(now_ms);
    }

    pub fn is_empty(&self) -> bool {
        lock_unpoisoned(&self.inner).is_empty()
    }

    /// Adds a stretch found by sound. False when it overlaps one the tracker has (the chapters win).
    pub fn add_segment(&self, segment: SkipSegment) -> bool {
        lock_unpoisoned(&self.inner).add_segment(segment.into())
    }

    /// The stretches offered, in order.
    pub fn segments(&self) -> Vec<SkipSegment> {
        lock_unpoisoned(&self.inner)
            .segments()
            .iter()
            .copied()
            .map(Into::into)
            .collect()
    }

    pub fn segment_at(&self, position: f64) -> Option<SkipSegment> {
        lock_unpoisoned(&self.inner)
            .segment_at(position)
            .map(Into::into)
    }

    pub fn update(&self, position: f64, now_ms: u64) -> SkipView {
        lock_unpoisoned(&self.inner).update(position, now_ms).into()
    }

    /// The skip key or button: where to seek, or `None` when there is nothing to skip.
    pub fn skip(&self, position: f64) -> Option<f64> {
        lock_unpoisoned(&self.inner).skip(position)
    }

    /// Takes back an automatic skip: where to seek.
    pub fn undo(&self) -> Option<f64> {
        lock_unpoisoned(&self.inner).undo()
    }
}

/// What the next-episode button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NextView {
    Hidden,
    Counting { remaining_ms: u64 },
    PlayNow,
}

impl From<next_episode::NextView> for NextView {
    fn from(v: next_episode::NextView) -> Self {
        match v {
            next_episode::NextView::Hidden => NextView::Hidden,
            next_episode::NextView::Counting { remaining_ms } => {
                NextView::Counting { remaining_ms }
            }
            next_episode::NextView::PlayNow => NextView::PlayNow,
        }
    }
}

/// The next-episode countdown of the open file.
#[derive(uniffi::Object)]
pub struct NextEpisode {
    inner: Mutex<next_episode::NextEpisode>,
}

#[uniffi::export]
impl NextEpisode {
    #[uniffi::constructor]
    pub fn new(trigger: Option<f64>) -> Self {
        NextEpisode {
            inner: Mutex::new(next_episode::NextEpisode::new(trigger)),
        }
    }

    pub fn set_candidate(&self, candidate: bool) {
        lock_unpoisoned(&self.inner).set_candidate(candidate);
    }

    pub fn set_enabled(&self, enabled: bool) {
        lock_unpoisoned(&self.inner).set_enabled(enabled);
    }

    pub fn has_trigger(&self) -> bool {
        lock_unpoisoned(&self.inner).has_trigger()
    }

    pub fn is_candidate(&self) -> bool {
        lock_unpoisoned(&self.inner).is_candidate()
    }

    pub fn is_cancelled(&self) -> bool {
        lock_unpoisoned(&self.inner).is_cancelled()
    }

    pub fn update(&self, position: f64, paused: bool, now_ms: u64) -> NextView {
        lock_unpoisoned(&self.inner)
            .update(position, paused, now_ms)
            .into()
    }

    pub fn hold(&self, now_ms: u64) {
        lock_unpoisoned(&self.inner).hold(now_ms);
    }

    pub fn cancel(&self) {
        lock_unpoisoned(&self.inner).cancel();
    }

    /// The button was pressed: whether the next episode starts now.
    pub fn play_now(&self) -> bool {
        lock_unpoisoned(&self.inner).play_now()
    }

    /// The file ended: whether the countdown had run out, so the next episode starts.
    pub fn file_ended(&self) -> bool {
        lock_unpoisoned(&self.inner).file_ended()
    }
}

/// The sleep timer.
#[derive(uniffi::Object)]
pub struct SleepTimer {
    inner: Mutex<sleep::SleepTimer>,
}

#[uniffi::export]
impl SleepTimer {
    #[uniffi::constructor]
    pub fn new() -> Self {
        SleepTimer {
            inner: Mutex::new(sleep::SleepTimer::default()),
        }
    }

    pub fn setting(&self) -> SleepSetting {
        lock_unpoisoned(&self.inner).setting().into()
    }

    pub fn is_active(&self) -> bool {
        lock_unpoisoned(&self.inner).is_active()
    }

    pub fn set(&self, setting: SleepSetting, now_ms: u64) {
        lock_unpoisoned(&self.inner).set(setting.into(), now_ms);
    }

    pub fn clear(&self) {
        lock_unpoisoned(&self.inner).clear();
    }

    pub fn minutes_left(&self, now_ms: u64) -> Option<u32> {
        lock_unpoisoned(&self.inner).minutes_left(now_ms)
    }

    /// Volume factor of the fade before a minutes timer ends.
    pub fn minutes_gain(&self, now_ms: u64) -> f64 {
        lock_unpoisoned(&self.inner).minutes_gain(now_ms)
    }

    /// Whether a minutes timer ran out.
    pub fn tick(&self, now_ms: u64) -> bool {
        lock_unpoisoned(&self.inner).tick(now_ms)
    }

    /// Volume factor of the fade before the end of the file the timer waits for.
    pub fn end_gain(&self, remaining_secs: f64, is_last_file: bool) -> f64 {
        lock_unpoisoned(&self.inner).end_gain(remaining_secs, is_last_file)
    }

    /// Whether the timer waits for the end of this file, or of the playlist that ends with it.
    pub fn waits_for_end(&self, is_last_file: bool) -> bool {
        lock_unpoisoned(&self.inner).waits_for_end(is_last_file)
    }

    /// A file ended: whether the timer ran out with it.
    pub fn file_ended(&self, is_last_file: bool) -> bool {
        lock_unpoisoned(&self.inner).file_ended(is_last_file)
    }

    /// The timer lets the playlist play through to its last file.
    pub fn plays_through(&self) -> bool {
        lock_unpoisoned(&self.inner).plays_through()
    }
}

impl Default for SleepTimer {
    fn default() -> Self {
        Self::new()
    }
}

// MARK: Rules the three apps share

/// Whether a chapter of this kind sits at the end of the video (credits, preview).
#[uniffi::export]
pub fn chapter_is_end(kind: ChapterKind) -> bool {
    CoreKind::from(kind).is_end()
}

/// Whether the next-episode button owns this chapter instead of the skip button.
#[uniffi::export]
pub fn end_skip_yields_to_next(
    segment: SkipSegment,
    duration: f64,
    next_shown: bool,
    autoplay_eligible: bool,
) -> bool {
    skip::end_skip_yields_to_next(segment.into(), duration, next_shown, autoplay_eligible)
}

/// Whether the undo of an automatic skip gives way to the next-episode button.
#[uniffi::export]
pub fn undo_yields_to_next(kind: ChapterKind, next_shown: bool) -> bool {
    skip::undo_yields_to_next(kind.into(), next_shown)
}

/// The setting the sleep key moves to from `current`.
#[uniffi::export]
pub fn next_sleep_setting(current: SleepSetting) -> SleepSetting {
    sleep::SleepSetting::from(current).next().into()
}

/// What the person did with the countdown dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PowerChoice {
    Now,
    Cancel,
    Closed,
}

mirror_enum!(sleep::PowerChoice, PowerChoice; Now, Cancel, Closed);

/// How the countdown dialog ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PowerAnswer {
    Now,
    Cancelled,
    Expired,
}

mirror_enum!(sleep::PowerAnswer, PowerAnswer; Now, Cancelled, Expired);

/// Reads the dialog: `withdrawn` is whether the app closed it at the deadline.
#[uniffi::export]
pub fn read_power_answer(choice: PowerChoice, withdrawn: bool) -> PowerAnswer {
    sleep::read_power_answer(choice.into(), withdrawn).into()
}

/// Whether an answer carries the power action out, given whether the deadline passed.
#[uniffi::export]
pub fn power_goes_ahead(answer: PowerAnswer, deadline_passed: bool) -> bool {
    sleep::power_goes_ahead(answer.into(), deadline_passed)
}

/// What the end of a file means for the playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FileEnd {
    Advanced,
    Stop,
    Wait,
    Continue,
}

mirror_enum!(file_end::FileEnd, FileEnd; Advanced, Stop, Wait, Continue);

/// What the app knows at the end of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct FileEndFacts {
    pub sleep_stopped: bool,
    pub overlay_held: bool,
    pub next_finished_at_end: bool,
    pub next_cancelled: bool,
    pub sleep_plays_through: bool,
    pub is_last: bool,
    pub in_pip: bool,
    pub autoplay_eligible: bool,
    pub next_started: bool,
    pub selection: bool,
    pub repeat: Repeat,
    pub can_step: bool,
    pub question_open: bool,
    pub held: bool,
}

impl From<FileEndFacts> for file_end::FileEndFacts {
    fn from(facts: FileEndFacts) -> Self {
        Self {
            sleep_stopped: facts.sleep_stopped,
            overlay_held: facts.overlay_held,
            next_finished_at_end: facts.next_finished_at_end,
            next_cancelled: facts.next_cancelled,
            sleep_plays_through: facts.sleep_plays_through,
            is_last: facts.is_last,
            in_pip: facts.in_pip,
            autoplay_eligible: facts.autoplay_eligible,
            next_started: facts.next_started,
            selection: facts.selection,
            repeat: facts.repeat.into(),
            can_step: facts.can_step,
            question_open: facts.question_open,
            held: facts.held,
        }
    }
}

/// What the end of a file means for the playlist, given the facts.
#[uniffi::export]
pub fn decide_file_end(facts: FileEndFacts) -> FileEnd {
    file_end::decide_file_end(facts.into()).into()
}

/// The same when the file ended on a TV: only the next file of a selection follows there.
#[uniffi::export]
pub fn decide_tv_end(facts: FileEndFacts) -> FileEnd {
    file_end::decide_tv_end(facts.into()).into()
}

/// Whether an open panel keeps the next episode, which is due, from starting at the end of a file.
#[uniffi::export]
pub fn overlay_holds_next(overlay_open: bool, next_due: bool, selection: bool) -> bool {
    file_end::overlay_holds_next(overlay_open, next_due, selection)
}

/// An end of file that waits for the answer to a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HeldEnd {
    Here,
    OnTv,
}

impl From<HeldEnd> for file_end::HeldEnd {
    fn from(held: HeldEnd) -> Self {
        match held {
            HeldEnd::Here => Self::Here,
            HeldEnd::OnTv => Self::OnTv,
        }
    }
}

/// What a beat of the clock does with a held end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HeldEndPlan {
    Keep,
    Forget,
    Decide,
}

mirror_enum!(file_end::HeldEndPlan, HeldEndPlan; Keep, Forget, Decide);

/// Whether an end that waits for an answer is decided now.
#[uniffi::export]
pub fn held_end_plan(
    held: HeldEnd,
    question_open: bool,
    at_end: bool,
    paused: bool,
    casting: bool,
) -> HeldEndPlan {
    file_end::held_end_plan(held.into(), question_open, at_end, paused, casting).into()
}

/// What the app knows when it asks whether the buttons over the video may show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PromptFacts {
    pub has_media: bool,
    pub loading: bool,
    pub series_profile: bool,
    pub pip: bool,
    pub casting: bool,
    pub eof_reached: bool,
    pub overlay_open: bool,
    pub question_open: bool,
}

/// Whether the prompts over the video may show now.
#[uniffi::export]
pub fn prompts_allowed(facts: PromptFacts) -> bool {
    prompts::prompts_allowed(prompts::PromptFacts {
        has_media: facts.has_media,
        loading: facts.loading,
        series_profile: facts.series_profile,
        pip: facts.pip,
        casting: facts.casting,
        eof_reached: facts.eof_reached,
        overlay_open: facts.overlay_open,
        question_open: facts.question_open,
    })
}

/// What one beat of the clock does with the prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TickPlan {
    Prompts,
    Hold,
}

mirror_enum!(prompts::TickPlan, TickPlan; Prompts, Hold);

/// `sleep_holding`: the sleep timer fired in this beat or its pause is still on its way.
#[uniffi::export]
pub fn tick_plan(sleep_holding: bool, prompts_allowed: bool) -> TickPlan {
    prompts::tick_plan(sleep_holding, prompts_allowed).into()
}

/// Whether "next episode automatically" is on and nothing forbids it.
#[uniffi::export]
pub fn autoplay_settings_enabled(
    auto_next: bool,
    sleep: SleepSetting,
    repeat_file: bool,
    ab_loop_set: bool,
) -> bool {
    prompts::autoplay_settings_enabled(auto_next, sleep.into(), repeat_file, ab_loop_set)
}

/// Whether the countdown may run for this file.
#[uniffi::export]
pub fn autoplay_eligible(
    settings_enabled: bool,
    has_trigger: bool,
    candidate: bool,
    cancelled: bool,
) -> bool {
    prompts::autoplay_eligible(settings_enabled, has_trigger, candidate, cancelled)
}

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

/// Whether the volume may fade: not while casting, with passthrough audio or with nothing open.
#[uniffi::export]
pub fn fade_allowed(casting: bool, passthrough: bool, open: bool) -> bool {
    volume_fade::fade_allowed(casting, passthrough, open)
}

/// The factor to ask the player for this beat: the fade's own while it may run, 1 when it may not.
#[uniffi::export]
pub fn gain_to_ask(gain: f64, allowed: bool) -> f64 {
    volume_fade::gain_to_ask(gain, allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(title: &str, start: f64) -> Chapter {
        Chapter {
            title: title.into(),
            start,
        }
    }

    #[test]
    fn chapters_named_intro_and_credits_become_segments() {
        let list = vec![
            chapter("Intro", 0.0),
            chapter("Episode", 90.0),
            chapter("Credits", 1300.0),
        ];
        let segments = skip_segments(list, 1400.0);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].kind, ChapterKind::Intro);
        assert_eq!(segments[1].kind, ChapterKind::Credits);
        assert_eq!(next_episode_trigger(segments, 1400.0), Some(1300.0));
    }

    #[test]
    fn the_skip_tracker_offers_then_seeks_past_the_chapter() {
        let segments = skip_segments(
            vec![chapter("Intro", 10.0), chapter("Episode", 100.0)],
            600.0,
        );
        let tracker = SkipTracker::new(segments, SkipMode::Ask);
        assert!(!tracker.is_empty());
        let view = tracker.update(20.0, 1000);
        assert_eq!(view.offer.map(|s| s.kind), Some(ChapterKind::Intro));
        assert_eq!(tracker.skip(20.0), Some(100.0));
    }

    #[test]
    fn the_next_episode_counts_down_only_with_a_candidate() {
        let next = NextEpisode::new(Some(100.0));
        next.set_enabled(true);
        assert_eq!(next.update(101.0, false, 0), NextView::Hidden);
        next.set_candidate(true);
        assert!(matches!(
            next.update(101.0, false, 10),
            NextView::Counting { .. }
        ));
        next.cancel();
        assert!(next.is_cancelled());
    }

    #[test]
    fn the_sleep_timer_round_trips_its_setting_and_ends_with_the_file() {
        let timer = SleepTimer::new();
        timer.set(SleepSetting::Minutes { minutes: 30 }, 0);
        assert_eq!(timer.setting(), SleepSetting::Minutes { minutes: 30 });
        timer.set(SleepSetting::EndOfFile, 0);
        assert!(timer.file_ended(false));
        assert_eq!(sleep_minutes(), vec![15, 30, 60, 90]);
    }

    #[test]
    fn the_shared_rules_reach_swift_unchanged() {
        assert_eq!(
            next_sleep_setting(SleepSetting::EndOfPlaylist),
            SleepSetting::Off
        );
        assert_eq!(
            read_power_answer(PowerChoice::Closed, true),
            PowerAnswer::Expired
        );
        assert!(power_goes_ahead(PowerAnswer::Expired, true));
        assert_eq!(tick_plan(true, true), TickPlan::Hold);
        assert_eq!(
            next_prompt_key(Some(NextKey::Escape), false, false, true, true),
            Some(PromptKeyAction::Cancel)
        );
        let facts = FileEndFacts {
            sleep_stopped: false,
            overlay_held: false,
            next_finished_at_end: false,
            next_cancelled: false,
            sleep_plays_through: false,
            is_last: false,
            in_pip: true,
            autoplay_eligible: true,
            next_started: false,
            selection: false,
            repeat: Repeat::Off,
            can_step: false,
            question_open: false,
            held: false,
        };
        assert_eq!(decide_file_end(facts), FileEnd::Advanced);
        assert_eq!(decide_tv_end(facts), FileEnd::Continue);
        let chosen = FileEndFacts {
            autoplay_eligible: false,
            selection: true,
            ..facts
        };
        assert_eq!(decide_file_end(chosen), FileEnd::Advanced);
        assert_eq!(decide_tv_end(chosen), FileEnd::Advanced);
        let repeats = Repeat::File;
        assert_eq!(
            decide_file_end(FileEndFacts {
                repeat: repeats,
                ..chosen
            }),
            FileEnd::Continue
        );
        let asked = FileEndFacts {
            question_open: true,
            ..chosen
        };
        assert_eq!(decide_file_end(asked), FileEnd::Wait);
        assert_eq!(
            held_end_plan(HeldEnd::Here, false, true, true, false),
            HeldEndPlan::Decide
        );
        assert_eq!(
            held_end_plan(HeldEnd::OnTv, true, false, true, false),
            HeldEndPlan::Keep
        );
        assert!(overlay_holds_next(true, true, false));
        assert!(!overlay_holds_next(true, true, true));
        assert_eq!(gain_to_ask(0.5, false), 1.0);
        assert!(fade_allowed(false, false, true));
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
    }
}
