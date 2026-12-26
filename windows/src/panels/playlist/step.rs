//! Stepping through the playlist.

use crate::app::App;
use crate::strings::Key;
use crate::video::engine::step_outcome;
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
        // The file that is going must not take more commands (the phone's) until the new one has
        // loaded or nothing loads.
        self.stepping = true;
        let events = std::sync::Arc::clone(&self.events);
        self.engine.run("change file", move |p| {
            let moved = if forward {
                p.next_in_folder()
            } else {
                p.previous_in_folder()
            };
            if let Some(event) = step_outcome(&moved) {
                events.push(event);
            }
            if moved? && play {
                // mpv pauses at EOF in keep-open mode, including when the shell advances.
                p.set_paused(false)?;
            }
            Ok(())
        });
    }
}
