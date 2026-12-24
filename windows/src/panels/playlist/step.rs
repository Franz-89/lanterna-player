//! Stepping through the playlist.

use crate::app::App;
use crate::strings::Key;
use lanterna_core::media::profile::Artwork;

impl App {
    pub(crate) fn can_step_file(&self, forward: bool) -> bool {
        lanterna_core::library::playlist::can_step(self.folder, forward, self.repeat)
    }

    pub(crate) fn step_file(&mut self, forward: bool, play: bool) {
        if !self.can_step_file(forward) {
            self.osd(if forward {
                Key::LastFile
            } else {
                Key::FirstFile
            });
            return;
        }
        if self.leave_editor_for(move |app| app.step_file(forward, play)) {
            return;
        }
        self.clear_ab_loop();
        if self.profile.artwork == Artwork::Cover {
            self.clear_cover();
        }
        self.engine.run("change file", move |p| {
            let changed = if forward {
                p.next_in_folder()
            } else {
                p.previous_in_folder()
            }?;
            if changed && play {
                // mpv pauses at EOF in keep-open mode, including when the shell advances.
                p.set_paused(false)?;
            }
            Ok(())
        });
    }
}
