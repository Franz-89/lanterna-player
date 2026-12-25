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
    NotMedia,
    NoSound,
    Protected,
    Network,
    Unreadable(String),
    /// A kind of picture that is never converted, whatever it holds (`convert_cannot_photo`).
    Unsupported(String),
    /// A side or the number of pixels is beyond what the format holds (`convert_too_large`).
    TooLarge,
    NotOffered(Format),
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
