//! The keys of the speaker button and the volume slider while one of them has the keyboard focus:
//! the arrows step the volume by 5, and on the slider Home, End and Page Up / Down jump.

use super::{Key, Mods};
use crate::controls::layout::WidgetId;

/// The `(volume, unmute)` a key sets while `id` has the focus, or `None` when the key is not for
/// it. `max` is the top of the slider (130, or 100 while casting), `repeat` a key held down: the
/// jumps happen once.
pub fn volume_focus_key(
    id: WidgetId,
    key: Key,
    mods: Mods,
    repeat: bool,
    current: f64,
    max: f64,
) -> Option<(f64, bool)> {
    if mods.ctrl || mods.alt || mods.shift || !matches!(id, WidgetId::Mute | WidgetId::Volume) {
        return None;
    }
    if id == WidgetId::Volume {
        match key {
            Key::Home => return (!repeat).then_some((0.0, false)),
            Key::End => {
                if repeat {
                    return None;
                }
                // 100 first, then the boost.
                let target = if current < 100.0 { 100.0 } else { max }.min(max);
                return Some((target, target > 0.0));
            }
            Key::PageUp => return Some((lanterna_core::step_volume(current, 1, 10, max), true)),
            Key::PageDown => {
                return Some((lanterna_core::step_volume(current, -1, 10, max), false));
            }
            _ => {}
        }
    }
    match key {
        Key::Left | Key::Down => Some((lanterna_core::step_volume(current, -1, 5, max), false)),
        Key::Right | Key::Up => Some((lanterna_core::step_volume(current, 1, 5, max), true)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Mods = Mods {
        ctrl: false,
        shift: false,
        alt: false,
    };

    #[test]
    fn arrows_step_five_on_the_speaker_and_the_slider() {
        for id in [WidgetId::Mute, WidgetId::Volume] {
            assert_eq!(
                volume_focus_key(id, Key::Right, PLAIN, false, 50.0, 130.0),
                Some((55.0, true))
            );
            assert_eq!(
                volume_focus_key(id, Key::Down, PLAIN, false, 50.0, 130.0),
                Some((45.0, false))
            );
        }
        assert_eq!(
            volume_focus_key(WidgetId::Seek, Key::Right, PLAIN, false, 50.0, 130.0),
            None
        );
        let shift = Mods {
            shift: true,
            ..PLAIN
        };
        assert_eq!(
            volume_focus_key(WidgetId::Volume, Key::Right, shift, false, 50.0, 130.0),
            None
        );
    }

    #[test]
    fn the_slider_supports_home_end_and_page_steps() {
        let max = 130.0;
        let key = |k, repeat, v| volume_focus_key(WidgetId::Volume, k, PLAIN, repeat, v, max);
        assert_eq!(key(Key::Home, false, 75.0), Some((0.0, false)));
        assert_eq!(key(Key::End, false, 75.0), Some((100.0, true)));
        assert_eq!(key(Key::End, false, 100.0), Some((130.0, true)));
        assert_eq!(key(Key::End, true, 100.0), None);
        assert_eq!(key(Key::PageUp, false, 75.0), Some((85.0, true)));
        assert_eq!(key(Key::PageDown, false, 75.0), Some((65.0, false)));
        // The speaker has no jumps.
        assert_eq!(
            volume_focus_key(WidgetId::Mute, Key::Home, PLAIN, false, 75.0, max),
            None
        );
        // A TV tops at 100.
        assert_eq!(
            volume_focus_key(WidgetId::Volume, Key::End, PLAIN, false, 100.0, 100.0),
            Some((100.0, true))
        );
    }
}
