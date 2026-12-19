//! Keyboard mapping: virtual keys to application commands (the table of the specification).
//!
//! Every binding is one row of [`BINDINGS`]. `map_key` and `map_char` look the keys up in it, and
//! the shortcuts panel (F1) is generated from the same rows, so the two cannot drift apart.

mod commands;
mod keyboard;
mod map;
mod pointer;
mod table;
mod types;

pub use map::*;
pub use table::*;
pub use types::*;

























#[cfg(test)]
mod tests;
