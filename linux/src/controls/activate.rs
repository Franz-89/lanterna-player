//! Activating a control of the bar.

use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::input::Command;
use crate::panels::gear::GearPage;
use adw::prelude::*;
use std::rc::Rc;

impl Inner {
    pub(crate) fn activate(self: &Rc<Self>, id: WidgetId) {
        match id {
            WidgetId::PlayPause => self.toggle_pause_or_cast(),
            // While casting, the new file ends the cast when it loads (`cast_file_loaded`); at the
            // edge of the folder nothing opens and the cast goes on.
            WidgetId::Previous | WidgetId::Next
                if self.leave_editor_for(move |i| i.activate(id)) => {}
            WidgetId::Previous => self.controller.previous_in_folder(),
            WidgetId::Next => self.controller.next_in_folder(),
            WidgetId::Cast => self.cast_button_pressed(),
            WidgetId::Mute if self.cast_command(Command::ToggleMute) => {}
            WidgetId::Mute => self.toggle_mute_with_osd(),
            WidgetId::Subtitles => self.toggle_subtitles(),
            WidgetId::Transcript => self.toggle_transcript_panel(),
            WidgetId::Fullscreen => self.toggle_fullscreen(),
            WidgetId::Settings => self.toggle_gear(GearPage::Root),
            WidgetId::Pip => self.toggle_pip(),
            WidgetId::Elapsed | WidgetId::Total => {
                {
                    let mut s = self.s.borrow_mut();
                    s.show_remaining = !s.show_remaining;
                }
                self.sync_bar();
            }
            WidgetId::Zoom => self.execute(Command::ImageToggleActualSize),
            WidgetId::Rotate => self.execute(Command::RotateStep(1)),
            WidgetId::Edit => self.execute(Command::EditPicture),
            WidgetId::Motion => self.execute(Command::ToggleMotion),
            WidgetId::Slideshow => self.execute(Command::ToggleSlideshow),
            WidgetId::Info => self.execute(Command::ShowImageInfo),
            WidgetId::ResetView => self.execute(Command::ModelResetView),
            WidgetId::Turntable => self.execute(Command::ToggleTurntable),
            WidgetId::Wireframe => self.execute(Command::ToggleWireframe),
            WidgetId::Skip => self.skip_now(),
            WidgetId::NextPlay => self.next_play_now(),
            WidgetId::Restore => self.leave_pip(),
            WidgetId::Close => self.window.close(),
            WidgetId::Seek | WidgetId::Volume => {}
            // The empty window has widgets of its own.
            WidgetId::OpenFile | WidgetId::Convert | WidgetId::Recent(_) => {}
        }
    }
}
