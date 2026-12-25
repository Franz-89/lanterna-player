//! The keyboard on the side panels.

use super::*;

impl Inner {
    // ------------------------------------------------------------------ keyboard

    /// Keys the open panel consumes; everything else keeps its normal meaning. Returns true when used.
    pub(crate) fn panel_key(
        self: &Rc<Self>,
        key: gdk::Key,
        keycode: u32,
        state: gdk::ModifierType,
        repeat: bool,
    ) -> bool {
        if self.editing() {
            return self.edit_key(key, keycode, state, repeat);
        }
        let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
        let alt = state.contains(gdk::ModifierType::ALT_MASK);
        if ctrl && !alt && crate::input::commands::to_key(key, keycode) == Some(Key::Char(',')) {
            // On the settings it closes them, on the about panel the settings take the slot over.
            self.toggle_settings();
            return true;
        }
        // The gear panel takes Escape for itself: it steps back a page before it closes.
        if !ctrl && !alt && self.gear_showing() {
            return self.gear_key(key, shift, repeat);
        }
        if key == gdk::Key::Escape {
            self.close_panel();
            return true;
        }
        if ctrl || alt {
            return false;
        }
        if self.convert_showing() {
            return self.convert_key(key, shift, repeat);
        }
        if self
            .layer
            .read(|m| matches!(m.panel, Some(Panel::Playlist(_))))
        {
            return self.playlist_key(key, shift, repeat);
        }
        let scroll = match key {
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => Some(Scroll::Page(-1)),
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => Some(Scroll::Page(1)),
            gdk::Key::Home | gdk::Key::KP_Home => Some(Scroll::Home),
            gdk::Key::End | gdk::Key::KP_End => Some(Scroll::End),
            _ => None,
        };
        if let Some(scroll) = scroll {
            self.layer.with(|m| match &mut m.panel {
                Some(Panel::About(a)) => a.scroll_key(scroll),
                Some(Panel::Shortcuts(s)) => s.scroll_key(scroll),
                Some(Panel::Playlist(_) | Panel::Gear(_) | Panel::Edit(_) | Panel::Convert(_)) => {}
                Some(Panel::Settings(s)) => s.scroll_key(scroll),
                None => {}
            });
            self.layer.queue_draw();
            return true;
        }
        let key = match key {
            gdk::Key::Tab => PanelKey::Tab { backwards: shift },
            gdk::Key::ISO_Left_Tab => PanelKey::Tab { backwards: true },
            gdk::Key::Left | gdk::Key::KP_Left => PanelKey::Left,
            gdk::Key::Right | gdk::Key::KP_Right => PanelKey::Right,
            gdk::Key::Up | gdk::Key::KP_Up => PanelKey::Up,
            gdk::Key::Down | gdk::Key::KP_Down => PanelKey::Down,
            gdk::Key::space | gdk::Key::Return | gdk::Key::KP_Enter => PanelKey::Activate,
            _ => return false,
        };
        // No row of the picture information takes them: they step to another picture.
        if matches!(key, PanelKey::Left | PanelKey::Right) && self.image_info_showing() {
            return false;
        }
        enum Reported {
            Settings(settings::Outcome),
            About(about::Outcome),
            Shortcuts(shortcuts::Outcome),
        }
        let reported = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) => Some(Reported::Settings(s.key(key))),
            Some(Panel::About(a)) => Some(Reported::About(a.key(key))),
            Some(Panel::Shortcuts(s)) => Some(Reported::Shortcuts(s.key(key))),
            Some(Panel::Playlist(_) | Panel::Gear(_) | Panel::Edit(_) | Panel::Convert(_))
            | None => None,
        });
        match reported {
            Some(Reported::Settings(outcome)) => self.settings_outcome(outcome),
            Some(Reported::About(outcome)) => self.about_outcome(outcome),
            Some(Reported::Shortcuts(outcome)) => self.shortcuts_outcome(outcome),
            None => {}
        }
        self.layer.queue_draw();
        true
    }
}
