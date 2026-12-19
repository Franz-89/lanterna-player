//! Stepping through the playlist.

use crate::app::App;
use lanterna_core::Repeat;
use crate::strings::Key;

impl App {
    pub(crate) fn can_step_file(&self, forward: bool) -> bool {
        self.folder.is_some_and(|(i, n)| self.repeat == Repeat::Folder || if forward { i + 1 < n } else { i > 0 })
    }

    pub(crate) fn step_file(&mut self, forward: bool, play: bool) {
        if !self.can_step_file(forward) {
            self.osd(if forward { Key::LastFile } else { Key::FirstFile });
            return;
        }
        self.cast_leave_for_new_file();
        self.clear_ab_loop();
        if self.win.audio {
            self.clear_cover();
        }
        self.engine.run("change file", move |p| {
            let changed = if forward { p.next_in_folder() } else { p.previous_in_folder() }?;
            if changed && play {
                // mpv pauses at EOF in keep-open mode, including when the shell advances.
                p.set_paused(false)?;
            }
            Ok(())
        });
    }
}
