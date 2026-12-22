use super::*;
use crate::strings;
use lanterna_core::input::{Key, Platform, ROWS, When};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_ADD, VK_APPS, VK_BACK, VK_DOWN, VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_LEFT,
    VK_NEXT, VK_NUMPAD0, VK_NUMPAD7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SNAPSHOT, VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};

const NONE: Mods = Mods {
    primary: false,
    control: false,
    shift: false,
    alt: false,
};
const CTRL: Mods = Mods {
    primary: true,
    ..NONE
};

fn letter(c: char) -> VIRTUAL_KEY {
    VIRTUAL_KEY(c.to_ascii_uppercase() as u16)
}

/// The virtual key of a key of the table, `None` for the ones that are read as typed characters.
fn vk_of(key: Key, mods: Mods) -> Option<VIRTUAL_KEY> {
    Some(match key {
        Key::Space => VK_SPACE,
        Key::Enter => VK_RETURN,
        Key::Escape => VK_ESCAPE,
        Key::Backspace => VK_BACK,
        Key::Tab => VK_TAB,
        Key::Left => VK_LEFT,
        Key::Right => VK_RIGHT,
        Key::Up => VK_UP,
        Key::Down => VK_DOWN,
        Key::PageUp => VK_PRIOR,
        Key::PageDown => VK_NEXT,
        Key::Print => VK_SNAPSHOT,
        Key::Menu => VK_APPS,
        Key::F(1) => VK_F1,
        Key::F(10) => VK_F10,
        Key::F(11) => VK_F11,
        Key::Char('+') => VK_OEM_PLUS,
        Key::Char('-') => VK_OEM_MINUS,
        Key::Char(',') if mods.primary => VK_OEM_COMMA,
        Key::Char(c) if c.is_ascii_alphanumeric() => letter(c),
        _ => return None,
    })
}

#[test]
fn every_key_of_the_table_is_reached_once() {
    let mut typed = 0;
    for row in ROWS.iter().filter(|r| r.is_for_window(Platform::Windows)) {
        for scope in [KeyScope::Timed, KeyScope::Image] {
            if !row.scope.matches(scope) {
                continue;
            }
            let mods = row.chord.mods;
            let pressed = vk_of(row.chord.key, mods)
                .and_then(|vk| map_key(vk, mods, row.when == When::Focused, scope));
            let character = match row.chord.key {
                Key::Char(c) if mods == NONE => map_char(c, scope),
                _ => None,
            };
            typed += usize::from(character.is_some());
            assert_eq!(
                pressed.xor(character),
                Some(row.command),
                "{:?} {scope:?}: pressed {pressed:?}, typed {character:?}",
                row.chord
            );
        }
    }
    assert!(typed > 0);
}

#[test]
fn the_keypad_does_what_the_other_keys_do() {
    for scope in [KeyScope::Timed, KeyScope::Image] {
        for mods in [NONE, CTRL] {
            for (keypad, key) in [
                (VK_NUMPAD0, letter('0')),
                (VK_NUMPAD7, letter('7')),
                (VK_ADD, VK_OEM_PLUS),
                (VK_SUBTRACT, VK_OEM_MINUS),
            ] {
                let twin = map_key(key, mods, false, scope);
                assert_eq!(map_key(keypad, mods, false, scope), twin, "{keypad:?}");
            }
        }
    }
    assert_eq!(
        map_key(VK_NUMPAD7, NONE, false, KeyScope::Timed),
        Some(Command::SeekPercent(7))
    );
}

#[test]
fn a_typed_character_is_not_also_a_key_press() {
    for scope in [KeyScope::Timed, KeyScope::Image] {
        for vk in [VK_OEM_COMMA, VK_OEM_PERIOD] {
            assert_eq!(map_key(vk, NONE, false, scope), None);
        }
        // What WM_CHAR also reports for the keys that WM_KEYDOWN has handled.
        for c in ['k', 'K', '0', '+', '-', ' ', '\r', '\u{1b}'] {
            assert_eq!(map_char(c, scope), None, "{c:?}");
        }
    }
    assert_eq!(
        map_key(VK_OEM_COMMA, CTRL, false, KeyScope::Timed),
        Some(Command::OpenSettings)
    );
}

#[test]
fn hints_are_in_the_language_of_the_interface() {
    let hint = menu_keys("Repeat", &[Command::CycleRepeat], KeyScope::Timed);
    assert_eq!(hint, strings::menu_shortcut("Repeat", "Ctrl+R"));
    assert_eq!(
        tooltip_key(Command::ToggleSlideshow, KeyScope::Image).as_deref(),
        Some(strings::text(strings::Key::KeySpace))
    );
}
