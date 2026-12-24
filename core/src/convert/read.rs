//! What is in a file, read by a silent libmpv that a worker keeps for file after file.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::{Failure, Refusal};
use crate::cast::media::CastMedia;
use crate::engine::mpv::{Mpv, MpvEvent, MpvFormat, MpvLib, MpvNode};
use crate::error::CoreError;

#[cfg(test)]
mod tests;

/// Nothing is shown or heard, and nothing but the file itself is opened: `access-references`
/// covers playlists, EDL, cue sheets, segments and linked files, and the empty protocol list what
/// FFmpeg would open on its own, as for a concat script.
const OPTIONS: [(&str, &str); 14] = [
    ("vo", "null"),
    ("ao", "null"),
    ("pause", "yes"),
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
/// Longest wait for mpv to let go of a file.
const STOP_LIMIT: Duration = Duration::from_secs(2);
/// How late a cancel may be noticed; an event wakes at once.
const POLL: Duration = Duration::from_millis(20);

const SAMPLE_FORMAT: &str = "audio-params/format";
const GAMMA: &str = "video-params/gamma";

/// A silent libmpv, kept by a worker and used for file after file.
pub(crate) struct Reader {
    mpv: Mpv,
}

/// What a file holds.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaFacts {
    pub media: CastMedia,
    /// One for each of `media.audio`, in the same order.
    pub audio: Vec<AudioFacts>,
    pub cover: Option<Cover>,
    pub chapters: usize,
    pub bytes: u64,
}

/// What a conversion needs to know of an audio track beyond [`CastMedia`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFacts {
    pub ff_index: i64,
    pub sample_rate: u32,
    /// Bits per sample worth writing: 24 for lossless sound wider than 16, else 16.
    pub depth: u8,
    pub language: Option<String>,
    pub title: Option<String>,
}

/// The picture attached to a sound file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cover {
    pub ff_index: i64,
    pub codec: String,
}

impl Reader {
    pub fn new(lib: &Arc<MpvLib>) -> Result<Reader, Failure> {
        Ok(Reader { mpv: silent(lib)? })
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
        let deadline = Instant::now() + limit;
        self.mpv.command(&["loadfile", target]).map_err(tool)?;
        let facts = self
            .wait_loaded(cancel, deadline)
            .and_then(|()| self.facts(cancel, metadata.len()));
        self.unload();
        facts
    }

    fn wait_loaded(&self, cancel: &AtomicBool, deadline: Instant) -> Result<(), Failure> {
        let mut started = false;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(Failure::Cancelled);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Failure::Stalled);
            }
            match self.mpv.wait_event(left.min(POLL)) {
                MpvEvent::StartFile => started = true,
                MpvEvent::FileLoaded if started => return Ok(()),
                MpvEvent::EndFile { error, .. } if started => return Err(refusal(error)),
                MpvEvent::Shutdown => return Err(Failure::Tool("mpv has shut down".into())),
                _ => {}
            }
        }
    }

    /// The description of the file just loaded.
    fn facts(&self, cancel: &AtomicBool, bytes: u64) -> Result<MediaFacts, Failure> {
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
        // The transfer curve, and often the pixel format, show only on a decoded frame.
        let gamma = match picture {
            Some(_) => self.decoded(GAMMA, cancel)?,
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
        let duration = self.mpv.get_property_f64("duration").ok();
        let media = CastMedia::from_mpv(&format, duration, &list, pixel_format, gamma.as_deref());
        let cover = match tracks.iter().find(|t| flag(t, "albumart")) {
            Some(track) => Some(Cover {
                ff_index: ff_index(track)?,
                codec: text(track, "codec").unwrap_or_default().to_string(),
            }),
            None => None,
        };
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
                sample_rate: track
                    .get("demux-samplerate")
                    .and_then(MpvNode::as_i64)
                    .and_then(|rate| u32::try_from(rate).ok())
                    .unwrap_or(0),
                depth: self.depth(track, stream.id, cancel)?,
                language: text(track, "lang").map(str::to_string),
                title: text(track, "title").map(str::to_string),
            });
        }
        let chapters = self.mpv.get_property_i64("chapter-list/count").unwrap_or(0);
        Ok(MediaFacts {
            media,
            audio,
            cover,
            chapters: usize::try_from(chapters).unwrap_or(0),
            bytes,
        })
    }

    fn depth(&self, track: &MpvNode, id: i64, cancel: &AtomicBool) -> Result<u8, Failure> {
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
                self.decoded(SAMPLE_FORMAT, cancel)?
            }
        };
        let wide = format.is_some_and(|f| !matches!(f.as_str(), "u8" | "u8p" | "s16" | "s16p"));
        Ok(if wide { 24 } else { 16 })
    }

    /// The value of `property` once a decoder gives it; `None` when none does.
    fn decoded(&self, property: &str, cancel: &AtomicBool) -> Result<Option<String>, Failure> {
        let deadline = Instant::now() + DECODE_LIMIT;
        loop {
            if let Ok(value) = self.mpv.get_property_string(property) {
                return Ok(Some(value));
            }
            if cancel.load(Ordering::SeqCst) {
                return Err(Failure::Cancelled);
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            // The properties are observed, so their arrival is an event too.
            if let MpvEvent::EndFile { .. } | MpvEvent::Shutdown = self.mpv.wait_event(POLL) {
                return Ok(None);
            }
        }
    }

    /// Lets go of the file and leaves no event of it behind.
    fn unload(&mut self) {
        let deadline = Instant::now() + STOP_LIMIT;
        let _ = self.mpv.command(&["stop"]);
        while !self.mpv.get_property_bool("idle-active").unwrap_or(false) {
            if Instant::now() >= deadline {
                self.replace();
                return;
            }
            self.mpv.wait_event(Duration::from_millis(1));
        }
        while self.mpv.wait_event(Duration::ZERO) != MpvEvent::None {}
        let _ = self.mpv.set_property_string("aid", "auto");
    }

    /// Takes a new instance for one that does not let go of its file. The old one is closed aside,
    /// as closing may wait for that file too.
    fn replace(&mut self) {
        log::warn!("convert: mpv does not stop, taking another");
        match silent(self.mpv.lib()) {
            Ok(mpv) => {
                let old = std::mem::replace(&mut self.mpv, mpv);
                thread::spawn(move || drop(old));
            }
            Err(e) => log::warn!("convert: cannot start mpv: {e:?}"),
        }
    }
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
fn is_address(path: &Path) -> bool {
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
