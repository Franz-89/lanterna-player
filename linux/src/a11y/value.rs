//! Setting a slider's value for a screen reader.

use crate::a11y::Key;
use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::{i18n, theme};
use std::rc::Rc;
use std::time::Instant;

impl Inner {
    /// A screen reader set the value of a slider (seconds for the seek bar, percent for the
    /// volume): the same as dragging it there, except that a volume above zero unmutes, as the
    /// keys do. Returns whether the value was taken.
    pub(crate) fn a11y_value(self: &Rc<Self>, key: Key, value: f64) -> bool {
        if !self.s.borrow().wanted || !value.is_finite() {
            return false;
        }
        let id = match key {
            Key::Bar(id) => id,
            // A slider of the photo editor.
            Key::EditPart(id) => return self.edit_set_value(id, value),
            _ => return false,
        };
        match id {
            WidgetId::Seek => {
                let duration = self.view_duration();
                if duration <= 0.0 {
                    return false;
                }
                let t = value.clamp(0.0, duration);
                if self.cast_active() {
                    self.cast_seek_to(t);
                } else {
                    self.controller.seek_absolute(t);
                    self.s.borrow_mut().seek_shown = Some((t, Instant::now()));
                }
            }
            WidgetId::Volume if self.cast_active() => {
                self.cast_set_volume(value.clamp(0.0, lanterna_core::volume_limit(true)))
            }
            WidgetId::Volume if self.passthrough_volume_notice() => return false,
            WidgetId::Volume => {
                let v = value.clamp(0.0, lanterna_core::volume_limit(false)).round();
                self.controller.set_volume(v);
                // Like the keys and the wheel: a volume above zero unmutes.
                if lanterna_core::volume_unmutes(v, true) && self.controller.state().muted {
                    self.controller.set_muted(false);
                }
                self.osd(move || i18n::volume(v), theme::OSD_HOLD);
            }
            _ => return false,
        }
        self.sync_bar();
        true
    }
}
