use lanterna_core as lc;

/// Every failure the core can report.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum LanternaError {
    #[error("cannot load libmpv: {message}")]
    LibraryLoad { message: String },
    #[error("mpv error {code}: {message}")]
    Mpv { code: i32, message: String },
    #[error("i/o error: {message}")]
    Io { message: String },
    #[error("settings error: {message}")]
    Settings { message: String },
    #[error("invalid argument: {message}")]
    InvalidArgument { message: String },
    #[error("unsupported: {message}")]
    Unsupported { message: String },
    /// An open request was refused while the previous media stayed loaded.
    #[error("cannot open: {message}")]
    OpenRefused { message: String },
    /// An unsupported camera RAW format was opened; the previous media stayed loaded.
    #[error("unsupported RAW format ({maker})")]
    UnsupportedRaw { maker: String },
    #[error("request cancelled")]
    Cancelled,
    #[error("already shut down")]
    Shutdown,
}

impl From<lc::CoreError> for LanternaError {
    fn from(e: lc::CoreError) -> Self {
        use lc::CoreError as C;
        match e {
            C::LibraryLoad(message) => LanternaError::LibraryLoad { message },
            C::Mpv { code, message } => LanternaError::Mpv { code, message },
            C::Io(message) => LanternaError::Io { message },
            C::Settings(message) => LanternaError::Settings { message },
            C::InvalidArgument(message) => LanternaError::InvalidArgument { message },
            C::Unsupported(message) => LanternaError::Unsupported { message },
            C::OpenRefused(message) => LanternaError::OpenRefused { message },
            C::UnsupportedRaw { maker } => LanternaError::UnsupportedRaw { maker },
            C::Cancelled => LanternaError::Cancelled,
            C::Shutdown => LanternaError::Shutdown,
        }
    }
}

pub(crate) type Res<T> = Result<T, LanternaError>;
