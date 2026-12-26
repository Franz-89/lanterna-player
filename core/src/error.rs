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
    /// example "Draco" or "line models"); the file that was open stays open, and the shell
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
        self.open_failure().keeps_file()
    }

    /// Camera maker name when the open failed because the file is an unsupported camera RAW format.
    pub fn unsupported_raw_maker(&self) -> Option<&str> {
        match self {
            CoreError::UnsupportedRaw { maker } => Some(maker),
            _ => None,
        }
    }

    /// The feature a 3D model needs that is not supported (for example "Draco"), when the open
    /// failed for that reason.
    pub fn unsupported_model_feature(&self) -> Option<&str> {
        match self {
            CoreError::UnsupportedModel { feature } => Some(feature),
            _ => None,
        }
    }

    /// How a shell treats this error when it came from an open. Every variant is listed, so a new
    /// one has to say whether the file that was playing survives it.
    pub fn open_failure(&self) -> OpenFailure {
        match self {
            CoreError::OpenRefused(_) => OpenFailure::Refused,
            CoreError::UnsupportedRaw { maker } => OpenFailure::UnsupportedRaw {
                maker: maker.clone(),
            },
            CoreError::UnsupportedModel { feature } => OpenFailure::UnsupportedModel {
                feature: feature.clone(),
            },
            CoreError::InvalidModel(_) => OpenFailure::InvalidModel,
            CoreError::LibraryLoad(_)
            | CoreError::Mpv { .. }
            | CoreError::Io(_)
            | CoreError::Settings(_)
            | CoreError::InvalidArgument(_)
            | CoreError::Unsupported(_)
            | CoreError::Cancelled
            | CoreError::Shutdown => OpenFailure::Failed,
        }
    }
}

/// How a shell treats a failed open, decided from the error and never from its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenFailure {
    /// Refused before anything changed (not a file, nothing playable, load rejected): the playing
    /// file stays loaded.
    Refused,
    /// An unsupported camera RAW: a refusal with a notice that names the maker.
    UnsupportedRaw { maker: String },
    /// A 3D model needing a feature the loaders do not have: a refusal with a notice naming it.
    UnsupportedModel { feature: String },
    /// A damaged or empty 3D model: a refusal.
    InvalidModel,
    /// The core cannot promise the playing file is untouched (i/o, mpv, shutdown, ...): the shell
    /// treats the file as lost and returns to the empty state.
    Failed,
}

impl OpenFailure {
    /// Whether the file that was playing is still loaded and plays on.
    pub fn keeps_file(&self) -> bool {
        !matches!(self, OpenFailure::Failed)
    }

    /// The kind for a model the Blender worker refused: `Some(feature)` for a missing feature,
    /// `None` for a damaged or empty file.
    pub fn for_model(feature: Option<String>) -> Self {
        match feature {
            Some(feature) => OpenFailure::UnsupportedModel { feature },
            None => OpenFailure::InvalidModel,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_refused_is_a_refusal_that_keeps_the_file() {
        let failure = CoreError::OpenRefused("not a file: x".into()).open_failure();
        assert_eq!(failure, OpenFailure::Refused);
        assert!(failure.keeps_file());
    }

    #[test]
    fn unsupported_raw_carries_its_maker() {
        let failure = CoreError::UnsupportedRaw {
            maker: "RED".into(),
        }
        .open_failure();
        assert_eq!(
            failure,
            OpenFailure::UnsupportedRaw {
                maker: "RED".into()
            }
        );
        assert!(failure.keeps_file());
    }

    #[test]
    fn unsupported_model_carries_its_feature() {
        let failure = CoreError::UnsupportedModel {
            feature: "Draco".into(),
        }
        .open_failure();
        assert_eq!(
            failure,
            OpenFailure::UnsupportedModel {
                feature: "Draco".into()
            }
        );
        assert!(failure.keeps_file());
    }

    #[test]
    fn invalid_model_is_a_refusal() {
        let failure = CoreError::InvalidModel("no triangles".into()).open_failure();
        assert_eq!(failure, OpenFailure::InvalidModel);
        assert!(failure.keeps_file());
    }

    #[test]
    fn io_mpv_and_settings_errors_are_failures() {
        for error in [
            CoreError::Io("disk".into()),
            CoreError::Mpv {
                code: -1,
                message: "x".into(),
            },
            CoreError::Settings("x".into()),
        ] {
            let failure = error.open_failure();
            assert_eq!(failure, OpenFailure::Failed, "{error}");
            assert!(!failure.keeps_file());
        }
    }

    #[test]
    fn shutdown_and_cancelled_are_failures() {
        assert_eq!(CoreError::Shutdown.open_failure(), OpenFailure::Failed);
        assert_eq!(CoreError::Cancelled.open_failure(), OpenFailure::Failed);
    }

    #[test]
    fn for_model_maps_none_to_invalid_and_some_to_unsupported() {
        assert_eq!(OpenFailure::for_model(None), OpenFailure::InvalidModel);
        assert_eq!(
            OpenFailure::for_model(Some("Draco".into())),
            OpenFailure::UnsupportedModel {
                feature: "Draco".into()
            }
        );
    }

    #[test]
    fn only_the_four_refusal_errors_keep_the_file() {
        let all = [
            (CoreError::LibraryLoad("x".into()), false),
            (
                CoreError::Mpv {
                    code: -1,
                    message: "x".into(),
                },
                false,
            ),
            (CoreError::Io("x".into()), false),
            (CoreError::Settings("x".into()), false),
            (CoreError::InvalidArgument("x".into()), false),
            (CoreError::Unsupported("x".into()), false),
            (CoreError::OpenRefused("x".into()), true),
            (CoreError::UnsupportedRaw { maker: "x".into() }, true),
            (
                CoreError::UnsupportedModel {
                    feature: "x".into(),
                },
                true,
            ),
            (CoreError::InvalidModel("x".into()), true),
            (CoreError::Cancelled, false),
            (CoreError::Shutdown, false),
        ];
        for (error, keeps) in all {
            assert_eq!(error.open_failure().keeps_file(), keeps, "{error}");
            assert_eq!(error.is_open_refused(), keeps, "{error}");
        }
    }
}
