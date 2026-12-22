//! Keyboard rows of the picture mode.

use super::super::*;

use Command as C;
use Key::Char as Ch;
use Modifier::{Ctrl, Plain, Shift};
use Topic as T;

pub(super) static ROWS: &[Binding] = &[
    // Pictures
    row(
        Key::Left,
        Plain,
        C::PreviousFile,
        T::Images,
        Text::AccPrevious,
    )
    .in_scope(KeyScope::Image),
    row(Key::Right, Plain, C::NextFile, T::Images, Text::AccNext).in_scope(KeyScope::Image),
    row_when(
        Key::Space,
        When::Unfocused,
        C::ToggleSlideshow,
        T::Images,
        Text::ShortcutSlideshow,
    ),
    row(
        Ch('z'),
        Plain,
        C::ImageToggleActualSize,
        T::Images,
        Text::ShortcutZoomToggle,
    ),
    row(
        Ch('+'),
        Ctrl,
        C::ImageZoom(1),
        T::Images,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('='),
        Ctrl,
        C::ImageZoom(1),
        T::Images,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('+'),
        Plain,
        C::ImageZoom(1),
        T::Images,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('='),
        Plain,
        C::ImageZoom(1),
        T::Images,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('-'),
        Ctrl,
        C::ImageZoom(-1),
        T::Images,
        Text::ShortcutZoomOut,
    ),
    row(
        Ch('_'),
        Ctrl,
        C::ImageZoom(-1),
        T::Images,
        Text::ShortcutZoomOut,
    ),
    row(
        Ch('-'),
        Plain,
        C::ImageZoom(-1),
        T::Images,
        Text::ShortcutZoomOut,
    ),
    row(
        Ch('_'),
        Plain,
        C::ImageZoom(-1),
        T::Images,
        Text::ShortcutZoomOut,
    ),
    row(
        Ch('0'),
        Ctrl,
        C::ImageResetView,
        T::Images,
        Text::ShortcutZoomFit,
    ),
    row(
        Ch('r'),
        Plain,
        C::RotateStep(1),
        T::Images,
        Text::RotateClockwise,
    ),
    row(
        Ch('r'),
        Shift,
        C::RotateStep(-1),
        T::Images,
        Text::RotateCounterclockwise,
    ),
    row(
        Ch('i'),
        Plain,
        C::ShowImageInfo,
        T::Images,
        Text::ShortcutImageInfo,
    ),
    row(
        Ch('l'),
        Plain,
        C::ToggleMotion,
        T::Images,
        Text::ShortcutMotion,
    ),
];
