//! Keyboard rows of the window, video and 360 view.

use super::super::*;

use Command as C;
use Key::Char as Ch;
use Modifier::{Alt, Ctrl, Plain};
use Topic as T;

pub(super) static ROWS: &[Binding] = &[
    // Window
    row_when(
        Key::Enter,
        When::Unfocused,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        Key::Enter,
        Alt,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        Key::F11,
        Plain,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        Ch('f'),
        Plain,
        C::ToggleFullscreen,
        T::Window,
        Text::AccFullscreen,
    ),
    row(
        Key::Escape,
        Plain,
        C::LeaveFullscreen,
        T::Window,
        Text::AccWindowed,
    ),
    row(
        Ch('i'),
        Plain,
        C::TogglePip,
        T::Window,
        Text::PictureInPicture,
    ),
    // Video
    row(
        Ch('z'),
        Plain,
        C::ToggleFillScreen,
        T::Video,
        Text::ShortcutFillScreen,
    ),
    // 360 video
    row(
        Key::Left,
        Ctrl,
        C::LookStep { yaw: -1, pitch: 0 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        Key::Right,
        Ctrl,
        C::LookStep { yaw: 1, pitch: 0 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        Key::Up,
        Ctrl,
        C::LookStep { yaw: 0, pitch: 1 },
        T::View360,
        Text::ShortcutLook,
    ),
    row(
        Key::Down,
        Ctrl,
        C::LookStep { yaw: 0, pitch: -1 },
        T::View360,
        Text::ShortcutLook,
    ),
    // `=` is the unshifted Plus key of most layouts; the keypad keys give `+` and `-`.
    row(
        Ch('+'),
        Ctrl,
        C::ZoomView(1),
        T::View360,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('='),
        Ctrl,
        C::ZoomView(1),
        T::View360,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('-'),
        Ctrl,
        C::ZoomView(-1),
        T::View360,
        Text::ShortcutZoomOut,
    ),
    row(
        Ch('_'),
        Ctrl,
        C::ZoomView(-1),
        T::View360,
        Text::ShortcutZoomOut,
    ),
    row(Ch('r'), Plain, C::ResetView, T::View360, Text::ResetView),
];
