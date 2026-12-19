//! Opening files: from the command line, other instances, the picker and drops.

use crate::app::App;
use crate::dialogs::{self, PickKind};
use std::path::PathBuf;

impl App {
    pub fn open_path(&mut self, path: PathBuf) {
        self.open_paths(vec![path]);
    }

    pub fn open_paths(&mut self, paths: Vec<PathBuf>) {
        self.open_paths_from(paths, false);
    }

    /// Like [`App::open_paths`] for a selection handed over by another process, which joins the
    /// previous one when they arrive in a burst.
    pub fn open_external_paths(&mut self, paths: Vec<PathBuf>) {
        self.open_paths_from(paths, true);
    }

    fn open_paths_from(&mut self, paths: Vec<PathBuf>, external: bool) {
        self.cancel_recent_resume();
        self.stop_recent_thumbs();
        self.focus_clear();
        // A TV playing the old file keeps playing until the new file has loaded (`cast_file_loaded`), so a
        // refused open does not drop the cast.
        if self.win.audio {
            self.clear_cover();
        }
        self.loading = true;
        self.translate_loading();
        self.auto_show_subtitles();
        crate::speech::file_changed();
        self.clear_ab_loop();
        self.dirty_empty = true;
        self.with_ui(|ui| ui.set_empty_visible(false));
        if external {
            self.engine.open_external(paths);
        } else {
            self.engine.open(paths);
        }
        self.show_controls();
        self.flush();
    }

    pub fn on_file_picked(&mut self) {
        match dialogs::take_picked() {
            Some((PickKind::Media, paths)) => self.open_paths(paths),
            Some((PickKind::Subtitles, paths)) => {
                if let Some(p) = paths.into_iter().next() {
                    self.load_subtitles(p)
                }
            }
            None => {}
        }
    }
}
