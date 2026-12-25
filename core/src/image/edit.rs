//! The maths of the photo editor, without player, files or windows: the values the user sets
//! ([`Adjustments`]) and their history, the colour space of a file, the one definition of the
//! colour chain ([`Chain`]) with its CPU renderer and the GLSL the previews run (`preview`), the
//! geometry of turn, mirror, straighten and crop, and the analysis behind the automatic buttons.

mod adjustments;
mod analysis;
mod auto;
mod chain;
mod colour;
mod crop;
mod curve;
mod geometry;
mod glsl;
mod history;
mod icc;
mod pixels;
mod power;
pub(crate) mod preview;
mod render;
mod room;
mod sample;
mod turn;
mod white;

#[cfg(test)]
mod tests;

pub(crate) use adjustments::MIN_LEVELS_SPAN;
pub use adjustments::{Adjustments, Crop, Effect, EffectParams, Levels, MAX_STRAIGHTEN};
pub use analysis::{Histogram, histogram};
pub use auto::{Enhance, White, auto_enhance, auto_white, white_from_point};
pub use chain::{CURVE_TABLE_SIZE, Chain, Uniform};
pub use colour::{ColorSpace, Transfer};
pub use crop::{Ratio, Shape, fit_shape, largest_crop};
pub use curve::{Curve, MAX_POINTS, MIN_POINTS};
pub use geometry::{Geometry, output_size};
pub use glsl::glsl;
pub use history::{History, MAX_STEPS};
pub use icc::ProfileError;
pub(crate) use icc::{grey_levels, is_sound};
pub(crate) use pixels::picture_samples;
pub use pixels::{PixelBuf, Samples};
pub use preview::{EditPass, edit_pass_glsl};
pub use room::crop_inside;
pub(crate) use room::{Area, Room};
