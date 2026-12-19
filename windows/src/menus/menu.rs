//! The context menu: a plain-data model of its entries (so it can be tested) and the native popup
//! built from it. A native menu gives keyboard navigation, mnemonics and accessibility for free;
//! it is switched to the dark theme through the documented-in-practice `uxtheme` ordinals.

mod build;
mod model;
mod popup;

pub use build::*;
pub use model::*;
pub use popup::*;










































#[cfg(test)]
mod tests;
