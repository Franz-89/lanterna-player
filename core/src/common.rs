//! Helpers shared by several features.

pub mod components;
pub(crate) mod file_cache;
/// Interface texts assembled from values (times, speeds, sizes, labels).
pub mod messages;
/// The rule of a resumed download, shared by every downloader.
pub mod resume;
pub mod text;
pub mod time_format;
pub(crate) mod util;
pub use util::{sweep_stale_tmp, write_atomic};
pub mod window_fit;
pub mod window_geometry;
pub(crate) mod xmp;

/// The verified HTTPS download of one pinned file (Linux and macOS enable the feature).
#[cfg(feature = "https-download")]
pub mod download;
