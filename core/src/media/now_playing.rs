//! What the OS media controls (Windows SMTC, Linux MPRIS, macOS Now Playing) say and when they are told: the
//! status and the buttons that are enabled, the moments the timeline is sent again, the cleaned artist and
//! album, the title, and which picture stands for the file. The apps feed it what they know ([`Facts`]) and
//! talk to the system; no clock, thread or picture is held here.

use std::path::Path;
use std::time::{Duration, Instant};

use super::address;
use super::profile::{Artwork, MediaProfile, Renderer};

/// The timeline is sent again at least this often while playing (the system extrapolates between).
pub const HEARTBEAT: Duration = Duration::from_secs(5);
/// A position this far from where playback should be counts as a seek.
pub const SEEK_TOLERANCE_SECS: f64 = 1.5;
/// Where the picture of a video is taken, as a fraction of the duration.
pub const ART_FRACTION: f64 = 0.1;

/// What the app knows about playback at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Facts {
    pub has_media: bool,
    /// What the open file offers.
    pub profile: MediaProfile,
    pub paused: bool,
    /// The file reached its end.
    pub ended: bool,
    /// Seconds.
    pub position: f64,
    /// Seconds; 0 while unknown.
    pub duration: f64,
    pub speed: f64,
    /// The file before and after the open one can be played, as the bar has it (repeat mode included).
    pub can_previous: bool,
    pub can_next: bool,
}

/// What the status of the controls reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// No file is open.
    Stopped,
    Playing,
    /// Paused, at the end of the file, or a file that cannot play (a picture).
    Paused,
}

/// What the controls offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Controls {
    pub status: Status,
    /// Play and Pause work.
    pub can_play: bool,
    /// The position can be changed.
    pub can_seek: bool,
    pub can_previous: bool,
    pub can_next: bool,
}

impl Facts {
    /// The status and the buttons for these facts. A file that cannot play (a picture) is never playing;
    /// the neighbours need a file.
    pub fn controls(&self) -> Controls {
        let p = &self.profile;
        let status = if !self.has_media {
            Status::Stopped
        } else if self.paused || self.ended || !p.play_pause {
            Status::Paused
        } else {
            Status::Playing
        };
        Controls {
            status,
            can_play: self.has_media && p.play_pause,
            can_seek: self.has_media && p.timeline,
            can_previous: self.has_media && self.can_previous,
            can_next: self.has_media && self.can_next,
        }
    }

    fn playing(&self) -> bool {
        self.controls().status == Status::Playing
    }

    fn duration_known(&self) -> bool {
        self.duration.is_finite() && self.duration > 0.0
    }
}

/// When, where and how the timeline was last sent.
#[derive(Clone, Copy, Debug)]
struct Sent {
    at: Instant,
    position: f64,
    playing: bool,
    speed: f64,
    /// The length of the file was known then.
    with_duration: bool,
}

impl Sent {
    fn of(now: Instant, facts: &Facts) -> Self {
        Self {
            at: now,
            position: facts.position,
            playing: facts.playing(),
            speed: facts.speed,
            with_duration: facts.duration_known(),
        }
    }
}

/// Decides when the position and length are sent to the system again, so they are not sent on every position
/// update. One per open file: [`Timeline::reset`] when another file opens.
#[derive(Clone, Copy, Debug, Default)]
pub struct Timeline {
    last: Option<Sent>,
}

impl Timeline {
    /// Whether the timeline must be sent now: the first time, when playing or paused changes, when the speed
    /// changes, when the position is off the line the last send predicts (a seek), when the length becomes
    /// known, and as a heartbeat while playing. A file without a timeline is sent once; nothing is sent
    /// without a file. When it returns `true` the send is recorded: the app sends it.
    pub fn due(&mut self, now: Instant, facts: &Facts) -> bool {
        if !self.is_due(now, facts) {
            return false;
        }
        self.record(now, facts);
        true
    }

    /// Records a send the app made for another reason (a seek the user asked for), so the next position
    /// update is not read as a jump.
    pub fn record(&mut self, now: Instant, facts: &Facts) {
        self.last = Some(Sent::of(now, facts));
    }

    /// Forgets what was sent: another file opened.
    pub fn reset(&mut self) {
        self.last = None;
    }

    /// Something was sent since the last [`Timeline::reset`].
    pub fn is_sent(&self) -> bool {
        self.last.is_some()
    }

    fn is_due(&self, now: Instant, facts: &Facts) -> bool {
        if !facts.has_media {
            return false;
        }
        if !facts.profile.timeline {
            return self.last.is_none();
        }
        let Some(last) = self.last else {
            return true;
        };
        let elapsed = now.saturating_duration_since(last.at);
        let expected = if last.playing {
            last.position + elapsed.as_secs_f64() * last.speed
        } else {
            last.position
        };
        let playing = facts.playing();
        last.playing != playing
            || last.speed != facts.speed
            || (facts.position - expected).abs() > SEEK_TOLERANCE_SECS
            || (playing && elapsed > HEARTBEAT)
            || (facts.duration_known() && !last.with_duration)
    }
}

/// An artist or album as the controls show it: trimmed, and none when nothing is left.
pub fn clean_tag(tag: Option<&str>) -> Option<String> {
    tag.map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// The title the controls show for a file: its media title, else its name (an address without user info,
/// query or fragment).
pub fn title(media_title: Option<&str>, path: &Path) -> String {
    media_title
        .filter(|t| !t.is_empty())
        .map_or_else(|| address::display_name(path), str::to_owned)
}

/// The picture the controls show for a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArtRequest {
    /// The cover of the file or of its folder; the app finds it as it does for the music window.
    Cover,
    /// A frame of the file at this second (the still view of a 3D model at 0).
    Frame { secs: f64 },
}

/// Which picture stands for a file, or none. `duration` is what is known now; `has_picture_size` says the
/// file has a picture of its own with a size. An address has no cover, and gets a frame only when the player
/// allows previews for it (`preview_allowed`), so the second connection the frame needs is never made for a
/// stream that cannot be read ahead.
pub fn art_request(
    profile: &MediaProfile,
    duration: f64,
    has_picture_size: bool,
    is_address: bool,
    preview_allowed: bool,
) -> Option<ArtRequest> {
    match profile.artwork {
        Artwork::Cover => (!is_address).then_some(ArtRequest::Cover),
        Artwork::Frame => {
            if is_address && !preview_allowed {
                return None;
            }
            // A 3D model has no timeline: its one still is made at 0.
            if profile.renderer == Renderer::Model {
                return Some(ArtRequest::Frame { secs: 0.0 });
            }
            // A still picture has no duration: it is its own picture.
            (has_picture_size && duration.is_finite() && duration > 0.0).then_some(
                ArtRequest::Frame {
                    secs: duration * ART_FRACTION,
                },
            )
        }
    }
}

#[cfg(test)]
mod tests;
