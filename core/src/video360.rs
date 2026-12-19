//! 360 and wide-angle video: projection detection, camera metadata (Insta360, DJI), horizon
//! levelling and the view state.

pub mod dji;
pub mod horizon;
pub mod insta360;
pub(crate) mod insta360_open;
pub(crate) mod insta360_speed;
pub mod projection;
pub mod view360;
