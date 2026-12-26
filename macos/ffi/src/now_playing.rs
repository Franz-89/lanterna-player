//! The rules of the system media controls (`lanterna_core::media::now_playing`) for Now Playing: the status and
//! the enabled buttons, when the timeline is sent again, the cleaned tags and title, and which picture the
//! controls use. The clock is read here, so Swift passes facts only.

use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use lanterna_core::media::now_playing as np;

use crate::media::MediaProfile;
use crate::mirror::mirror_enum;
use crate::sync::lock_unpoisoned;

/// What the app knows about playback at one moment.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct NowPlayingFacts {
    pub has_media: bool,
    pub profile: MediaProfile,
    pub paused: bool,
    pub ended: bool,
    pub position: f64,
    /// 0 while unknown.
    pub duration: f64,
    pub speed: f64,
    pub can_previous: bool,
    pub can_next: bool,
}

impl From<NowPlayingFacts> for np::Facts {
    fn from(f: NowPlayingFacts) -> Self {
        np::Facts {
            has_media: f.has_media,
            profile: f.profile.into(),
            paused: f.paused,
            ended: f.ended,
            position: f.position,
            duration: f.duration,
            speed: f.speed,
            can_previous: f.can_previous,
            can_next: f.can_next,
        }
    }
}

/// What the status of the controls reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NowPlayingStatus {
    Stopped,
    Playing,
    Paused,
}

mirror_enum!(np::Status, NowPlayingStatus; Stopped, Playing, Paused);

/// What the controls offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct NowPlayingControls {
    pub status: NowPlayingStatus,
    pub can_play: bool,
    pub can_seek: bool,
    pub can_previous: bool,
    pub can_next: bool,
}

/// The status and the enabled buttons for these facts.
#[uniffi::export]
pub fn now_playing_controls(facts: NowPlayingFacts) -> NowPlayingControls {
    let c = np::Facts::from(facts).controls();
    NowPlayingControls {
        status: c.status.into(),
        can_play: c.can_play,
        can_seek: c.can_seek,
        can_previous: c.can_previous,
        can_next: c.can_next,
    }
}

/// Decides when the position and length are sent to the system again. One per window; `reset` when another file
/// opens.
#[derive(uniffi::Object)]
pub struct NowPlayingTimeline {
    inner: Mutex<np::Timeline>,
}

#[uniffi::export]
impl NowPlayingTimeline {
    #[uniffi::constructor]
    pub fn new() -> std::sync::Arc<NowPlayingTimeline> {
        std::sync::Arc::new(NowPlayingTimeline {
            inner: Mutex::new(np::Timeline::default()),
        })
    }

    /// Whether the timeline must be sent now; when it is, the send is recorded.
    pub fn due(&self, facts: NowPlayingFacts) -> bool {
        lock_unpoisoned(&self.inner).due(Instant::now(), &facts.into())
    }

    /// Records a send made for another reason (a seek the person asked for).
    pub fn record(&self, facts: NowPlayingFacts) {
        lock_unpoisoned(&self.inner).record(Instant::now(), &facts.into());
    }

    /// Forgets what was sent: another file opened, or none is.
    pub fn reset(&self) {
        lock_unpoisoned(&self.inner).reset();
    }
}

/// The picture the controls show for a file.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum NowPlayingArt {
    /// The cover of the file, found elsewhere.
    Cover,
    /// A frame of the file at this second.
    Frame { secs: f64 },
}

/// Which picture stands for a file, or `None`. An address gets a frame only when `preview_allowed`.
#[uniffi::export]
pub fn now_playing_art(
    profile: MediaProfile,
    duration: f64,
    has_picture_size: bool,
    is_address: bool,
    preview_allowed: bool,
) -> Option<NowPlayingArt> {
    np::art_request(
        &profile.into(),
        duration,
        has_picture_size,
        is_address,
        preview_allowed,
    )
    .map(|request| match request {
        np::ArtRequest::Cover => NowPlayingArt::Cover,
        np::ArtRequest::Frame { secs } => NowPlayingArt::Frame { secs },
    })
}

/// An artist or album as the controls show it: trimmed, none when empty.
#[uniffi::export]
pub fn now_playing_tag(tag: Option<String>) -> Option<String> {
    np::clean_tag(tag.as_deref())
}

/// The title the controls show: the media title, else the name of the file or address.
#[uniffi::export]
pub fn now_playing_title(media_title: Option<String>, path: String) -> String {
    np::title(media_title.as_deref(), Path::new(&path))
}
