//! What the user can ask for, the keys that ask for it and the rules that decide whether it happens:
//! written once for the three apps.
//!
//! - [`Command`] is everything a key (and, for some, a button or the phone) can ask, and
//!   [`Command::resolve`] turns it into what is done in the present [`Situation`], or into nothing.
//! - [`ROWS`] is the keyboard table of all platforms. [`command_for_key`] looks a key up in it; the
//!   shortcuts panel ([`shortcut_groups`]), the key hints of menus ([`chord_of`]) and of tooltips
//!   ([`tooltip_key`]) read the same rows, so none of them can name a key that does not work.
//! - [`volume_key`], [`step_speed`], [`percent_target`], [`wheel_target`] and [`WheelSteps`] are the arithmetic
//!   and the rules behind some commands and the wheel.
//!
//! An app translates the key events of its toolkit to a [`Key`] with [`Mods`], runs the resolved command
//! and gives the texts of its catalog by name.

mod command;
mod keys;
mod lookup;
mod steps;
mod table;
mod wheel;

pub use command::{Command, Situation};
pub use keys::{Chord, Key, Mods, Texts};
pub use lookup::{
    ShortcutEntry, ShortcutGroup, chord_of, command_for_key, menu_bar_chord, shortcut_groups,
    text_ids, tooltip_key,
};
pub use steps::{VolumeControl, WheelTarget, percent_target, step_speed, volume_key, wheel_target};
pub use table::{MacOwner, Platforms, ROWS, Row, Topic, When};
pub use wheel::WheelSteps;

/// The platform a key table is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Windows, Platform::MacOs, Platform::Linux];

    /// The platform this build runs on.
    pub const CURRENT: Platform = if cfg!(target_os = "macos") {
        Platform::MacOs
    } else if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::Linux
    };
}

#[cfg(test)]
mod tests;
