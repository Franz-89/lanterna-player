//! What is in a file, read by a silent libmpv that a worker keeps for file after file.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::{Failure, Refusal};
use crate::cast::media::{CastMedia, Container};
use crate::engine::mpv::{Mpv, MpvEvent, MpvFormat, MpvLib, MpvNode};
use crate::error::CoreError;

#[cfg(test)]
mod tests;

/// Nothing is shown or heard, and nothing but the file itself is opened: `access-references`
/// covers playlists, EDL, cue sheets, segments and linked files, and the empty protocol list what
/// FFmpeg would open on its own, as for a concat script.
const OPTIONS: [(&str, &str); 15] = [
    ("vo", "null"),
    ("ao", "null"),
    ("pause", "yes"),
    // A short file is at its end at once, paused or not, and would be gone before it is read.
    ("keep-open", "yes"),
    ("idle", "yes"),
    ("config", "no"),
    ("terminal", "no"),
    ("ytdl", "no"),
    ("load-scripts", "no"),
    ("audio-file-auto", "no"),
    ("sub-auto", "no"),
    ("cover-art-auto", "no"),
    // A cover is listed but not decoded.
    ("audio-display", "no"),
    ("access-references", "no"),
    ("demuxer-lavf-o", "protocol_whitelist=none"),
];

const LOAD_LIMIT: Duration = Duration::from_secs(15);
/// Longest wait for what only a decoder knows.
const DECODE_LIMIT: Duration = Duration::from_secs(2);
/// The tags a user is told of when the new file cannot hold them.
pub(super) const USUAL_TAGS: [&str; 11] = [
    "title",
    "artist",
    "album",
    "album_artist",
    "track",
    "disc",
    "date",
    "genre",
    "composer",
    "comment",
    "lyrics",
];

/// Longest wait for mpv to let go of a file.
const STOP_LIMIT: Duration = Duration::from_secs(2);
/// How late a cancel may be noticed; an event wakes at once.
const POLL: Duration = Duration::from_millis(20);

const SAMPLE_FORMAT: &str = "audio-params/format";
const GAMMA: &str = "video-params/gamma";

/// The reply id of the `stop` that ends a load.
const STOPPED: u64 = 1;

/// A silent libmpv, kept by a worker and used for file after file.
pub struct Reader {
    lib: Arc<MpvLib>,
    /// `None` after an instance was given up, until the next file.
    mpv: Option<Mpv>,
}

/// What a file holds.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaFacts {
    pub media: CastMedia,
    /// One for each of `media.audio`, in the same order.
    pub audio: Vec<AudioFacts>,
    /// The front cover when the file says which of its pictures that is, else the first.
    pub cover: Option<Cover>,
    /// The tags of [`USUAL_TAGS`] that have a text, by the names of `ffmpeg` in lower case. One
    /// kept by language, as ID3 does, ends in `-` and three letters.
    pub tags: Vec<(String, String)>,
    pub chapters: usize,
    pub bytes: u64,
}

/// What a conversion needs to know of an audio track beyond [`CastMedia`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFacts {
    pub ff_index: i64,
    /// The name of the decoder, which tells one kind of PCM from another.
    pub codec_name: String,
    pub sample_rate: u32,
    /// The speakers of the channels, as mpv and `ffmpeg` name them (`5.1(side)`); `None` when the
    /// file does not say.
    pub layout: Option<String>,
    /// Bits per sample worth writing: 24 for lossless sound wider than 16, else 16.
    pub depth: u8,
    pub language: Option<String>,
    pub title: Option<String>,
}

/// The picture attached to a sound file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cover {
    /// `None` for an attachment of a Matroska file, which mpv does not number.
    pub ff_index: Option<i64>,
    /// Its place among the pictures of the file.
    pub nth: usize,
    pub codec: String,
}

impl Reader {
    pub fn new(lib: &Arc<MpvLib>) -> Result<Reader, Failure> {
        Ok(Reader {
            lib: Arc::clone(lib),
            mpv: Some(silent(lib)?),
        })
    }

    /// Reads the streams of the local file `path`; network addresses are refused.
    pub fn media(&mut self, path: &Path, cancel: &AtomicBool) -> Result<MediaFacts, Failure> {
        self.media_within(path, cancel, LOAD_LIMIT)
    }

    fn media_within(
        &mut self,
        path: &Path,
        cancel: &AtomicBool,
        limit: Duration,
    ) -> Result<MediaFacts, Failure> {
        if is_address(path) {
            return Err(Failure::Refused(Refusal::Network));
        }
        let metadata = fs::metadata(path)?;
        if !metadata.is_file() {
            return Err(not_media());
        }
        // Absolute, so that mpv takes no leading `-` or `~` for something else. Making an absolute
        // path absolute again would drop a trailing dot on Windows.
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::path::absolute(path)?
        };
        let target = absolute.to_str().ok_or_else(|| {
            Failure::Refused(Refusal::Unreadable("the name is not valid UTF-8".into()))
        })?;
        self.load(target, metadata.len(), cancel, limit)
    }

    /// Loads `target`, which has passed the checks, reads it and lets go of it.
    fn load(
        &mut self,
        target: &str,
        bytes: u64,
        cancel: &AtomicBool,
        limit: Duration,
    ) -> Result<MediaFacts, Failure> {
        let deadline = Instant::now() + limit;
        let mpv = match self.mpv.take() {
            Some(mpv) => mpv,
            None => silent(&self.lib)?,
        };
        let mut load = Load {
            mpv: &mpv,
            cancel,
            started: false,
            ended: false,
        };
        let facts = mpv
            .command(&["loadfile", target])
            .map_err(tool)
            .and_then(|()| load.wait_loaded(deadline))
            .and_then(|()| load.facts(bytes));
        if load.unload() {
            self.mpv = Some(mpv);
        } else {
            close_aside(mpv);
        }
        facts
    }
}

/// One file in an instance, from `loadfile` until the instance has let go of it.
struct Load<'a> {
    mpv: &'a Mpv,
    cancel: &'a AtomicBool,
    started: bool,
    ended: bool,
}

impl Load<'_> {
    /// The next event, noting whether the file has been started and ended.
    fn wait(&mut self, timeout: Duration) -> MpvEvent {
        let event = self.mpv.wait_event(timeout);
        match event {
            MpvEvent::StartFile => self.started = true,
            MpvEvent::EndFile { .. } => self.ended = true,
            _ => {}
        }
        event
    }

    fn check_cancel(&self) -> Result<(), Failure> {
        if self.cancel.load(Ordering::SeqCst) {
            Err(Failure::Cancelled)
        } else {
            Ok(())
        }
    }

    fn wait_loaded(&mut self, deadline: Instant) -> Result<(), Failure> {
        loop {
            self.check_cancel()?;
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Failure::Stalled);
            }
            match self.wait(left.min(POLL)) {
                MpvEvent::FileLoaded if self.started => return Ok(()),
                MpvEvent::EndFile { error, .. } if self.started => return Err(refusal(error)),
                MpvEvent::Shutdown => return Err(Failure::Tool("mpv has shut down".into())),
                _ => {}
            }
        }
    }

    /// The description of the file just loaded.
    fn facts(&mut self, bytes: u64) -> Result<MediaFacts, Failure> {
        let format = self
            .mpv
            .get_property_string("file-format")
            .unwrap_or_default();
        // A list of other files loads even though none of them is opened.
        if format
            .split(',')
            .any(|name| matches!(name, "hls" | "applehttp" | "dash" | "concat"))
        {
            return Err(not_media());
        }
        let list = self.mpv.get_property_node("track-list").map_err(tool)?;
        let tracks = list.as_array().unwrap_or_default();
        let picture = tracks.iter().find(|t| {
            text(t, "type") == Some("video") && !flag(t, "albumart") && !flag(t, "image")
        });
        // Read before any wait for a decoder, during which the file may end.
        let tags = self
            .mpv
            .get_property_node("metadata")
            .map_or_else(|_| Vec::new(), |metadata| usual_tags(&metadata));
        let duration = self.mpv.get_property_f64("duration").ok();
        let chapters = self.mpv.get_property_i64("chapter-list/count").unwrap_or(0);
        // The transfer curve, and often the pixel format, show only on a decoded frame.
        let gamma = match picture {
            Some(_) => self.decoded(GAMMA, "vid")?,
            None => None,
        };
        let decoded_format = self
            .mpv
            .get_property_string("video-params/pixelformat")
            .ok();
        let pixel_format = decoded_format.as_deref().or_else(|| {
            tracks
                .iter()
                .find(|t| text(t, "type") == Some("video") && !flag(t, "albumart"))
                .and_then(|t| text(t, "format-name"))
        });
        let mut media =
            CastMedia::from_mpv(&format, duration, &list, pixel_format, gamma.as_deref());
        // Casting takes Sony Wave64 for WAV; converting it to WAV is real work.
        if format == "w64" {
            media.container = Container::Other(format);
        }
        let cover = tracks
            .iter()
            .filter(|t| flag(t, "albumart"))
            .enumerate()
            .min_by_key(|(_, track)| rank(track))
            .map(|(nth, track)| Cover {
                ff_index: track.get("ff-index").and_then(MpvNode::as_i64),
                nth,
                codec: text(track, "codec").unwrap_or_default().to_string(),
            });
        if media.video.is_none() && media.audio.is_empty() {
            return Err(not_media());
        }
        let mut audio = Vec::with_capacity(media.audio.len());
        for stream in &media.audio {
            let track = tracks
                .iter()
                .find(|t| {
                    text(t, "type") == Some("audio")
                        && t.get("id").and_then(MpvNode::as_i64) == Some(stream.id)
                })
                .ok_or_else(not_media)?;
            audio.push(AudioFacts {
                ff_index: ff_index(track)?,
                codec_name: text(track, "codec").unwrap_or_default().to_string(),
                sample_rate: track
                    .get("demux-samplerate")
                    .and_then(MpvNode::as_i64)
                    .and_then(|rate| u32::try_from(rate).ok())
                    .unwrap_or(0),
                layout: text(track, "demux-channels")
                    .filter(|name| !name.starts_with("unknown"))
                    .map(str::to_string),
                depth: self.depth(track, stream.id)?,
                language: text(track, "lang").map(str::to_string),
                title: text(track, "title").map(str::to_string),
            });
        }
        Ok(MediaFacts {
            media,
            audio,
            cover,
            tags,
            chapters: usize::try_from(chapters).unwrap_or(0),
            bytes,
        })
    }

    fn depth(&mut self, track: &MpvNode, id: i64) -> Result<u8, Failure> {
        if !lossless(track) {
            return Ok(16);
        }
        let format = match text(track, "format-name") {
            Some(format) => Some(format.to_string()),
            // ALAC among others: only the decoder of the selected track says it.
            None => {
                let id = id.to_string();
                if self.mpv.get_property_string("aid").ok().as_ref() != Some(&id) {
                    // Off first, so that the format of the track before is not taken for this one.
                    self.mpv.set_property_string("aid", "no").map_err(tool)?;
                    self.mpv.set_property_string("aid", &id).map_err(tool)?;
                }
                self.decoded(SAMPLE_FORMAT, "aid")?
            }
        };
        let wide = format.is_some_and(|f| !matches!(f.as_str(), "u8" | "u8p" | "s16" | "s16p"));
        Ok(if wide { 24 } else { 16 })
    }

    /// The value of `property` once a decoder gives it; `None` when none does, which shows as the
    /// end of the file or as `selection` having no track left.
    fn decoded(&mut self, property: &str, selection: &str) -> Result<Option<String>, Failure> {
        let deadline = Instant::now() + DECODE_LIMIT;
        loop {
            if let Ok(value) = self.mpv.get_property_string(property) {
                return Ok(Some(value));
            }
            self.check_cancel()?;
            let deselected = self
                .mpv
                .get_property_string(selection)
                .is_ok_and(|track| track == "no");
            if self.ended || deselected || Instant::now() >= deadline {
                return Ok(None);
            }
            // The properties are observed, so their arrival is an event too.
            self.wait(POLL);
        }
    }

    /// Stops the file and waits until the instance has closed it, leaving no event of it behind.
    /// `false` when it does not in time: the instance may be blocked on the file, so up to there
    /// nothing is asked of it that would wait for an answer.
    fn unload(&mut self) -> bool {
        if self.mpv.command_async(STOPPED, &["stop"]).is_err() {
            return false;
        }
        let deadline = Instant::now() + STOP_LIMIT;
        let mut stopped = false;
        // A file that was started is closed only at its end; one stopped before that never starts.
        while !(stopped && (self.ended || !self.started)) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            if let MpvEvent::CommandReply {
                reply_id: STOPPED, ..
            } = self.wait(left)
            {
                stopped = true;
            }
        }
        while self.mpv.wait_event(Duration::ZERO) != MpvEvent::None {}
        self.mpv.set_property_string("aid", "auto").is_ok()
    }
}

/// How well a picture track serves as the cover, the lowest best: one that says it is the front,
/// then an attachment named as one, then any.
fn rank(track: &MpvNode) -> u8 {
    let comment = track.get("metadata").and_then(|m| text(m, "comment"));
    let title = text(track, "title");
    let front = |name: &str| name.eq_ignore_ascii_case("Cover (front)");
    if comment.is_some_and(front) || title.is_some_and(front) {
        0
    } else if title.is_some_and(|name| name.to_ascii_lowercase().starts_with("cover.")) {
        1
    } else {
        2
    }
}

/// The usual tags of the map mpv gives for `metadata`.
fn usual_tags(metadata: &MpvNode) -> Vec<(String, String)> {
    let MpvNode::Map(entries) = metadata else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|(name, value)| {
            let name = name.to_ascii_lowercase();
            let value = value.as_str().filter(|value| !value.is_empty())?;
            USUAL_TAGS
                .contains(&tag_name(&name))
                .then(|| (name, value.to_string()))
        })
        .collect()
}

/// `name` without the language ID3 keeps a comment or lyrics by.
pub(super) fn tag_name(name: &str) -> &str {
    match name.rsplit_once('-') {
        Some((tag @ ("comment" | "lyrics"), language))
            if language.len() == 3 && language.bytes().all(|b| b.is_ascii_alphabetic()) =>
        {
            tag
        }
        _ => name,
    }
}

/// Closes an instance that does not let go of its file on a thread of its own: closing waits for
/// that file too. The thread lasts until the read returns, or else until the app ends.
fn close_aside(mpv: Mpv) {
    log::warn!("convert: mpv does not stop, giving it up");
    thread::spawn(move || drop(mpv));
}

fn silent(lib: &Arc<MpvLib>) -> Result<Mpv, Failure> {
    let options = OPTIONS.map(|(name, value)| (name.to_string(), value.to_string()));
    let mpv = Mpv::new(Arc::clone(lib), &options).map_err(tool)?;
    for property in [SAMPLE_FORMAT, GAMMA] {
        mpv.observe(property, MpvFormat::String, 0).map_err(tool)?;
    }
    Ok(mpv)
}

/// Whether `path` is an address rather than a file: `scheme://`, which takes in mpv's own `edl://`,
/// `memory://` and `lavf://`. One letter before the colon is a drive.
pub(super) fn is_address(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.split_once("://").is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-._".contains(c))
    })
}

fn lossless(track: &MpvNode) -> bool {
    match text(track, "codec").unwrap_or_default() {
        "flac" | "alac" | "ape" | "wavpack" | "tta" | "tak" | "truehd" | "mlp" | "wmalossless"
        | "shorten" | "mp4als" | "ralf" => true,
        "dts" => text(track, "codec-profile").is_some_and(|p| p.contains("MA")),
        "pcm_alaw" | "pcm_mulaw" | "pcm_vidc" => false,
        codec => codec.starts_with("pcm_") || codec.starts_with("dsd_"),
    }
}

fn text<'a>(track: &'a MpvNode, key: &str) -> Option<&'a str> {
    track
        .get(key)
        .and_then(MpvNode::as_str)
        .filter(|s| !s.is_empty())
}

fn flag(track: &MpvNode, key: &str) -> bool {
    track.get(key).and_then(MpvNode::as_bool).unwrap_or(false)
}

/// The stream's number for `-map`; without it the file cannot be converted.
fn ff_index(track: &MpvNode) -> Result<i64, Failure> {
    track
        .get("ff-index")
        .and_then(MpvNode::as_i64)
        .ok_or_else(|| Failure::Refused(Refusal::Unreadable("no stream number".into())))
}

fn not_media() -> Failure {
    Failure::Refused(Refusal::NotMedia)
}

/// Why mpv ended a file before loading it.
fn refusal(error: Option<String>) -> Failure {
    match error.as_deref() {
        None | Some("unrecognized file format" | "no audio or video data played") => not_media(),
        Some(error) => Failure::Refused(Refusal::Unreadable(error.to_string())),
    }
}

fn tool(error: CoreError) -> Failure {
    Failure::Tool(error.to_string())
}
