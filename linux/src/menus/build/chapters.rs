//! The chapter list of the Playback submenu.

use super::*;

/// "Chapter N" for a generic title, "Chapter N: title" for a meaningful one.
pub(crate) fn chapter_label(index: usize, title: &str) -> String {
    i18n::chapter(
        index,
        lanterna_core::media::chapters::shown_title(title).unwrap_or(""),
    )
}

/// One radio entry per chapter, with its start time; the one the position is in is checked.
/// Jumping is not offered while casting.
pub(crate) fn chapter_entries(s: &MenuState) -> Vec<Entry> {
    s.chapters
        .iter()
        .map(|(index, title, start)| {
            let label = i18n::menu_keys(
                &chapter_label(*index, title),
                &crate::platform::util::fmt_time(*start),
            );
            radio_when(
                Action::Chapter(*index),
                label,
                s.chapter_current == Some(*index),
                !s.cast.casting,
            )
        })
        .collect()
}
