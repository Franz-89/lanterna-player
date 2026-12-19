//! Activating a control of the bar.

use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::input::Command;
use crate::{i18n, theme};
use adw::prelude::*;
use std::rc::Rc;

impl Inner {
    pub(crate) fn activate(self: &Rc<Self>, id: WidgetId) {
        match id {
            WidgetId::PlayPause => self.toggle_pause_or_cast(),
            // While casting, the new file ends the cast when it loads (`cast_file_loaded`); at the
            // edge of the folder nothing opens and the cast goes on.
            WidgetId::Previous => self.controller.previous_in_folder(),
            WidgetId::Next => self.controller.next_in_folder(),
            WidgetId::Cast => self.cast_button_pressed(),
            WidgetId::Mute if self.cast_command(Command::ToggleMute) => {}
            WidgetId::Mute => {
                self.controller.toggle_mute();
                let muted = self.controller.state().muted;
                self.osd(
                    move || {
                        if muted {
                            i18n::muted().to_owned()
                        } else {
                            i18n::unmuted().to_owned()
                        }
                    },
                    theme::OSD_HOLD,
                );
            }
            WidgetId::Subtitles => self.toggle_subtitles(),
            WidgetId::Fullscreen => {
                if self.window.is_fullscreen() {
                    self.window.unfullscreen();
                } else {
                    self.window.fullscreen();
                }
            }
            WidgetId::Total => {
                {
                    let mut s = self.s.borrow_mut();
                    s.show_remaining = !s.show_remaining;
                }
                self.sync_bar();
            }
            WidgetId::Restore => self.leave_pip(),
            WidgetId::Close => self.window.close(),
            WidgetId::Elapsed | WidgetId::Seek | WidgetId::Volume => {}
        }
    }
}
