//! Types shared with Swift: the records, enums and the observer trait the app reads.

use super::*;

/// Quality of the video sent to a TV when it has to be converted (the setting).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Enum)]
pub enum CastQuality {
    #[default]
    Auto,
    P1080,
    P720,
    P2160,
}

impl From<Quality> for CastQuality {
    fn from(q: Quality) -> Self {
        match q {
            Quality::Auto => CastQuality::Auto,
            Quality::P1080 => CastQuality::P1080,
            Quality::P720 => CastQuality::P720,
            Quality::P2160 => CastQuality::P2160,
        }
    }
}

impl From<CastQuality> for Quality {
    fn from(q: CastQuality) -> Self {
        match q {
            CastQuality::Auto => Quality::Auto,
            CastQuality::P1080 => Quality::P1080,
            CastQuality::P720 => Quality::P720,
            CastQuality::P2160 => Quality::P2160,
        }
    }
}

/// A TV that was found once, kept in the settings so it can be probed directly next time.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct KnownTv {
    pub location: String,
    pub udn: String,
    pub name: String,
}

impl From<CoreKnownTv> for KnownTv {
    fn from(t: CoreKnownTv) -> Self {
        KnownTv {
            location: t.location,
            udn: t.udn,
            name: t.name,
        }
    }
}

impl From<KnownTv> for CoreKnownTv {
    fn from(t: KnownTv) -> Self {
        CoreKnownTv {
            location: t.location,
            udn: t.udn,
            name: t.name,
        }
    }
}

/// A TV of the cast list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CastDeviceItem {
    /// Stable for the run: what [`CastCoordinator::start`] takes.
    pub id: u64,
    pub name: String,
    /// Model, empty when it adds nothing to the name.
    pub model: String,
}

/// The word shown after "Casting to <TV>".
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CastPhase {
    Connecting,
    Waiting,
    Playing,
    Paused,
    Error,
}

/// The running cast, as the window shows it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CastSessionInfo {
    pub device_name: String,
    pub phase: CastPhase,
    /// Seconds: the TV's, until it reports its own the local one.
    pub position: f64,
    /// The TV's duration, 0 when unknown.
    pub duration: f64,
    /// Volume of the TV, 0 to 100.
    pub volume: f64,
    pub muted: bool,
    /// A stop requested by the user is under way.
    pub leaving: bool,
}

/// Everything the window needs to draw the cast button, the list and the remote-control mode.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CastSnapshot {
    /// The TVs found, sorted by name.
    pub devices: Vec<CastDeviceItem>,
    pub searching: bool,
    pub session: Option<CastSessionInfo>,
    /// Taken under the lock: the observer is told from several threads, so a snapshot (or a leave) with a
    /// smaller number than one already seen is stale and must be dropped.
    pub seq: u64,
}

/// A message for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CastNotice {
    /// The TV shows nothing yet: it may be asking to allow the connection.
    AcceptHint,
    /// The TV is not reading the video.
    NoConnection,
    SubtitleUnavailable,
    /// HDR was turned into SDR in a lossy way.
    ColorsDiffer,
    /// A command did not reach the TV.
    CommandFailed,
    Ended,
    StoppedOnTv,
    Lost,
    Failed,
    NoEncoder,
}

/// What happens to the local playback when the cast mode ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CastResume {
    /// Continue playing from `position` (the user stopped the cast).
    Play,
    /// Wait there, paused (the cast ended by itself).
    Pause,
    /// Back to the local state from before the cast: paused or playing as it was, where it is.
    Restore,
    /// Another file is open or on its way: only the pause made for the cast is undone.
    NewFile,
}

/// The cast mode ended.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CastLeft {
    pub resume: CastResume,
    /// For `Play` and `Pause`.
    pub position: f64,
    /// Whether the local playback is paused from here on.
    pub paused: bool,
    pub notice: Option<CastNotice>,
    /// Same counter as `CastSnapshot::seq`: snapshots numbered below it describe the cast that just ended.
    pub seq: u64,
}

/// What the player wants cast.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CastRequest {
    pub device_id: u64,
    pub path: String,
    pub title: String,
    /// Where the local playback is, seconds.
    pub position: f64,
    pub duration: f64,
    /// Local volume, 0 to 100 (shown until the TV reports its own).
    pub volume: f64,
    /// The local playback is paused.
    pub paused: bool,
    pub quality: CastQuality,
    pub audio_track: Option<i64>,
    pub sub_track: Option<i64>,
    pub keep_sub_style: bool,
}

/// Receives what the cast does. Implemented in Swift. Methods run on worker threads: hop to the
/// main thread.
#[uniffi::export(with_foreign)]
pub trait CastObserver: Send + Sync {
    /// Something shown changed: the list, the search, or the running cast.
    fn on_snapshot(&self, snapshot: CastSnapshot);
    fn on_notice(&self, notice: CastNotice);
    /// The cast mode ended; the window resumes the local playback as told.
    fn on_left(&self, left: CastLeft);
    /// The cast was left for another file and its TV is silent now: that file plays.
    fn on_play_new_file(&self);
    /// The list of remembered TVs changed: store it in the settings.
    fn on_known_tvs(&self, tvs: Vec<KnownTv>);
}
