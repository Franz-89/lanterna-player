//! How one file is converted, decided from what it holds and what was chosen.

use std::ffi::OsString;

use super::read::MediaFacts;
use super::{Capabilities, Choice, Format, Refusal, audio};

#[cfg(test)]
mod tests;

/// The group of workers a file runs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Only sound is planned yet.
#[cfg_attr(not(test), expect(dead_code))]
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
    /// Best guess of the size of the new file, to refuse early when there is surely no room: a disk
    /// that fills up is still handled during the run. `None` when there is nothing to guess from.
    pub bytes: Option<u64>,
    pub task: Task,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    /// The arguments of `ffmpeg` between the input and the output.
    Ffmpeg(Vec<OsString>),
}

/// Why a file needs no conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    SameFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loss {
    Cover,
    Chapters,
    /// Transparent pixels are laid over white, or are only on or off.
    Transparency,
    /// The gain map of an HDR photo.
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
}

/// The plan for a file holding `facts`. A format the build cannot write is refused.
pub fn plan_media(facts: &MediaFacts, choice: Choice, caps: &Capabilities) -> Plan {
    match choice.format {
        Format::Wav if caps.writes(choice.format) => audio::wav(facts),
        format => Plan::Refuse(Refusal::NotOffered(format)),
    }
}
