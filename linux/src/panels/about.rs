//! The "About" panel: version, credits and the third-party licences, on the right edge of the window with the same
//! size and animation as the settings panel. The core has its model; `draw.rs` paints it.

pub use lanterna_core::common::components::{Component, parse_components};
pub use lanterna_core::panels::about::{AboutPanel, Outcome, Part};

pub(crate) mod draw;
pub(crate) mod licences;
