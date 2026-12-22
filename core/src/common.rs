//! Helpers shared by several features.

pub mod components;
pub(crate) mod file_cache;
/// The one address parser and plain-HTTP client of core.
pub mod http;
/// Interface texts assembled from values (times, speeds, sizes, labels).
pub mod messages;
/// The curves of the interface's animations.
pub mod motion;
/// The rule of a resumed download, shared by every downloader.
pub mod resume;
pub mod text;
pub mod time_format;
pub(crate) mod util;
pub use util::{sweep_stale_tmp, write_atomic};
pub mod window_fit;
pub mod window_geometry;
pub(crate) mod xmp;

/// The verified download of one pinned file over a transport per platform (the `pinned-download`
/// feature; Linux and macOS add the `ureq` transport with `https-download`).
#[cfg(feature = "pinned-download")]
pub mod download;
