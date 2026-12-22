//! The single error type of the crate.

use thiserror::Error;

/// Result alias used across the crate.
pub type Result<T> = std::result::Result<T, CoreError>;

/// Every failure the core can report. Plain data only, so it can cross an FFI boundary later.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    /// The libmpv DLL or one of its symbols could not be loaded.
    #[error("cannot load libmpv: {0}")]
    LibraryLoad(String),
    /// libmpv returned a negative error code.
    #[error("mpv error {code}: {message}")]
    Mpv { code: i32, message: String },
    /// File system problem.
    #[error("i/o error: {0}")]
    Io(String),
    /// Settings or resume data could not be read or written.
    #[error("settings error: {0}")]
    Settings(String),
    /// A caller supplied a value that cannot be used.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    /// The feature does not work with this libmpv build.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// An open request was refused before the engine touched the playing file (not a file, nothing
    /// playable in the selection, or the engine rejected the load): the file that was playing is
    /// still loaded and still plays, so the shell keeps its media state and only reports the failure.
    #[error("cannot open: {0}")]
    OpenRefused(String),
    /// An unsupported camera RAW format was opened; the playing file stays untouched and the shell
    /// shows a maker-specific export notice.
    #[error("unsupported RAW format ({maker})")]
    UnsupportedRaw { maker: String },
    /// A 3D model needs something the loaders do not have yet (`feature` names it in English, for
    /// example "Draco compression" or "point clouds"); the file that was open stays open, and the shell
    /// shows a notice that names the feature.
    #[error("unsupported 3D model feature: {feature}")]
    UnsupportedModel { feature: String },
    /// A 3D model file is damaged, not what its format says, or holds no triangles; the file that was
    /// open stays open. The text says where, in English.
    #[error("invalid 3D model: {0}")]
    InvalidModel(String),
    /// The request was superseded by a newer one.
    #[error("request cancelled")]
    Cancelled,
    /// The player or generator was already shut down.
    #[error("already shut down")]
    Shutdown,
}

impl CoreError {
    /// Whether this is an open request that was refused while the previous media stayed loaded.
    pub fn is_open_refused(&self) -> bool {
        matches!(
            self,
            CoreError::OpenRefused(_)
                | CoreError::UnsupportedRaw { .. }
                | CoreError::UnsupportedModel { .. }
                | CoreError::InvalidModel(_)
        )
    }

    /// Camera maker name when the open failed because the file is an unsupported camera RAW format.
    pub fn unsupported_raw_maker(&self) -> Option<&str> {
        match self {
            CoreError::UnsupportedRaw { maker } => Some(maker),
            _ => None,
        }
    }

    /// The feature a 3D model needs that is not supported (for example "Draco compression"), when the open
    /// failed for that reason.
    pub fn unsupported_model_feature(&self) -> Option<&str> {
        match self {
            CoreError::UnsupportedModel { feature } => Some(feature),
            _ => None,
        }
    }
}

impl From<crate::model3d::ModelError> for CoreError {
    fn from(e: crate::model3d::ModelError) -> Self {
        use crate::model3d::ModelError;
        match e {
            ModelError::Io(e) => CoreError::OpenRefused(format!("cannot read the model: {e}")),
            ModelError::Unsupported(feature) => CoreError::UnsupportedModel { feature },
            ModelError::Malformed(message) => CoreError::InvalidModel(message),
            ModelError::Empty => CoreError::InvalidModel("the model has no geometry".into()),
        }
    }
}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        CoreError::Io(e.to_string())
    }
}
