//! Helpers shared by several features.

pub mod components;
pub mod text;
pub(crate) mod util;

/// The verified HTTPS download of one pinned file (Linux and macOS enable the feature).
#[cfg(feature = "https-download")]
pub mod download;
