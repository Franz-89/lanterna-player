//! Keyboard rows of the 3D model mode.

use super::super::*;

use Command as C;
use Key::Char as Ch;
use Modifier::{Ctrl, Plain};
use Topic as T;

pub(super) static ROWS: &[Binding] = &[
    row(
        Key::Left,
        Plain,
        C::PreviousFile,
        T::Model,
        Text::AccPrevious,
    )
    .in_scope(KeyScope::Model),
    row(Key::Right, Plain, C::NextFile, T::Model, Text::AccNext).in_scope(KeyScope::Model),
    row_when(
        Key::Space,
        When::Unfocused,
        C::ModelToggleAutoRotate,
        T::Model,
        Text::ModelAutoRotate,
    ),
    row(
        Ch('w'),
        Plain,
        C::ModelToggleWireframe,
        T::Model,
        Text::ModelWireframe,
    ),
    row(
        Ch('+'),
        Plain,
        C::ModelZoom(1),
        T::Model,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('='),
        Plain,
        C::ModelZoom(1),
        T::Model,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('+'),
        Ctrl,
        C::ModelZoom(1),
        T::Model,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('='),
        Ctrl,
        C::ModelZoom(1),
        T::Model,
        Text::ShortcutZoomIn,
    ),
    row(
        Ch('-'),
        Plain,
        C::ModelZoom(-1),
        T::Model,
        Text::ShortcutZoomOut,
    ),
    row(
        Ch('_'),
        Plain,
        C::ModelZoom(-1),
        T::Model,
        Text::ShortcutZoomOut,
    ),
    row(
        Ch('-'),
        Ctrl,
        C::ModelZoom(-1),
        T::Model,
        Text::ShortcutZoomOut,
    ),
    row(
        Ch('_'),
        Ctrl,
        C::ModelZoom(-1),
        T::Model,
        Text::ShortcutZoomOut,
    ),
    row(Ch('0'), Ctrl, C::ModelResetView, T::Model, Text::ResetView),
    row(Ch('i'), Plain, C::ShowImageInfo, T::Model, Text::ImageInfo).in_scope(KeyScope::Model),
];
