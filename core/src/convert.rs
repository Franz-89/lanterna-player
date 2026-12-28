//! Converting files from one format to another, many at once.

use crate::media::formats::{KindFormats, kind_of_path, openable};
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::cast::media::Container;
use crate::common::process::run_capture;
use crate::media::encoders::{EncoderCaps, parse_encoder_list};
use video::memory::Room;

mod audio;
mod batch;
mod cover;
mod failure;
mod format;
mod lanes;
mod output;
mod picture;
mod plan;
mod read;
mod session;
mod size;
mod start;
mod video;

pub use batch::{Batch, Event, Progress, Summary, Tools};
pub use failure::*;
pub use format::*;
pub use lanes::Limits;
pub use plan::{Lane, Loss};
use plan::{Plan, plan_media};
pub use read::{
    AudioFacts, Chapter, Cover, DolbyVision, MediaFacts, Reader, TrackFacts, VideoFacts,
};
pub use session::{
    Added, Group, Notice, Phase, Saved, Session, Start, View, Warning, folder_files, is_hidden,
};
pub use size::Size;

#[cfg(test)]
mod tests;

// The helpers of the integration tests, loaded once for the unit tests that need the real libmpv.
#[cfg(test)]
#[path = "../tests/common/mpv.rs"]
pub(crate) mod libmpv;
#[cfg(test)]
#[path = "../tests/common/paths.rs"]
pub(crate) mod paths;

/// Longest `ffmpeg` may take to list what it can do.
const LIST_TIMEOUT: Duration = Duration::from_secs(10);

/// Where the converted files are written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    /// Each file next to its original.
    Beside,
    Folder(PathBuf),
}

/// What this build can write, and what the computer has for it when it is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    encoders: HashSet<String>,
    muxers: HashSet<String>,
    /// The codecs of sound and pictures it reads, by the names of codecs and of decoders. Empty when that is
    /// not known.
    decoders: HashSet<String>,
    room: Room,
}

impl Capabilities {
    /// Asks `ffmpeg` for its encoders, decoders and muxers, all at once. It waits for the program, so it is not
    /// for the interface thread. A list that cannot be read is empty, and no format needing it is offered.
    pub fn probe(ffmpeg: &Path) -> Capabilities {
        let list = |option: &str| {
            let args = ["-hide_banner", option].map(OsString::from);
            match run_capture(ffmpeg, &args, LIST_TIMEOUT) {
                Ok(out) => String::from_utf8_lossy(&out).into_owned(),
                Err(e) => {
                    log::warn!("convert: cannot run ffmpeg {option}: {e}");
                    String::new()
                }
            }
        };
        let (encoders, muxers, decoders) = thread::scope(|scope| {
            let muxers = scope.spawn(|| list("-muxers"));
            let decoders = scope.spawn(|| list("-decoders"));
            let encoders = list("-encoders");
            (
                encoders,
                muxers.join().unwrap_or_default(),
                decoders.join().unwrap_or_default(),
            )
        });
        Capabilities {
            decoders: parse_decoder_list(&decoders),
            room: Room::now(),
            ..Capabilities::from_lists(&encoders, &muxers)
        }
    }

    fn from_lists(encoders: &str, muxers: &str) -> Capabilities {
        Capabilities {
            encoders: parse_encoder_list(encoders),
            muxers: parse_muxer_list(muxers),
            decoders: HashSet::new(),
            room: Room::default(),
        }
    }

    /// The same, with the memory that is free now.
    fn with_room_now(&self) -> Capabilities {
        Capabilities {
            room: Room::now(),
            ..self.clone()
        }
    }

    /// Whether this build has the encoder `name`.
    pub(crate) fn has_encoder(&self, name: &str) -> bool {
        self.encoders.contains(name)
    }

    /// Whether the sound track `track` of `facts` can be read.
    fn reads(&self, facts: &MediaFacts, track: &AudioFacts) -> bool {
        // Of Matroska a codec with no name is one that its own name does not tell.
        let matroska = matches!(facts.media.container, Container::Matroska | Container::WebM);
        self.decodes(&track.codec_name) || matroska && track.codec_name.is_empty()
    }

    /// Whether `codec`, by the name of the codec or of its decoder, can be read.
    fn decodes(&self, codec: &str) -> bool {
        self.decoders.is_empty() || self.decoders.contains(codec)
    }

    /// The formats offered for files of `kind`: only what works today.
    pub fn formats(&self, kind: Kind) -> Vec<Format> {
        match kind {
            Kind::Audio | Kind::Video => Format::all_for(kind)
                .iter()
                .copied()
                .filter(|&format| self.writes(format))
                .collect(),
            // Core writes them; `ffmpeg`, which AVIF uses when it can, only has to be there, as
            // for every batch.
            Kind::Picture if self.encoders.is_empty() => Vec::new(),
            Kind::Picture => Format::all_for(kind).to_vec(),
        }
    }

    /// Whether `format` of sound can be written: the converter knows how, and the build has what it takes.
    fn writes(&self, format: Format) -> bool {
        needs(format).is_some() && self.lacks(format).is_empty()
    }

    /// The encoders and the muxer that writing a sound or a video as `format` takes and that
    /// this build does not have.
    pub fn lacks(&self, format: Format) -> Vec<&'static str> {
        let Some((encoders, muxer)) = needs(format) else {
            return Vec::new();
        };
        let mut lacking: Vec<_> = encoders
            .iter()
            .copied()
            .filter(|&name| !self.encoders.contains(name))
            .collect();
        if !self.muxers.contains(muxer) {
            lacking.push(muxer);
        }
        lacking
    }
}

/// The encoders and the muxer of `ffmpeg` that writing a sound or a video as `format` takes;
/// `None` for the formats of pictures alone.
fn needs(format: Format) -> Option<(&'static [&'static str], &'static str)> {
    Some(match format {
        Format::Mp3 => (&["libmp3lame"], "mp3"),
        Format::M4a => (&["aac"], "ipod"),
        Format::Flac => (&["flac"], "flac"),
        Format::Alac => (&["alac"], "ipod"),
        Format::Opus => (&["libopus"], "opus"),
        Format::Ogg => (&["libvorbis"], "ogg"),
        // Both depths, which of the two depending on the source.
        Format::Wav => (&["pcm_s16le", "pcm_s24le"], "wav"),
        Format::Aiff => (&["pcm_s16be", "pcm_s24be"], "aiff"),
        // The sound that is not copied; for the picture there may be the graphics card.
        Format::Mp4 => (&["aac"], "mp4"),
        Format::Mkv => (&["aac"], "matroska"),
        Format::Mov => (&["aac"], "mov"),
        // AV1 by the processor wherever the picture is not copied.
        Format::WebM => (&["libopus", "libsvtav1"], "webm"),
        Format::Gif => (&["gif"], "gif"),
        _ => return None,
    })
}

/// The names of the decoders in the output of `ffmpeg -decoders`, with those of their codecs, which a line
/// ends with where the two differ: ` A....D dca   DCA (DTS Coherent Acoustics) (codec dts)`.
fn parse_decoder_list(text: &str) -> HashSet<String> {
    let codecs = text.lines().filter_map(|line| {
        let (_, codec) = line.trim_end().strip_suffix(')')?.rsplit_once("(codec ")?;
        Some(codec.to_string())
    });
    let mut names = parse_encoder_list(text);
    names.extend(codecs);
    names
}

/// Muxer names from the output of `ffmpeg -muxers`.
fn parse_muxer_list(text: &str) -> HashSet<String> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let flags = words.next()?;
            let mut name = words.next()?;
            // "  E  mp4    description": `E` for muxing, then `d` in a column of its own for a device.
            if name == "d" {
                name = words.next()?;
            }
            // The legend above the list reads " .E. = Muxing supported".
            (flags.chars().all(|c| "DEd".contains(c)) && flags.contains('E') && name != "=")
                .then_some(name)
        })
        .flat_map(|names| names.split(','))
        .map(str::to_string)
        .collect()
}

/// One run of `ffmpeg` as a batch makes it.
pub struct Step {
    pub lane: Lane,
    /// What stands between the input and the output; `None` where a batch does more than one run, or
    /// decides on the way, as for a video.
    pub args: Option<Vec<OsString>>,
    /// What it is given on its standard input; empty for most files.
    pub input: Vec<u8>,
}

/// The run a batch makes for `source`, a file with `facts`; `None` when a batch does not convert
/// it, and the failure of taking out a cover that goes in with the input, which a run of `ffmpeg`
/// does here. It leaves out what a batch knows of an open file and what it asks before planning:
/// the default sound track is taken, never the one heard, and nothing is known of a track that
/// starts later than its file or has samples of more than 24 bits.
pub fn ffmpeg_step(
    facts: &MediaFacts,
    choice: Choice,
    caps: &Capabilities,
    ffmpeg: &Path,
    source: &Path,
) -> Result<Option<Step>, Failure> {
    match plan_media(facts, choice, caps, &EncoderCaps::default(), None) {
        Plan::Work(work) => batch::step(ffmpeg, source, work).map(Some),
        Plan::Skip(_) | Plan::Refuse(_) => Ok(None),
    }
}

/// The files that can be converted, by kind: what a picker of files to add offers.
pub fn input_formats() -> Vec<KindFormats> {
    let converted = |formats: &KindFormats| session::converted(formats.kind);
    openable().into_iter().filter(converted).collect()
}

/// The kind of the file named `path`, or `None` when files of that name are never converted.
pub fn kind_of(path: &Path) -> Option<Kind> {
    kind_of_path(path).and_then(session::bar_kind)
}
