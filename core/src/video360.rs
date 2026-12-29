//! 360 and wide-angle video: projection detection, camera metadata (Insta360, DJI), horizon
//! levelling and the view state.

pub(crate) mod alignment;
pub mod dji;
pub mod gopro;
pub mod horizon;
pub mod insta360;
pub mod look;
pub mod offscreen;
pub mod orient;
pub mod projection;
pub mod shader;
pub(crate) mod unroll;
pub mod view360;

#[cfg(test)]
pub(crate) mod test_support;
