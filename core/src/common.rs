//! Helpers shared by several features.

/// The compact audio window's remembered width.
pub mod audio_window;
pub(crate) mod binary;
pub mod components;
/// What worker threads push to an application's window, which it wakes.
pub mod event_queue;
pub(crate) mod file_cache;
/// The one address parser and plain-HTTP client of core.
pub mod http;
/// The slot of a worker that only wants the newest request.
pub mod latest;
/// How much memory this computer has, and how much of it is free.
pub(crate) mod memory;
/// Interface texts assembled from values (times, speeds, sizes, labels).
pub mod messages;
/// The curves of the interface's animations.
pub mod motion;
/// Priority a little below normal for background work.
pub(crate) mod priority;
pub use priority::lower_child;
/// Running ffmpeg with a timeout or a cancel flag, and the hook that ties its children to the app.
pub mod process;
/// The rule of a resumed download, shared by every downloader.
pub mod resume;
/// Subtitle files as bytes: the size limit, the charset fix and the ffmpeg arguments that extract a text track.
pub(crate) mod srt_file;
/// The layout of the start screen with the recent files.
pub mod start_screen;
#[cfg(test)]
pub(crate) mod test_folder;
pub mod text;
pub mod time_format;
pub(crate) mod util;
pub use util::{is_writable, sweep_stale_tmp, write_atomic};
pub mod window_fit;
pub mod window_geometry;
pub(crate) mod xmp;

/// The verified download of one pinned file over a transport per platform (the `pinned-download`
/// feature; Linux and macOS add the `ureq` transport with `https-download`).
#[cfg(feature = "pinned-download")]
pub mod download;
