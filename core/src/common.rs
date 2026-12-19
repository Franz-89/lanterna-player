//! Helpers shared by several features.

pub mod time_format;
pub(crate) mod util;

/// The verified HTTPS download of one pinned file (Linux and macOS enable the feature).
#[cfg(feature = "https-download")]
pub mod download;
