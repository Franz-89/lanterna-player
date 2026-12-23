//! Keys without a toolkit, and how each platform writes them.

use super::Platform;

/// Gives the text of a catalog entry by its name in the translation files (`key_shift`).
pub type Texts<'a> = &'a dyn Fn(&'static str) -> &'static str;

/// A key, whatever the toolkit calls it. The keys of the numeric keypad are the same as the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Space,
    Enter,
    Escape,
    Backspace,
    Tab,
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Print,
    /// The context-menu key of a PC keyboard.
    Menu,
    /// F1 to F24.
    F(u8),
    /// A key that types a character, as [`Key::typed`] gives it.
    Char(char),
}

impl Key {
    /// The key that types `c`: letters in lower case, and one character for the keys that are the same
    /// shortcut with and without Shift on many keyboards (`=` is Plus, `_` Minus, `/` the question mark).
    pub fn typed(c: char) -> Key {
        Key::Char(match c {
            '=' => '+',
            '_' => '-',
            '/' => '?',
            _ => c.to_lowercase().next().unwrap_or(c),
        })
    }
}

/// The modifiers held with a key. `primary` is the one of the app commands: Command on macOS, Ctrl
/// elsewhere. `control` is only the Control key of a Mac keyboard; `alt` is Option there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub primary: bool,
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
}

/// A key with its modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    pub mods: Mods,
    pub key: Key,
}

impl Chord {
    /// The key caps of the chord, modifiers first: `["Ctrl", "O"]`, `["⇧", "⌘", "S"]`. With `spoken` the
    /// symbols of keys are words, for assistive technology.
    pub fn caps(self, platform: Platform, spoken: bool, text: Texts) -> Vec<String> {
        let mac = platform == Platform::MacOs;
        let Mods {
            primary,
            control,
            shift,
            alt,
        } = self.mods;
        // The Mac writes the symbols in this order, with Command last.
        let modifiers: [(bool, &str); 4] = if mac {
            [(control, "⌃"), (alt, "⌥"), (shift, "⇧"), (primary, "⌘")]
        } else {
            [
                (primary, text("key_ctrl")),
                (control, text("key_ctrl")),
                (alt, text("key_alt")),
                (shift, text("key_shift")),
            ]
        };
        let mut caps: Vec<String> = modifiers
            .iter()
            .filter(|(held, _)| *held)
            .map(|(_, name)| (*name).to_string())
            .collect();
        caps.push(key_name(self.key, mac, spoken, text));
        caps
    }

    /// The caps in one string, as menus and tooltips show them: `Ctrl+O`, `⌘O`.
    pub fn label(self, platform: Platform, text: Texts) -> String {
        let joint = if platform == Platform::MacOs { "" } else { "+" };
        self.caps(platform, false, text).join(joint)
    }
}

fn key_name(key: Key, mac: bool, spoken: bool, text: Texts) -> String {
    let symbol = |symbol: &str, word: &'static str| {
        if spoken {
            text(word).to_string()
        } else {
            symbol.to_string()
        }
    };
    match key {
        Key::Left => symbol("\u{2190}", "key_left"),
        Key::Right => symbol("\u{2192}", "key_right"),
        Key::Up => symbol("\u{2191}", "key_up"),
        Key::Down => symbol("\u{2193}", "key_down"),
        Key::Enter if mac => symbol("↩", "key_enter"),
        Key::Backspace if mac => symbol("⌫", "key_backspace"),
        Key::Enter => text("key_enter").to_string(),
        Key::Backspace => text("key_backspace").to_string(),
        Key::Space => text("key_space").to_string(),
        Key::Escape => text("key_esc").to_string(),
        Key::Tab => text("key_tab").to_string(),
        Key::PageUp => text("key_page_up").to_string(),
        Key::PageDown => text("key_page_down").to_string(),
        Key::Print => text("key_print_screen").to_string(),
        Key::Menu => text("key_menu").to_string(),
        Key::Home => "Home".to_string(),
        Key::End => "End".to_string(),
        Key::F(n) => format!("F{n}"),
        Key::Char(c) => c.to_uppercase().collect(),
    }
}

/// The texts [`Chord::caps`] asks for.
pub(super) const CAP_TEXTS: &[&str] = &[
    "key_ctrl",
    "key_alt",
    "key_shift",
    "key_left",
    "key_right",
    "key_up",
    "key_down",
    "key_enter",
    "key_backspace",
    "key_space",
    "key_esc",
    "key_tab",
    "key_page_up",
    "key_page_down",
    "key_print_screen",
    "key_menu",
];
