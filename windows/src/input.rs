//! Keyboard and mouse input: Windows key events become keys of the core's keyboard table
//! ([`lanterna_core::input`]), which says what each one does, and the commands run on the app.

mod commands;
mod keyboard;
mod map;
mod pointer;

pub use lanterna_core::input::{Command, Mods};
pub use lanterna_core::media::profile::KeyScope;
pub use map::*;

#[cfg(test)]
mod tests;
