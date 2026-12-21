//! Shared drawing, animation, widgets and interface strings for Lanterna on Windows.
//!
//! Folders follow the feature layout of the apps: `a11y/` (UI Automation helpers), `draw/` (drawing
//! primitives, animation, widgets), `i18n/` (strings and language), `platform/` (UTF-16 and time
//! helpers) and `theme/` (colours, measures, notices). The modules are also re-exported at the
//! crate root (`lanterna_kit::gfx`, `lanterna_kit::strings`, ...) because the app and the installer
//! import them from there.

pub mod a11y;
pub mod draw;
pub mod i18n;
pub mod platform;
pub mod theme;
pub mod window;

pub use a11y::uia;
pub use draw::{anim, controls, gfx, icons, widgets};
pub use i18n::strings;
pub use platform::util;
pub use theme::notice;
