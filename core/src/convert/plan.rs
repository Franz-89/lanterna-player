//! How one file is converted, decided from what it holds and what was chosen.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;

use super::cover::Picture;
use super::read::MediaFacts;
use super::video::gif::Gif;
use super::video::{self, VideoPlan};
use super::{Capabilities, Choice, Failure, Format, Kind, Refusal, audio, picture};
use crate::image::export::{Encoders, PictureFacts};
use crate::media::encoders::EncoderCaps;

#[cfg(test)]
mod tests;

/// The group of workers a file runs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    /// Pictures and songs.
    Light,
    Copy,
    /// Video encoded by the graphics card.
    Hardware,
    /// Video encoded by the processor.
    Processor,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    Work(Work),
    Skip(Skip),
    Refuse(Refusal),
}

/// A file to convert.
#[derive(Debug, Clone, PartialEq)]
pub struct Work {
    pub lane: Lane,
    /// What the original has and the new file will not.
    pub lost: Vec<Loss>,
    /// How long it plays, when that is known. It is a guess where `bytes` is `None` for that reason,
    /// and may be wrong elsewhere too: progress must not rely on it.
    pub seconds: Option<f64>,
    /// What tells a new file that lacks some of its source; `None` where the source does not say
    /// its length well enough, and damage is not looked for.
    pub whole: Option<Whole>,
    /// Best guess of the size of the new file, to refuse early when there is surely no room: a disk
    /// that fills up is still handled during the run. `None` when there is nothing to guess from.
    pub bytes: Option<u64>,
    pub task: Task,
}

impl Plan {
    /// The plan of a video whose picture did not come in time. One that decodes the picture fails:
    /// colours that are guessed show, and those the scaler does not know stop `ffmpeg`.
    pub(super) fn of_unseen(self) -> Result<Plan, Failure> {
        let decodes = match &self {
            Plan::Work(work) => match &work.task {
                Task::Video(plan) => plan.encoded().is_some(),
                Task::Gif(_) => true,
                _ => false,
            },
            _ => false,
        };
        if decodes {
            Err(Failure::Stalled)
        } else {
            Ok(self)
        }
    }
}

/// The length of the sound of a source, to hold against what comes out of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Whole {
    pub seconds: f64,
    /// The `ffmpeg` number of the track.
    pub stream: i64,
    /// An output that ends early lacks something, whether `ffmpeg` said so or not. It is not so
    /// where the header may say more than a sound file holds.
    pub end_tells: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Task {
    /// The arguments of `ffmpeg` between the input and the output.
    Ffmpeg(Vec<OsString>),
    /// The same, where `args` also read a metadata file from the standard input, holding `tags`
    /// and, made of a picture of the source, its cover, with the chapters of `sections` after them.
    FfmpegFed {
        args: Vec<OsString>,
        tags: Vec<(String, String)>,
        sections: String,
        picture: Option<Picture>,
    },
    /// What becomes of each stream of a video.
    Video(Box<VideoPlan>),
    /// A GIF of the picture of a video.
    Gif(Gif),
    /// A picture read and written by core.
    Picture {
        choice: Choice,
        encoders: Encoders,
        /// Bytes held at the peak; `None` when the size is not known.
        memory: Option<u64>,
    },
}

/// What was read of a file, as its kind needs it.
pub(super) enum Facts {
    Media(Box<MediaFacts>),
    Picture(Arc<PictureFacts>),
}

/// The plan for a file of either sort of [`Facts`], which is what tells a GIF made of a video from
/// one made of a picture. `card` and `heard` are for [`plan_media`]; `ffmpeg` is the program `caps`
/// were asked of.
pub(super) fn plan_file(
    facts: &Facts,
    choice: Choice,
    caps: &Capabilities,
    card: &EncoderCaps,
    heard: Option<i64>,
    ffmpeg: Option<&Path>,
) -> Plan {
    match facts {
        Facts::Media(facts) => plan_media(facts, choice, caps, card, heard),
        Facts::Picture(_) if !caps.formats(Kind::Picture).contains(&choice.format) => {
            Plan::Refuse(Refusal::NotOffered(choice.format))
        }
        Facts::Picture(facts) => {
            let encoders = ffmpeg.map(|ffmpeg| Encoders::of(ffmpeg, caps));
            picture::plan_picture(facts, choice, &encoders.unwrap_or_default())
        }
    }
}

/// Why a file needs no conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    SameFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Loss {
    Cover,
    Chapters,
    /// The transparent pixels of a picture are laid over white, or are only on or off.
    Transparency,
    /// The light of HDR: the gain map of a photo, or a video brought to normal colours.
    Hdr,
    /// The clip of a motion or Live Photo.
    Clip,
    /// Only the first picture of an animation is there.
    Animation,
    Metadata,
    /// More than 8 bits for each sample become 8.
    Depth,
    /// Colours beyond the 256 of a GIF.
    Colours,
    /// There are more channels than the new file can hold.
    Channels,
    /// Some of the usual tags, such as the composer, have no place in the new file.
    Tags,
    /// Only the main one of several videos is kept.
    OtherVideos,
    /// The picture stays HDR without what Dolby Vision adds to it.
    DolbyVision,
    /// Subtitles lose their style, or the fonts they are written in.
    SubtitleStyle,
    /// Subtitles made of pictures, which the new file cannot hold.
    PictureSubtitles,
    /// Other subtitles the new file cannot hold, such as the captions of television.
    Subtitles,
    /// The new file does not say that its picture is a sphere.
    Spherical,
    /// The new file cannot say which subtitles are forced.
    Forced,
    /// Data tracks the new file cannot hold, such as the telemetry of a camera.
    Data,
    /// Sound tracks that can be neither copied nor decoded.
    SoundTracks,
    /// The picture of a video is no longer see-through.
    Alpha,
    /// Part of the source could not be read as sound or picture, or it ends early: the new file
    /// holds what could. Found only by the writing.
    Damaged,
    /// The file keeps its own size.
    Size,
}

/// The plan for a file holding `facts`. A format the build cannot write is refused. `encoders` are
/// those of the graphics card, which only a video needs. `heard` is the stream of the sound track
/// the person is hearing, when this is the file that is open.
pub fn plan_media(
    facts: &MediaFacts,
    choice: Choice,
    caps: &Capabilities,
    encoders: &EncoderCaps,
    heard: Option<i64>,
) -> Plan {
    // A GIF of a picture is not made here (see [`plan_file`]), nor one of a song.
    if choice.format.is_video() || choice.format == Format::Gif {
        video::plan_video(facts, choice, caps, encoders)
    } else if caps.writes(choice.format) {
        audio::plan(facts, choice, caps, heard)
    } else {
        Plan::Refuse(Refusal::NotOffered(choice.format))
    }
}
