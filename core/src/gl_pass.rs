//! The passes a host runs over mpv's picture on its own OpenGL context, through `glow`: the sphere
//! pass of 360 video ([`SpherePass`]) and the live preview of the photo editor
//! ([`EditPreviewPass`]). mpv draws the flat picture into an offscreen texture the pass hands out
//! ([`Offscreen`]); the pass then draws it into the host's framebuffer.
//!
//! OpenGL 3.2 core and OpenGL ES 3.0 are both served. The context belongs to the host (mpv's render
//! context and the toolkit share it), so every method needs it current, and a draw reads the GL
//! state first and puts it all back ([`state::SavedState`]).
#![allow(unsafe_code)]

mod checks;
mod edit;
mod offscreen;
mod program;
mod sphere;
pub(crate) mod state;

pub use checks::{CHECK_CELLS, SphereCheck, edit_checks, edit_pass_for_checks, sphere_checks};
pub use edit::EditPreviewPass;
pub use offscreen::{Format, Offscreen};
pub use sphere::{Rows, SpherePass, sphere_source_size};
