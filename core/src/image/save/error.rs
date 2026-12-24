//! Why a picture was not saved, in terms the apps can show.

use super::policy::Refusal;
use crate::error::CoreError;
use crate::image::rotate_file::SaveError;

/// A failed save. Nothing is left behind in every case: no partial file, and the original as it was.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    /// The picture is not one that is edited.
    #[error("the picture cannot be edited: {0}")]
    NotEditable(Refusal),
    /// The file may not be replaced by its edited picture.
    #[error("the file cannot be overwritten: {0}")]
    NotOverwritable(Refusal),
    /// The file the user chose to save to is not taken: it is the original, or its name says another
    /// format than the picture is saved in.
    #[error("the chosen file cannot be used: {0}")]
    BadTarget(Refusal),
    /// The file is not the one that was opened: someone else changed it.
    #[error("the file changed since it was opened")]
    Changed,
    /// The folder or the file cannot be written.
    #[error("the folder or the file cannot be written")]
    NotWritable,
    /// The save was cancelled.
    #[error("the save was cancelled")]
    Cancelled,
    /// The picture could not be read, edited or written.
    #[error("{0}")]
    Failed(CoreError),
}

impl From<CoreError> for EditError {
    fn from(error: CoreError) -> Self {
        match error {
            CoreError::Cancelled => Self::Cancelled,
            other => Self::Failed(other),
        }
    }
}

impl From<std::io::Error> for EditError {
    fn from(error: std::io::Error) -> Self {
        // Windows says "in use" when another program holds the file and cannot be replaced.
        const SHARING_VIOLATION: i32 = 32;
        let in_use = cfg!(windows) && error.raw_os_error() == Some(SHARING_VIOLATION);
        let denied = matches!(
            error.kind(),
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
        );
        if denied || in_use {
            Self::NotWritable
        } else {
            Self::Failed(CoreError::from(error))
        }
    }
}

impl From<SaveError> for EditError {
    fn from(error: SaveError) -> Self {
        match error {
            SaveError::Changed => Self::Changed,
            SaveError::ReadOnly => Self::NotWritable,
            SaveError::Refused(why) => Self::Failed(CoreError::Io(why.into())),
            SaveError::Io(e) => e.into(),
        }
    }
}

impl From<EditError> for CoreError {
    fn from(error: EditError) -> Self {
        match error {
            EditError::Cancelled => CoreError::Cancelled,
            EditError::Failed(e) => e,
            EditError::NotEditable(_) | EditError::NotOverwritable(_) | EditError::BadTarget(_) => {
                CoreError::Unsupported(error.to_string())
            }
            other => CoreError::Io(other.to_string()),
        }
    }
}
