//! Virtual keys and typed characters as the keys of the core's table, and the key hints in the language of
//! the interface.

use crate::strings;
use lanterna_core::input::{self as core, Command, Key, Mods, Platform};
use lanterna_core::media::profile::KeyScope;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_ADD, VK_APPS, VK_BACK, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F24, VK_HOME,
    VK_LEFT, VK_NEXT, VK_NUMPAD0, VK_NUMPAD9, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PLUS, VK_PRIOR,
    VK_RETURN, VK_RIGHT, VK_SNAPSHOT, VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};

/// The characters whose key depends on the keyboard: they are read as typed (`WM_CHAR`), the other keys as
/// pressed (`WM_KEYDOWN`), so that no press counts twice.
const TYPED: [char; 6] = ['[', ']', '<', '>', ',', '.'];

/// The key of the table that `vk` is. The keypad keys are the digits, Plus and Minus of the others.
pub fn key_of(vk: VIRTUAL_KEY, mods: Mods) -> Option<Key> {
    let from = |first: VIRTUAL_KEY| vk.0 - first.0;
    Some(match vk {
        VK_SPACE => Key::Space,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_BACK => Key::Backspace,
        VK_TAB => Key::Tab,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_SNAPSHOT => Key::Print,
        VK_APPS => Key::Menu,
        VK_OEM_PLUS | VK_ADD => Key::Char('+'),
        VK_OEM_MINUS | VK_SUBTRACT => Key::Char('-'),
        // Without Ctrl it types a character of `TYPED`.
        VK_OEM_COMMA if mods.primary => Key::Char(','),
        _ if (VK_F1.0..=VK_F24.0).contains(&vk.0) => Key::F(from(VK_F1) as u8 + 1),
        _ if (VK_NUMPAD0.0..=VK_NUMPAD9.0).contains(&vk.0) => {
            Key::Char(char::from(b'0' + from(VK_NUMPAD0) as u8))
        }
        // The virtual keys of the letters and the digits are their ASCII codes.
        _ => {
            let c = char::from(u8::try_from(vk.0).ok()?);
            if !(c.is_ascii_uppercase() || c.is_ascii_digit()) {
                return None;
            }
            Key::typed(c)
        }
    })
}

/// Maps a key press to a command for `scope`. `focus_active` is true while a control has the keyboard focus.
pub fn map_key(
    vk: VIRTUAL_KEY,
    mods: Mods,
    focus_active: bool,
    scope: KeyScope,
) -> Option<Command> {
    core::command_for_key(
        Platform::Windows,
        key_of(vk, mods)?,
        mods,
        focus_active,
        scope,
    )
}

/// Maps a typed character to a command: `[` and `]` need different keys, and even AltGr, on different
/// keyboards, so the modifiers do not count.
pub fn map_char(c: char, scope: KeyScope) -> Option<Command> {
    if !TYPED.contains(&c) {
        return None;
    }
    core::command_for_key(
        Platform::Windows,
        Key::typed(c),
        Mods::default(),
        false,
        scope,
    )
}

/// The text of the catalog entry `id`, for the core.
pub fn text_of(id: &'static str) -> &'static str {
    strings::text_by_id(id).unwrap_or(id)
}

/// Adds the keys that do what `commands` do to a menu label.
pub fn menu_keys(label: &str, commands: &[Command], scope: KeyScope) -> String {
    let keys = core::menu_hint(Platform::Windows, commands, scope, &text_of).unwrap_or_default();
    strings::menu_shortcut(label, &keys)
}

/// The key in the tooltip of a bar button.
pub fn tooltip_key(cmd: Command, scope: KeyScope) -> Option<String> {
    core::tooltip_key(Platform::Windows, cmd, scope, &text_of)
}
