//! Keyboard rows of the general commands and the keyboard focus.

use super::super::*;

use Command as C;
use Key::Char as Ch;
use Modifier::{Ctrl, Plain, Shift};
use Topic as T;

pub(super) static ROWS: &[Binding] = &[
    // General
    row(Ch('o'), Ctrl, C::OpenFile, T::General, Text::OpenFile),
    row(Ch('l'), Ctrl, C::OpenAddress, T::General, Text::MenuAddress),
    row(
        Ch('v'),
        Ctrl,
        C::PasteAddress,
        T::General,
        Text::ShortcutPasteAddress,
    ),
    row(
        Ch('i'),
        Ctrl,
        C::ShowStatistics,
        T::General,
        Text::StatisticsTitle,
    ),
    row(
        Ch('s'),
        Ctrl,
        C::Screenshot,
        T::General,
        Text::MenuScreenshot,
    ),
    row(
        Key::Print,
        Plain,
        C::Screenshot,
        T::General,
        Text::MenuScreenshot,
    ),
    row(
        Ch(','),
        Ctrl,
        C::OpenSettings,
        T::General,
        Text::SettingsTitle,
    ),
    row(
        Key::F1,
        Plain,
        C::ShowShortcuts,
        T::General,
        Text::ShortcutsTitle,
    ),
    // GNOME's own key for the shortcuts window is Ctrl+? (Ctrl+Shift+/ on a US keyboard).
    row(
        Ch('?'),
        Ctrl,
        C::ShowShortcuts,
        T::General,
        Text::ShortcutsTitle,
    ),
    row(
        Ch('/'),
        Ctrl,
        C::ShowShortcuts,
        T::General,
        Text::ShortcutsTitle,
    ),
    row(
        Key::Menu,
        Plain,
        C::ShowMenu,
        T::General,
        Text::ShortcutContextMenu,
    ),
    row(
        Key::F10,
        Shift,
        C::ShowMenu,
        T::General,
        Text::ShortcutContextMenu,
    ),
    // Ctrl+Q and Ctrl+W are how GNOME applications quit.
    row(Ch('q'), Plain, C::Quit, T::General, Text::ShortcutQuit),
    row(Ch('q'), Ctrl, C::Quit, T::General, Text::ShortcutQuit),
    row(Ch('w'), Ctrl, C::Quit, T::General, Text::ShortcutQuit),
    // Keyboard focus
    row(
        Key::Tab,
        Plain,
        C::MoveFocus { backwards: false },
        T::Focus,
        Text::ShortcutMoveFocus,
    ),
    row(
        Key::Tab,
        Shift,
        C::MoveFocus { backwards: true },
        T::Focus,
        Text::ShortcutMoveFocus,
    ),
    row_when(
        Key::Space,
        When::Focused,
        C::ActivateFocused,
        T::Focus,
        Text::ShortcutActivate,
    ),
    row_when(
        Key::Enter,
        When::Focused,
        C::ActivateFocused,
        T::Focus,
        Text::ShortcutActivate,
    ),
];
