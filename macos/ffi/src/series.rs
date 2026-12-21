//! Series playback for the Swift app: skippable chapters, the skip and next-episode trackers and the
//! sleep timer. The rules live in the core; these are thin handles the app drives with its own clock.

use std::path::Path;
use std::sync::Mutex;

use lanterna_core as lc;
use lanterna_core::media::chapters::{self as chapters, ChapterKind as CoreKind};
use lanterna_core::media::{next_episode, skip, sleep};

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
