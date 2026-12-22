//! What a phone is shown and what it may do: the state built from what the app knows of the player,
//! and the gate every command passes before the app runs it. The apps only fill [`RemoteInput`]
//! and carry out what the gate lets through.

use super::{RemoteCommand, RemoteSkip, RemoteState, RemoteTrack};
use crate::engine::player::PlaybackState;
use crate::media::chapters::ChapterKind;
use crate::media::profile::MediaProfile;
use crate::media::skip::SkipShown;

/// The largest volume a phone may set: the player's limit while playing here, 100 while the window
/// controls a TV.
pub fn volume_limit(casting: bool) -> f64 {
    if casting { 100.0 } else { crate::VOLUME_MAX }
}

/// What a TV reports while the window casts to it. These values replace the local player's.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TvView {
    pub position: f64,
    /// `None` while the TV does not know the length: the file's own is shown.
    pub duration: Option<f64>,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
}

/// Everything the phone remote needs to know of the player, as the app sees it right now.
#[derive(Debug, Clone, Default)]
pub struct RemoteInput {
    /// The title of the open file; ignored while no file is shown.
    pub title: String,
    /// A file is open.
    pub has_media: bool,
    /// The file is still loading: the phone decides nothing for it yet.
    pub loading: bool,
    /// What the open file can do.
    pub profile: MediaProfile,
    /// The local player's state. Its position, pause, volume and mute are not shown while `tv` is
    /// set.
    pub playback: PlaybackState,
    /// The TV's own values while casting, for an app whose `playback` is not already the TV's.
    pub tv: Option<TvView>,
    /// The window controls a TV.
    pub casting: bool,
    /// The audio output carries an encoded bitstream, which has no volume.
    pub passthrough: bool,
    pub fullscreen: bool,
    /// A previous or next file exists.
    pub can_previous: bool,
    pub can_next: bool,
    pub audio: Vec<RemoteTrack>,
    pub subtitles: Vec<RemoteTrack>,
    /// What the skip prompt of the series shows.
    pub skip: SkipShown,
    /// A dialog or sheet waits for an answer on the window.
    pub dialog_open: bool,
}

/// What the phone's page draws for position, length, pause and sound.
struct Transport {
    position: f64,
    duration: f64,
    paused: bool,
    volume: f64,
    muted: bool,
}

impl RemoteInput {
    /// A file is open and loaded: the only time the phone shows or does anything for it.
    fn shown(&self) -> bool {
        self.has_media && !self.loading
    }

    fn transport(&self) -> Transport {
        let pb = &self.playback;
        let mut t = match &self.tv {
            Some(tv) => Transport {
                position: tv.position,
                duration: tv.duration.unwrap_or(pb.duration),
                paused: tv.paused,
                volume: tv.volume,
                muted: tv.muted,
            },
            None => Transport {
                position: pb.position,
                duration: pb.duration,
                paused: pb.paused,
                volume: pb.volume,
                muted: pb.muted,
            },
        };
        // A still picture has no time and no play or pause.
        if !self.profile.play_pause {
            t.paused = true;
        }
        if !self.profile.timeline {
            t.position = 0.0;
            t.duration = 0.0;
        }
        t
    }

    /// The skip button the phone is offered: nothing while a TV plays, as the button does nothing
    /// then.
    fn skip_offer(&self) -> Option<RemoteSkip> {
        if self.casting || !self.shown() {
            return None;
        }
        RemoteSkip::of(self.skip)
    }

    /// The state the phone's page draws.
    pub fn state(&self) -> RemoteState {
        let shown = self.shown();
        let t = self.transport();
        let profile = &self.profile;
        let mut state = RemoteState::from_playback(&self.playback);
        state.media = shown;
        state.title = if shown {
            self.title.clone()
        } else {
            String::new()
        };
        state.position = t.position;
        state.duration = t.duration;
        state.can_seek = shown && profile.timeline && t.duration > 0.0;
        state.paused = t.paused;
        state.volume = t.volume;
        state.muted = t.muted;
        state.volume_enabled = profile.volume && !self.passthrough;
        state.volume_max = volume_limit(self.casting);
        state.speed_enabled = profile.speed && !self.casting;
        state.fullscreen = self.fullscreen;
        state.can_fullscreen = shown && profile.full_screen;
        state.previous = shown && self.can_previous;
        state.next = shown && self.can_next;
        if shown {
            state.audio = self.audio.clone();
            state.subtitles = self.subtitles.clone();
            state.skip = self.skip_offer();
        }
        state
    }

    /// What the app may do for a command from a phone, or `None` to drop it. `file_is_current` says
    /// the phone saw the file that is open now ([`FileWatch::is_current`]). The command that comes
    /// back is the one to run: a volume is kept inside the player's range, a seek inside the file.
    pub fn allow(&self, command: RemoteCommand, file_is_current: bool) -> Option<RemoteCommand> {
        if !self.shown() || !file_is_current {
            return None;
        }
        // Behind a dialog only the transport and the sound act: nothing else changes what the
        // dialog is about.
        if self.dialog_open && !works_behind_a_dialog(command) {
            return None;
        }
        let profile = &self.profile;
        let has = |list: &[RemoteTrack], id: i64| list.iter().any(|t| t.id == id);
        match command {
            RemoteCommand::PlayPause
            | RemoteCommand::SeekRelative(_)
            | RemoteCommand::Mute
            | RemoteCommand::Previous
            | RemoteCommand::Next
            | RemoteCommand::CycleAudio
            | RemoteCommand::CycleSubtitle => Some(command),
            RemoteCommand::SeekTo(secs) => {
                let duration = self.transport().duration;
                // A length not known yet is no reason to refuse; with one, the seek stays inside.
                profile.timeline.then(|| {
                    RemoteCommand::SeekTo(if duration > 0.0 {
                        secs.min(duration)
                    } else {
                        secs
                    })
                })
            }
            RemoteCommand::Volume(percent) => profile.volume.then(|| {
                RemoteCommand::Volume(percent.clamp(0.0, volume_limit(self.casting)).round())
            }),
            RemoteCommand::Audio(id) => (profile.volume && has(&self.audio, id)).then_some(command),
            RemoteCommand::Subtitle(id) => (profile.subtitles
                && id.is_none_or(|id| has(&self.subtitles, id)))
            .then_some(command),
            RemoteCommand::Speed(_) => (profile.speed && !self.casting).then_some(command),
            RemoteCommand::Fullscreen => profile.full_screen.then_some(command),
            RemoteCommand::Skip => self.skip_offer().is_some().then_some(command),
        }
    }
}

/// Commands that still act behind a dialog.
fn works_behind_a_dialog(command: RemoteCommand) -> bool {
    matches!(
        command,
        RemoteCommand::PlayPause
            | RemoteCommand::SeekRelative(_)
            | RemoteCommand::SeekTo(_)
            | RemoteCommand::Volume(_)
            | RemoteCommand::Mute
    )
}

impl RemoteSkip {
    /// The button the phone shows for the skip prompt of the series.
    pub fn of(shown: SkipShown) -> Option<Self> {
        Some(match shown {
            SkipShown::Hidden => return None,
            SkipShown::Undo(_) => Self::Undo,
            SkipShown::Offer(ChapterKind::Intro) => Self::Intro,
            SkipShown::Offer(ChapterKind::Recap) => Self::Recap,
            SkipShown::Offer(ChapterKind::Credits) => Self::Credits,
            SkipShown::Offer(ChapterKind::Preview) => Self::Preview,
        })
    }
}

/// Tells which file the phones were shown last, so that a command made for an earlier file never
/// acts on the next one, and numbers the files for the thumbnails. `T` is how the app tells one
/// load of a file from another.
#[derive(Debug, Clone, Copy)]
pub struct FileWatch<T> {
    shown: Option<T>,
    revision: u64,
}

impl<T> Default for FileWatch<T> {
    fn default() -> Self {
        Self {
            shown: None,
            revision: 0,
        }
    }
}

impl<T: PartialEq + Copy> FileWatch<T> {
    /// The app looked at the open file (`None` when none is shown). True when it is another one
    /// than the last look saw; the revision then moves on.
    pub fn observe(&mut self, now: Option<T>) -> bool {
        let changed = now != self.shown;
        if changed {
            self.shown = now;
            self.revision = self.revision.wrapping_add(1);
        }
        changed
    }

    /// The number of the file the phones are shown.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The phones were shown the file that is open now.
    pub fn is_current(&self, now: Option<T>) -> bool {
        self.shown.is_some() && self.shown == now
    }

    /// The session ended: no phone has seen any file.
    pub fn forget(&mut self) {
        self.shown = None;
    }
}

#[cfg(test)]
mod tests;
