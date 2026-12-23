//! Errors of the 3D model loaders.

use std::io;

/// Why a model file could not be turned into a [`Scene`](super::Scene).
#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    /// The file could not be read.
    #[error("cannot read the model: {0}")]
    Io(#[from] io::Error),
    /// The file uses a feature the loaders do not implement; the text names it (for example
    /// "Draco" or "point clouds").
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// The file is damaged or not what its format says; the text says where when known.
    #[error("malformed model: {0}")]
    Malformed(String),
    /// The file is valid but holds no triangles.
    #[error("the model has no geometry")]
    Empty,
}

impl ModelError {
    /// A [`Malformed`](Self::Malformed) error with the given text.
    pub(crate) fn malformed(message: impl Into<String>) -> Self {
        Self::Malformed(message.into())
    }
}
