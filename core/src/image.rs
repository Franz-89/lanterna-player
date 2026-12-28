//! Image format classification, content sniffing, EXIF orientation, metadata, info rows, conversion and mpv load options.

pub(crate) mod convert;
mod decoder;
pub mod edit;
// Only the tests read through it yet.
#[cfg_attr(not(test), expect(dead_code))]
pub(crate) mod export;
pub mod format;
pub mod hdr;
mod heif;
pub mod info;
pub(crate) mod matrix;
pub mod meta;
pub mod motion;
pub mod orientation;
pub mod playback;
pub(crate) mod pq;
pub(crate) mod prepare;
pub(crate) mod rotate_file;
pub mod save;
pub(crate) mod sharper;
pub mod slideshow;
pub mod sniff;
pub mod steps;
pub mod view;

pub use format::{ImageFormat, format_of_path};
pub use hdr::{GainMapSource, HdrScreen, MapPlace, find_gain_map};
pub use heif::TileColours;

/// The width and height, upright, of the picture of `path` (`None` when its headers do not give
/// them) and how many pictures it shows, without decoding it.
pub fn picture_shape(path: &std::path::Path) -> Option<(Option<(u32, u32)>, u32)> {
    let facts = export::picture_facts(path).ok()?;
    Some((facts.size, facts.frames))
}
pub(crate) use info::file_size_text;
pub use info::{InfoFacts, InfoField, InfoRow, InfoValue, info_rows};
pub use meta::{Exif, ImageMeta, Taken};
pub use motion::{MotionSource, clip_belongs_to, find_motion, photos_beside};
pub use orientation::rotation;
pub use playback::{TIMELINE_MIN_SECS, has_timeline, load_options};
pub use slideshow::Slideshow;
pub use sniff::{Sniffed, sniff};
pub use steps::{
    ACTUAL_SIZE_TOLERANCE, ActualSizeStep, KEY_ZOOM_FACTOR, WHEEL_ZOOM_FACTOR, actual_size_step,
    key_zoom_factor, rotation_after, wheel_zoom_factor, zoom_percent,
};
pub use view::{ImageView, ImageViewState, MpvImageProps, Zoom, fit_scale};
