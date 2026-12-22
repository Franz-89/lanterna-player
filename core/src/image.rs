//! Image format classification, content sniffing, EXIF orientation, conversion and mpv load options.

pub(crate) mod convert;
pub mod format;
pub mod orientation;
pub mod playback;
pub(crate) mod prepare;
pub(crate) mod sharper;
pub mod slideshow;
pub mod sniff;
pub mod view;

pub use format::{ImageFormat, format_of_path};
pub use orientation::rotation;
pub use playback::{TIMELINE_MIN_SECS, has_timeline, load_options};
pub use slideshow::Slideshow;
pub use sniff::{Sniffed, sniff};
pub use view::{ImageView, ImageViewState, MpvImageProps, Zoom, fit_scale};
