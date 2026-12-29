//! Why a file was not converted.

use std::io;

use super::Format;

/// Why a file that was to be converted was not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The file is one that is never converted.
    Refused(Refusal),
    /// A file or a folder is not there.
    Missing,
    DiskFull,
    CannotWrite,
    /// The work stopped advancing and was ended.
    Stalled,
    /// What the converting program or the system said.
    Tool(String),
    Cancelled,
}

/// Why a file is never converted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The colours are said in a way no encoder here can be given the pixels in.
    Colours,
    NotMedia,
    NoSound,
    /// A GIF is of the picture, and the file holds none.
    NoVideo,
    Protected,
    Network,
    Unreadable(String),
    /// A kind of picture that is never converted, whatever it holds (`convert_cannot_photo`).
    Unsupported(String),
    /// A side or the number of pixels is beyond what the format holds (`convert_too_large`).
    TooLarge,
    NotOffered(Format),
    /// The format needs a video encoder of the graphics card or the system, and there is none.
    NeedsHardware,
    /// The computer has too little memory to encode a picture of this size.
    NoMemory,
    /// The format cannot keep HDR here, and HDR is never turned into normal colours.
    Hdr,
    /// Dolby Vision with no base of normal colours: it can only be copied.
    DolbyVisionOnly,
    /// An original of a 360° camera that is not converted.
    Camera360,
    /// Of a camera that writes a file for each lens, the other file is not there.
    MissingLens,
    /// A GIF is made of a video of a minute at most, and this one is longer or does not say.
    TooLongForGif,
    /// The new file would be larger than its format can say.
    TooLong,
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        use io::ErrorKind::*;
        match error.kind() {
            NotFound => Failure::Missing,
            PermissionDenied | ReadOnlyFilesystem => Failure::CannotWrite,
            StorageFull | QuotaExceeded => Failure::DiskFull,
            _ => Failure::Tool(error.to_string()),
        }
    }
}
