//! Keyboard mapping and wheel steps: GTK keys become keys of the core's keyboard table
//! ([`lanterna_core::input`]), which says what each one does. The mapping here is pure: no GTK types.

use crate::i18n;
use lanterna_core::input::{self as core, Platform};

mod wheel;

pub(crate) use lanterna_core::input::{Command, Key, Mods};
pub(crate) use lanterna_core::media::profile::KeyScope;
pub(crate) use wheel::*;

/// Maps a key press to a command for the media mode `scope`. `focus_active` is true while a
/// control has the keyboard focus.
pub fn map_key(key: Key, mods: Mods, focus_active: bool, scope: KeyScope) -> Option<Command> {
    core::command_for_key(Platform::Linux, key, mods, focus_active, scope)
}

/// The text of the catalog entry `id`, for the core.
pub fn text_of(id: &'static str) -> &'static str {
    i18n::text_named(id).unwrap_or(id)
}

/// The keys a menu names beside an entry that does what `commands` do.
pub fn menu_hint(commands: &[Command], scope: KeyScope) -> Option<String> {
    core::menu_hint(Platform::Linux, commands, scope, &text_of)
}

/// The key in the tooltip of a bar button.
pub fn tooltip_key(cmd: Command, scope: KeyScope) -> Option<String> {
    core::tooltip_key(Platform::Linux, cmd, scope, &text_of)
}

/// The Latin character a key stands for when the layout is not Latin (Russian, Greek...): the
/// first ASCII letter, digit or punctuation among the characters the same hardware key gives in
/// the layout's groups and levels. Shortcuts then follow the physical key, as on Windows.
pub fn first_latin(candidates: &[Option<char>]) -> Option<char> {
    candidates
        .iter()
        .flatten()
        .copied()
        .find(|c| c.is_ascii_graphic())
        .map(|c| c.to_ascii_lowercase())
}

pub(crate) mod commands;
#[cfg(test)]
mod tests;
