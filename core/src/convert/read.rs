//! What is in a file, read by a silent libmpv that a worker keeps for file after file.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::video::MOST_FPS;
use super::{Failure, Format, Refusal};
use crate::cast::media::{CastMedia, Container};
use crate::engine::mpv::{Mpv, MpvEvent, MpvFormat, MpvLib, MpvNode};
use crate::error::CoreError;
use crate::media::formats::lower_extension;
use crate::video360::projection;

mod camera;
mod data;
mod dolby;
mod edits;
mod id3;
mod matroska;
#[cfg(test)]
mod tests;

/// Nothing is shown or heard, and nothing but the file itself is opened: `access-references`
/// covers playlists, EDL, cue sheets, segments and linked files, and the empty protocol list what
/// FFmpeg would open on its own, as for a concat script.
const OPTIONS: [(&str, &str); 16] = [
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
    // One picture is wanted: more threads would hold more of them, and read many videos slower.
    ("vd-lavc-threads", "1"),
];

const LOAD_LIMIT: Duration = Duration::from_secs(15);
/// The attachments of a Matroska file that `ffmpeg` takes for pictures, by their codecs.
const ATTACHED: [&str; 4] = ["mjpeg", "png", "gif", "tiff"];

/// The tags a user is told of when the new file cannot hold them.
const USUAL_TAGS: [&str; 11] = [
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
/// How long the pictures of a file that claims too many are counted.
const PACE_LIMIT: Duration = Duration::from_secs(2);
/// How late a cancel may be noticed; an event wakes at once.
const POLL: Duration = Duration::from_millis(20);

const SAMPLE_FORMAT: &str = "audio-params/format";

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
    /// The tags [`usual_tag`] knows that have a text, by the names the file gives them. A byte
    /// that is no UTF-8 reads as U+FFFD.
    /// A tag with several values is one with all of them, joined by `;`.
    pub tags: Vec<(String, String)>,
    /// Some tag has more values than `tags` can say.
    pub tags_cut: bool,
    pub chapters: Vec<Chapter>,
    pub bytes: u64,
    pub video_facts: VideoFacts,
    /// The videos, pictures attached or beside the main one aside: the main one first.
    pub videos: Vec<TrackFacts>,
    /// One for each of `media.subtitles`, in the same order.
    pub subtitles: Vec<TrackFacts>,
}

/// What a video or subtitle track says of itself, for who lists the tracks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackFacts {
    /// The name of the decoder, as `ffmpeg` has it.
    pub codec: String,
    /// Of a video, as its decoder names it (`High`); `None` when nothing says.
    pub profile: Option<String>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub default: bool,
    pub forced: bool,
    /// The size of a video upright, zero when the header says none; zero of subtitles.
    pub width: u32,
    pub height: u32,
    /// Pictures a second of a video.
    pub fps: Option<f64>,
}

/// What a conversion needs to know of a video beyond [`CastMedia`], whose `video` is the main one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VideoFacts {
    pub dolby_vision: Option<DolbyVision>,
    pub interlaced: bool,
    /// Degrees clockwise the picture is turned by to be shown: 0, 90, 180 or 270.
    pub rotation: u16,
    /// The width of a pixel of the main video in ten-thousandths of its height, before any turn;
    /// `None` when its pixels are square or nothing says.
    pub pixel_aspect: Option<u32>,
    /// Fonts attached to a Matroska file.
    pub attachments: usize,
    /// The file says its picture is a sphere.
    pub spherical: bool,
    /// Of an original of a 360° camera that is understood.
    pub camera: Option<Camera>,
    /// Bits a second of the main video; `None` when nothing says and the duration is a guess.
    pub bitrate: Option<u64>,
    /// How long the main video plays, which may be less than its file; `None` when nothing says.
    pub picture_duration: Option<Duration>,
    /// The brightest the screen of an HDR video was mastered for, in nits, as libmpv says it, which
    /// says 10000 of one that says nothing.
    pub peak_nits: Option<u32>,
    /// Videos beside the main one, pictures aside.
    pub other_videos: usize,
    /// Of the file's name, in lower case, without the dot.
    pub extension: String,
    /// Of the main video, as mpv names it (`yuv420p10`); `None` when nothing says.
    pub pixel_format: Option<String>,
    pub colour: Colour,
    /// No picture was decoded in time, so what only a picture says is not known, the colours above
    /// all.
    pub unseen: bool,
    /// The pictures a second there are, where the header claims more than any encoder takes: of the whole
    /// file when it says how many it has, else counted where it begins. Matroska only.
    pub counted_fps: Option<u32>,
    /// The main video is see-through, or may be.
    pub alpha: bool,
    /// Of MP4 and MOV; other containers' are not known.
    pub data: DataTracks,
    /// The stream numbers of the videos and sound tracks of which the file holds more than it shows, as
    /// a clip cut on a phone does, of one part each. MP4 and MOV only, with or without a picture.
    pub cut: Vec<i64>,
    /// Of those shown in several parts, and of those that do not say clearly what is shown.
    pub in_parts: Vec<i64>,
    /// The pictures of the file beside [`MediaFacts::cover`].
    pub more_pictures: Vec<Cover>,
    /// The stream numbers of the subtitles marked as forced.
    pub forced_subtitles: Vec<i64>,
}

impl VideoFacts {
    /// Whether a copy of `stream` into `format` would bring back what the file does not show. Only the
    /// likes of MP4 say which part of a track is shown; of a track of several no copy is right, as it
    /// repeats before each part what a decoder needs there.
    pub(super) fn copy_shows_more(&self, stream: i64, format: Format) -> bool {
        let says = matches!(
            format,
            Format::Mp4 | Format::Mov | Format::M4a | Format::Alac
        );
        self.in_parts.contains(&stream) || !says && self.cut.contains(&stream)
    }
}

pub use camera::{Camera, Lenses, Lie};
pub use data::DataTracks;

/// How the main video says its colours, by the names of `ffmpeg`, with what a player takes from
/// its size where the file says nothing. `None` when no decoder says, or for a name not known here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Colour {
    /// `tv` for the limited range, `pc` for the full one.
    pub range: Option<&'static str>,
    pub matrix: Option<&'static str>,
    pub primaries: Option<&'static str>,
    pub transfer: Option<&'static str>,
    /// Red, green and blue, which have no matrix until they are converted.
    pub rgb: bool,
    /// The scaler cannot carry this matrix, so the pixels reach the encoder as they are.
    pub unscaled: bool,
}

/// [`Colour`] from the names of mpv's `video-params`, by those `setparams` takes. The curves and
/// gamuts of cameras, which only newer builds name, have none here: the frames keep what they say.
fn colour(levels: &str, matrix: &str, primaries: &str, gamma: &str) -> Colour {
    let primaries = match primaries {
        "bt.601-525" => Some("smpte170m"),
        "bt.601-625" => Some("bt470bg"),
        "bt.709" => Some("bt709"),
        "bt.2020" => Some("bt2020"),
        "bt.470m" => Some("bt470m"),
        "cie1931" => Some("smpte428"),
        "ebu3213" => Some("ebu3213"),
        "dci-p3" => Some("smpte431"),
        "display-p3" => Some("smpte432"),
        "film-c" => Some("film"),
        _ => None,
    };
    let matrix_name = match matrix {
        "bt.601" => Some("smpte170m"),
        "bt.709" => Some("bt709"),
        "smpte-240m" => Some("smpte240m"),
        "bt.2020-ncl" => Some("bt2020nc"),
        "bt.2020-cl" => Some("bt2020c"),
        "bt.2100-pq" | "bt.2100-hlg" => Some("ictcp"),
        "ycgco" => Some("ycgco"),
        _ => None,
    };
    Colour {
        range: match levels {
            "limited" => Some("tv"),
            "full" => Some("pc"),
            _ => None,
        },
        matrix: matrix_name,
        primaries,
        transfer: match gamma {
            // One curve on the screen for the transfers of SD and HD, told apart by the primaries.
            "bt.1886" if matches!(primaries, Some("smpte170m" | "bt470bg")) => Some("smpte170m"),
            "bt.1886" => Some("bt709"),
            "srgb" => Some("iec61966-2-1"),
            "linear" => Some("linear"),
            // By the names of the systems that have those curves.
            "gamma2.2" => Some("bt470m"),
            "gamma2.8" => Some("bt470bg"),
            "st428" => Some("smpte428"),
            "pq" => Some("smpte2084"),
            "hlg" => Some("arib-std-b67"),
            _ => None,
        },
        rgb: matrix == "rgb",
        unscaled: matches!(matrix_name, Some("bt2020c" | "ictcp" | "ycgco")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DolbyVision {
    pub profile: u8,
    /// A player that does not know Dolby Vision shows the right colours.
    pub has_base: bool,
    /// Those colours are not HDR.
    pub sdr_base: bool,
    /// What the record of the file says of them: 1 and 6 HDR10, 2 normal colours, 4 HLG.
    pub compatibility: Option<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    /// Seconds from the start of the file.
    pub start: f64,
    pub title: Option<String>,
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
    /// Bits per sample worth writing: 24 for lossless sound that is wider than 16, or may be, else 16.
    pub depth: u8,
    pub language: Option<String>,
    pub title: Option<String>,
    /// Bits a second, when the header says.
    pub bitrate: Option<u64>,
    /// How long after the file the track starts, when that is late enough to matter. The reader
    /// leaves it zero: only `ffmpeg` says it.
    pub delay: Duration,
    /// The samples take more than 24 bits. Left false by the reader, as `delay` is.
    pub over_24_bits: bool,
}

/// The picture attached to a sound file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cover {
    /// What `-map` takes it out of the file with; `None` when `ffmpeg` does not see it.
    pub stream: Option<String>,
    pub codec: String,
    /// About how large it is, where that can be told without reading it: from an ID3 tag.
    pub bytes: Option<u64>,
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
        let mut facts = self.load(target, metadata.len(), cancel, limit)?;
        file_facts(&mut facts, &absolute, cancel);
        Ok(facts)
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
            limit,
            started: false,
            ended: false,
            settled: false,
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
    /// Longest wait for each thing mpv is to come to.
    limit: Duration,
    started: bool,
    ended: bool,
    /// Every selected track has given its first frame, or has come to its end without one.
    settled: bool,
}

impl Load<'_> {
    /// The next event, noting what it says of the file.
    fn wait(&mut self, timeout: Duration) -> MpvEvent {
        let event = self.mpv.wait_event(timeout);
        match event {
            MpvEvent::StartFile => self.started = true,
            MpvEvent::EndFile { .. } => self.ended = true,
            MpvEvent::PlaybackRestart => self.settled = true,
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
        // The one `CastMedia` takes: a video of one picture too, which mpv lists as an image.
        let picture = tracks
            .iter()
            .find(|t| text(t, "type") == Some("video") && !flag(t, "albumart"));
        // Read before any wait for a decoder, during which the file may end.
        let tags = self
            .mpv
            .get_property_node("metadata")
            .map_or_else(|_| Vec::new(), |metadata| usual_tags(&metadata));
        let duration = self.mpv.get_property_f64("duration").ok();
        let chapters = self
            .mpv
            .get_property_node("chapter-list")
            .map_or_else(|_| Vec::new(), |list| chapters(&list));
        // The transfer curve, and often the pixel format, show only on a decoded frame, and whether
        // that is interlaced only once it is shown.
        // Nothing is asked of the sound beside it, which may start very late.
        if picture.is_some() {
            self.mpv.set_property_string("aid", "no").map_err(tool)?;
        }
        let shown = picture.is_none() || self.wait_until(|load| load.has_said_all("vid"))?;
        let gamma = match picture {
            Some(_) => self.mpv.get_property_string("video-params/gamma").ok(),
            None => None,
        };
        let unseen = !shown && gamma.is_none();
        let decoded_format = self
            .mpv
            .get_property_string("video-params/pixelformat")
            .ok();
        let pixel_format = decoded_format
            .as_deref()
            .or_else(|| picture.and_then(|t| text(t, "format-name")));
        let mut media =
            CastMedia::from_mpv(&format, duration, &list, pixel_format, gamma.as_deref());
        // Casting takes Sony Wave64 for WAV; converting it to WAV is real work.
        if format == "w64" {
            media.container = Container::Other(format);
        }
        let mut pictures = pictures(tracks);
        let cover = (!pictures.is_empty()).then(|| pictures.remove(0));
        if media.video.is_none() && media.audio.is_empty() {
            return Err(not_media());
        }
        let alone = media.video.is_none() && media.audio.len() == 1;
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
                depth: self.depth(track, alone)?,
                language: text(track, "lang").map(str::to_string),
                title: text(track, "title").map(str::to_string),
                bitrate: bitrate(track),
                delay: Duration::ZERO,
                over_24_bits: false,
            });
        }
        let mut video_facts = self.video_facts(tracks, &media, &audio, bytes);
        if media.video.is_some() {
            video_facts.more_pictures = pictures;
            video_facts.unseen = unseen;
        }
        video_facts.pixel_format = pixel_format
            .filter(|_| media.video.is_some())
            .map(str::to_string);
        if media.video.is_some() {
            let param = |name: &str| {
                self.mpv
                    .get_property_string(&format!("video-params/{name}"))
                    .unwrap_or_default()
            };
            video_facts.alpha = pixel_format.is_some_and(has_alpha);
            // Some headers say no size, as those of H.263 in MP4. Casting is told what the header says.
            if let Some(picture) = &mut media.video
                && (picture.width == 0 || picture.height == 0)
            {
                let side = |name| param(name).parse().unwrap_or(0);
                (picture.width, picture.height) = (side("w"), side("h"));
            }
            // What the track says, else what the decoded picture does.
            let par = picture
                .and_then(|t| t.get("demux-par"))
                .and_then(MpvNode::as_f64);
            video_facts.pixel_aspect = pixel_aspect(par.or_else(|| param("par").parse().ok()));
            video_facts.peak_nits = param("max-luma")
                .parse::<f64>()
                .ok()
                .map(|nits| nits.round() as u32);
            video_facts.colour = colour(
                &param("colorlevels"),
                &param("colormatrix"),
                &param("primaries"),
                gamma.as_deref().unwrap_or_default(),
            );
        }
        // Only a decoder that has started says the profile, so the tracks are asked about again.
        let decoded = self.mpv.get_property_node("track-list").map_err(tool)?;
        let videos = decoded
            .as_array()
            .unwrap_or_default()
            .iter()
            .filter(|t| text(t, "type") == Some("video") && !flag(t, "albumart"))
            .enumerate()
            // The main one is kept even when it is a single picture.
            .filter(|(i, t)| *i == 0 || !flag(t, "image"))
            .map(|(_, t)| track_facts(t))
            .collect();
        let subtitles = tracks
            .iter()
            .filter(|t| text(t, "type") == Some("sub"))
            .map(track_facts)
            .collect();
        Ok(MediaFacts {
            videos,
            subtitles,
            media,
            audio,
            cover,
            tags,
            tags_cut: false,
            chapters,
            bytes,
            video_facts,
        })
    }

    /// What only the main video of `media` says; read after its wait for a decoder.
    fn video_facts(
        &mut self,
        tracks: &[MpvNode],
        media: &CastMedia,
        audio: &[AudioFacts],
        bytes: u64,
    ) -> VideoFacts {
        if media.video.is_none() {
            return VideoFacts::default();
        }
        let videos = || {
            tracks
                .iter()
                .filter(|t| text(t, "type") == Some("video") && !flag(t, "albumart"))
        };
        let Some(main) = videos().next() else {
            return VideoFacts::default();
        };
        let number = |key: &str| main.get(key).and_then(MpvNode::as_i64);
        let dolby_vision = number("dolby-vision-profile")
            .and_then(|profile| u8::try_from(profile).ok())
            .map(|profile| DolbyVision {
                profile,
                // Until the record of the file is read: profile 10 has a base only in some of its
                // kinds, which mpv does not tell apart.
                has_base: !matches!(profile, 5 | 10),
                sdr_base: false,
                compatibility: None,
            });
        VideoFacts {
            dolby_vision,
            interlaced: self
                .mpv
                .get_property_string("video-frame-info/interlaced")
                .is_ok_and(|value| value == "yes"),
            rotation: number("demux-rotation").map_or(0, |d| d.rem_euclid(360) as u16),
            bitrate: bitrate(main).or_else(|| bitrate_left(media, audio, bytes)),
            picture_duration: picture_duration(main, &media.container),
            counted_fps: claims_too_many(media.video.as_ref().and_then(|video| video.fps))
                .then(|| whole_pace(main, media, bytes))
                .flatten(),
            // Read with the colours, after this.
            peak_nits: None,
            other_videos: videos().skip(1).filter(|t| !flag(t, "image")).count(),
            forced_subtitles: tracks
                .iter()
                .filter(|t| text(t, "type") == Some("sub") && flag(t, "forced"))
                .filter_map(|t| t.get("ff-index").and_then(MpvNode::as_i64))
                .collect(),
            ..VideoFacts::default()
        }
    }

    /// The depth of `track`, which is `alone` in a song or not. What is not known is 24: `ffmpeg`,
    /// which is asked about a file of more than that, tells the samples of 16 bits.
    fn depth(&mut self, track: &MpvNode, alone: bool) -> Result<u8, Failure> {
        let codec = text(track, "codec").unwrap_or_default();
        let named = ["pcm_s16", "pcm_u16", "pcm_s8", "pcm_u8"];
        if !lossless(track) || named.iter().any(|name| codec.starts_with(name)) {
            return Ok(16);
        }
        let mut format = text(track, "format-name").map(str::to_string);
        // Of ALAC among others only the decoder says it.
        if format.is_none() && alone {
            let said = |load: &Self| load.mpv.get_property_string(SAMPLE_FORMAT).ok();
            // The property is observed, so its arrival is an event too.
            self.wait_until(|load| said(load).is_some() || load.has_said_all("aid"))?;
            // Whatever ended the wait, the value is asked for after it.
            format = said(self);
        }
        let narrow = format.is_some_and(|f| matches!(f.as_str(), "u8" | "u8p" | "s16" | "s16p"));
        Ok(if narrow { 16 } else { 24 })
    }

    /// Waits until `done`; `false` when that does not come in time.
    fn wait_until(&mut self, done: impl Fn(&Self) -> bool) -> Result<bool, Failure> {
        let deadline = Instant::now() + self.limit;
        while !done(self) {
            self.check_cancel()?;
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            self.wait(left.min(POLL));
        }
        Ok(true)
    }

    /// Whether nothing more is to come of the track that `selection` chooses: mpv has started with
    /// it, has left it out as one it cannot decode, or has closed the file, which `keep-open` does
    /// not let its end do.
    fn has_said_all(&self, selection: &str) -> bool {
        self.settled
            || self.ended
            || self
                .mpv
                .get_property_string(selection)
                .is_ok_and(|track| track == "no")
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

fn track_facts(track: &MpvNode) -> TrackFacts {
    let number = |key: &str| track.get(key).and_then(MpvNode::as_i64).unwrap_or(0);
    let side = |key| u32::try_from(number(key)).unwrap_or(0);
    let (mut width, mut height) = (side("demux-w"), side("demux-h"));
    if number("demux-rotation").rem_euclid(180) == 90 {
        (width, height) = (height, width);
    }
    TrackFacts {
        codec: text(track, "codec").unwrap_or_default().to_string(),
        profile: text(track, "codec-profile").map(str::to_string),
        language: text(track, "lang").map(str::to_string),
        title: text(track, "title").map(str::to_string),
        default: flag(track, "default"),
        forced: flag(track, "forced"),
        width,
        height,
        fps: track
            .get("demux-fps")
            .and_then(MpvNode::as_f64)
            .filter(|&fps| fps > 0.0),
    }
}

/// See [`VideoFacts::pixel_aspect`].
fn pixel_aspect(par: Option<f64>) -> Option<u32> {
    let par = par.filter(|par| par.is_finite() && *par > 0.0)?;
    // A cast from `f64` stops at the largest number instead of wrapping.
    Some((par * 10_000.0).round() as u32).filter(|&par| par != 0 && par != 10_000)
}

/// What the name of the file and its container say beyond what mpv does.
fn file_facts(facts: &mut MediaFacts, path: &Path, cancel: &AtomicBool) {
    let video = &mut facts.video_facts;
    video.extension = lower_extension(path).unwrap_or_default();
    if facts.media.container == Container::Mp4
        && let Ok(mut file) = fs::File::open(path)
    {
        let hidden = edits::hidden(&mut file, facts.bytes);
        video.cut = hidden.cut;
        video.in_parts = hidden.in_parts;
    }
    let matroska = matches!(facts.media.container, Container::Matroska | Container::WebM);
    if matroska
        && facts.audio.iter().any(|track| track.codec_name.is_empty())
        && let Ok(mut file) = fs::File::open(path)
    {
        let names = matroska::sounds(&mut file, facts.bytes);
        // One that mpv does not list would move the names.
        if names.len() == facts.audio.len() {
            for (track, name) in facts.audio.iter_mut().zip(names) {
                if track.codec_name.is_empty() {
                    track.codec_name = name;
                }
            }
        }
    }
    let tagged = match &facts.media.container {
        Container::Mp3 => true,
        Container::Other(name) => name == "aiff",
        _ => false,
    };
    if tagged {
        add_id3(facts, id3::scan(path));
    }
    let video = &mut facts.video_facts;
    let Some(picture) = &facts.media.video else {
        return;
    };
    video.spherical = projection::detect(path).is_some();
    video.camera = camera::camera(path, &facts.media, &facts.audio, facts.bytes);
    if let Some(found) = &mut video.dolby_vision
        && let Some(base) = fs::File::open(path)
            .ok()
            .and_then(|mut file| dolby::compatibility(&mut file, facts.bytes))
    {
        found.has_base = base != 0;
        found.sdr_base = base == 2;
        found.compatibility = Some(base);
    }
    if facts.media.container == Container::Mp4
        && let Ok(mut file) = fs::File::open(path)
    {
        video.data = data::tracks(&mut file, facts.bytes);
    }
    if matroska && let Ok(mut file) = fs::File::open(path) {
        // The decoder reads the picture without it.
        video.alpha |= matroska::alpha(&mut file, facts.bytes);
        if claims_too_many(picture.fps) && video.counted_fps.is_none() {
            let deadline = Instant::now() + PACE_LIMIT;
            video.counted_fps = matroska::pace(&mut file, facts.bytes, || {
                cancel.load(Ordering::SeqCst) || Instant::now() >= deadline
            });
        }
    }
    if facts.media.container == Container::Matroska {
        video.attachments = fs::File::open(path)
            .map_or(0, |mut file| matroska::attachments(&mut file, facts.bytes));
    }
}

/// Whether a pixel format of mpv holds how much is seen through each pixel.
fn has_alpha(pixels: &str) -> bool {
    [
        "yuva", "gbrap", "rgba", "bgra", "argb", "abgr", "ya", "ayuv", "vuya",
    ]
    .iter()
    .any(|start| pixels.starts_with(start))
}

/// How long the picture of `track` plays: what MP4 and its like say of each track, or the tag that
/// Matroska files carry for it (`00:01:02.500000000`).
fn picture_duration(track: &MpvNode, container: &Container) -> Option<Duration> {
    let tagged = || {
        let matroska = matches!(container, Container::Matroska | Container::WebM);
        let tag = track
            .get("metadata")
            .filter(|_| matroska)
            .and_then(|tags| text(tags, "DURATION"))?;
        tag.split(':').try_fold(0.0, |sum, part| {
            Some(sum * 60.0 + part.parse::<f64>().ok()?)
        })
    };
    track
        .get("demux-duration")
        .and_then(MpvNode::as_f64)
        .or_else(tagged)
        .filter(|&seconds| seconds > 0.0)
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
}

/// Whether the header claims more pictures a second than are taken for true.
fn claims_too_many(fps: Option<f64>) -> bool {
    fps.is_some_and(|fps| fps > MOST_FPS)
}

/// The pictures a second of `track` on average, from how many there are in all by the statistics that
/// `mkvmerge` leaves in a Matroska file. `ffmpeg` hands them on when it cuts a part out of one: those
/// that speak of more bytes than the file has are of another.
fn whole_pace(track: &MpvNode, media: &CastMedia, bytes: u64) -> Option<u32> {
    let tags = track.get("metadata")?;
    let number = |name| text(tags, name)?.parse::<u64>().ok();
    let pictures = number("NUMBER_OF_FRAMES").filter(|&n| n > 0)?;
    number("NUMBER_OF_BYTES").filter(|&held| held <= bytes)?;
    let seconds = picture_duration(track, &media.container)
        .map(|length| length.as_secs_f64())
        .or(media.duration)
        .filter(|&seconds| seconds > 0.0)?;
    // A cast from `f64` stops at the largest number instead of wrapping.
    Some(((pictures as f64 / seconds).round() as u32).max(1))
}

fn bitrate(track: &MpvNode) -> Option<u64> {
    track
        .get("demux-bitrate")
        .and_then(MpvNode::as_i64)
        .and_then(|rate| u64::try_from(rate).ok())
        .filter(|&rate| rate > 0)
}

/// The bitrate of the video from the size of the file less its sound. A sound track that says no
/// bitrate counts for 64 kbit/s a channel, a low figure: the video then comes out a little high.
fn bitrate_left(media: &CastMedia, audio: &[AudioFacts], bytes: u64) -> Option<u64> {
    // These say how long they are, if at all, by a guess.
    if matches!(
        media.container,
        Container::Mpeg | Container::Mp3 | Container::Aac | Container::Other(_)
    ) {
        return None;
    }
    let seconds = media.duration?;
    let sound: u64 = audio
        .iter()
        .zip(&media.audio)
        .map(|(track, stream)| track.bitrate.unwrap_or(64_000 * u64::from(stream.channels)))
        .sum();
    // A cast from `f64` stops at the largest number instead of wrapping.
    ((bytes as f64 * 8.0 / seconds) as u64)
        .checked_sub(sound)
        .filter(|&rate| rate > 0)
}

/// The pictures of `tracks`, first the one that serves as the cover: one `ffmpeg` sees, then the
/// one [`rank`] prefers.
fn pictures(tracks: &[MpvNode]) -> Vec<Cover> {
    // mpv numbers no attachment, so those are counted as `ffmpeg` does.
    let mut attached = 0;
    let pictures = tracks.iter().filter(|t| flag(t, "albumart")).map(|track| {
        let codec = text(track, "codec").unwrap_or_default();
        let stream = match track.get("ff-index").and_then(MpvNode::as_i64) {
            Some(index) => Some(format!("0:{index}")),
            None if ATTACHED.contains(&codec) => {
                attached += 1;
                // Optional, so that a picture it does not find after all fails no file.
                Some(format!("0:disp:attached_pic:{}?", attached - 1))
            }
            None => None,
        };
        (
            rank(track),
            Cover {
                stream,
                codec: codec.to_string(),
                bytes: None,
            },
        )
    });
    let mut pictures: Vec<_> = pictures.collect();
    // A stable sort: of two alike the first of the file.
    pictures.sort_by_key(|(rank, cover)| (cover.stream.is_none(), *rank));
    pictures.into_iter().map(|(_, cover)| cover).collect()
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

/// The chapters of the list mpv gives.
fn chapters(list: &MpvNode) -> Vec<Chapter> {
    list.as_array()
        .unwrap_or_default()
        .iter()
        .map(|chapter| Chapter {
            start: chapter.get("time").and_then(MpvNode::as_f64).unwrap_or(0.0),
            title: text(chapter, "title").map(str::to_string),
        })
        .collect()
}

/// Puts into `facts` what its ID3 tag holds and `ffmpeg` does not give.
fn add_id3(facts: &mut MediaFacts, id3: id3::Id3) {
    for (tag, values) in id3.several {
        // Under its usual name, as `ffmpeg` calls the frames; it gives the first value.
        let given = facts
            .tags
            .iter_mut()
            .find(|(name, value)| name.eq_ignore_ascii_case(tag) && values.first() == Some(value));
        match given {
            Some((_, value)) => *value = values.join(";"),
            // A genre given by its number, or a date made of two frames.
            None => facts.tags_cut = true,
        }
    }
    if let Some(cover) = &mut facts.cover {
        cover.bytes = id3.picture;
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
            let value = value.as_str().filter(|value| !value.is_empty())?;
            usual_tag(name).map(|_| (name.clone(), value.to_string()))
        })
        .collect()
}

/// Which of [`USUAL_TAGS`] `name` is, in any case. Another name of one counts, as does a comment
/// or lyrics kept by language, with or without a description, as ID3 keeps them; what iTunes
/// keeps in comments for itself does not.
pub(super) fn usual_tag(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    let known = |name: &str| USUAL_TAGS.into_iter().find(|&tag| tag == name);
    match name.as_str() {
        "unsyncedlyrics" => return known("lyrics"),
        "year" => return known("date"),
        "album artist" => return known("album_artist"),
        _ => {}
    }
    if let Some(tag) = known(&name) {
        return Some(tag);
    }
    let (tag, rest) = name.split_once('-')?;
    let (description, language) = rest.rsplit_once('-').unwrap_or(("", rest));
    let by_language = matches!(tag, "comment" | "lyrics")
        && language.len() == 3
        && language.bytes().all(|b| b.is_ascii_alphabetic())
        && !description.starts_with("itun");
    known(tag).filter(|_| by_language)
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
    mpv.observe(SAMPLE_FORMAT, MpvFormat::String, 0)
        .map_err(tool)?;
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
        "dts" => text(track, "codec-profile").is_some_and(|p| p.contains("MA")),
        codec => is_lossless(codec),
    }
}

/// Whether nothing is lost by the sound codec that `ffmpeg` calls `codec`; DTS may have both kinds.
pub(super) fn is_lossless(codec: &str) -> bool {
    match codec {
        "flac" | "alac" | "ape" | "wavpack" | "tta" | "tak" | "truehd" | "mlp" | "wmalossless"
        | "shorten" | "mp4als" | "ralf" => true,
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
