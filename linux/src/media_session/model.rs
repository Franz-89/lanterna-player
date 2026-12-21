//! The data the player publishes over D-Bus: statuses, metadata, snapshots and what changed between two of them (no GTK objects).

use super::*;

// ---------------------------------------------------------------------------------------------
// Pure parts

/// Seconds to the microseconds MPRIS uses (negative and non-finite values become 0).
pub fn to_micros(secs: f64) -> i64 {
    if secs.is_finite() && secs > 0.0 {
        (secs * 1_000_000.0).round().min(i64::MAX as f64) as i64
    } else {
        0
    }
}

pub fn from_micros(us: i64) -> f64 {
    us as f64 / 1_000_000.0
}

/// The object path naming the `n`th file of this run.
pub fn track_id(n: u64) -> String {
    format!("/io/github/franz_89/lanterna_player/track/{n}")
}

/// `(can_go_previous, can_go_next)` for the file's place in its folder playlist.
pub fn can_go(folder: Option<(usize, usize)>) -> (bool, bool) {
    let step = |forward| {
        lanterna_core::library::playlist::can_step(folder, forward, lanterna_core::Repeat::Off)
    };
    (step(false), step(true))
}

/// Where the picture is taken, in seconds; `None` when the duration is unknown.
pub fn art_seconds(duration: f64) -> Option<f64> {
    (duration.is_finite() && duration > 0.0).then_some(duration * ART_FRACTION)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Stopped,
    Playing,
    Paused,
}

impl Status {
    /// Windows' rule: stopped without a file, paused at the end of one.
    pub fn of(has_media: bool, paused: bool, eof: bool) -> Status {
        if !has_media {
            Status::Stopped
        } else if paused || eof {
            Status::Paused
        } else {
            Status::Playing
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Status::Stopped => "Stopped",
            Status::Playing => "Playing",
            Status::Paused => "Paused",
        }
    }
}

/// The file the controls describe.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackMeta {
    pub id: String,
    pub title: String,
    pub url: String,
    pub length_us: i64,
    pub art_url: Option<String>,
    /// Artist and album of a music file (from its tags).
    pub artist: Option<String>,
    pub album: Option<String>,
}

/// The `Metadata` dictionary (`NoTrack` and nothing else when there is no file).
pub fn metadata(track: Option<&TrackMeta>) -> HashMap<String, glib::Variant> {
    let mut map = HashMap::new();
    let id = track.map_or(NO_TRACK, |t| t.id.as_str());
    if let Ok(path) = glib::variant::ObjectPath::try_from(id.to_owned()) {
        map.insert("mpris:trackid".to_owned(), path.to_variant());
    }
    if let Some(t) = track {
        if t.length_us > 0 {
            map.insert("mpris:length".to_owned(), t.length_us.to_variant());
        }
        map.insert("xesam:title".to_owned(), t.title.to_variant());
        // An empty list when there is no artist: GNOME shows "Unknown artist" when the key is missing.
        let artists: Vec<&str> = t.artist.as_deref().into_iter().collect();
        map.insert("xesam:artist".to_owned(), artists.to_variant());
        if let Some(album) = &t.album {
            map.insert("xesam:album".to_owned(), album.to_variant());
        }
        map.insert("xesam:url".to_owned(), t.url.to_variant());
        if let Some(art) = &t.art_url {
            map.insert("mpris:artUrl".to_owned(), art.to_variant());
        }
    }
    map
}

/// What a client can see change; two equal snapshots need no signal. The file itself is a counter
/// (`track_rev`) so building one never copies strings.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Snapshot {
    pub status: Status,
    pub track_rev: u64,
    pub has_media: bool,
    /// The file can be played and paused (a still picture cannot).
    pub can_pause: bool,
    /// The file has a time to seek in.
    pub can_seek: bool,
    /// Volume in hundredths (app volume 0-130 is MPRIS 0.0-1.3).
    pub volume: i32,
    /// Speed in thousandths.
    pub rate: i32,
    pub can_previous: bool,
    pub can_next: bool,
}

/// The properties that differ between two snapshots.
pub fn changed(old: &Snapshot, new: &Snapshot) -> Vec<&'static str> {
    let mut names = Vec::new();
    let mut add = |differs: bool, name: &'static str| {
        if differs {
            names.push(name);
        }
    };
    add(old.status != new.status, "PlaybackStatus");
    add(old.track_rev != new.track_rev, "Metadata");
    add(old.volume != new.volume, "Volume");
    add(old.rate != new.rate, "Rate");
    add(old.can_next != new.can_next, "CanGoNext");
    add(old.can_previous != new.can_previous, "CanGoPrevious");
    let mut add_once = |differs: bool, name: &'static str| {
        if differs && !names.contains(&name) {
            names.push(name);
        }
    };
    add_once(old.has_media != new.has_media, "CanPlay");
    add_once(old.has_media != new.has_media, "CanPause");
    add_once(old.has_media != new.has_media, "CanSeek");
    add_once(old.can_pause != new.can_pause, "CanPlay");
    add_once(old.can_pause != new.can_pause, "CanPause");
    add_once(old.can_seek != new.can_seek, "CanSeek");
    names
}

/// True when `position` is not where playback that was at `last_position` (`elapsed` seconds ago,
/// running or not) should be: the user, or a client, sought. A position that lags behind (a stall
/// while buffering or loading) is not a seek unless it went back.
pub fn is_seek(last_position: f64, playing: bool, speed: f64, elapsed: f64, position: f64) -> bool {
    let expected = if playing {
        last_position + elapsed * speed
    } else {
        last_position
    };
    position > expected + SEEK_JUMP_SECS || position < last_position - SEEK_JUMP_SECS
}

/// The MIME types of the desktop file, which is also what the file manager offers for "Open with".
pub(super) fn mime_types() -> Vec<String> {
    include_str!("../../data/io.github.franz_89.lanterna-player.desktop")
        .lines()
        .find_map(|l| l.strip_prefix("MimeType="))
        .map(|v| {
            v.split(';')
                .filter(|m| !m.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}
