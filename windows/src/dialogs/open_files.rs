//! Opening files: from the command line, other instances, the picker and drops.

use crate::app::App;
use crate::dialogs::{self, Buttons, PickKind};
use crate::strings::{self, Key};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use windows::Win32::Foundation::HWND;

pub(crate) fn ask_full_resolution(owner: HWND, answer: Sender<bool>, stop: Arc<AtomicBool>) {
    let owner = owner.0 as isize;
    let spawned = std::thread::Builder::new()
        .name("lanterna-open-confirm".into())
        .spawn(move || {
            let text = format!(
                "{}\n\n{}",
                strings::text(Key::Insta360FullQuestion),
                strings::text(Key::Insta360FullDetail),
            );
            let agreed = dialogs::ask_unless_stopped(
                HWND(owner as *mut _),
                &text,
                Buttons::FullResolution,
                &stop,
            );
            let _ = answer.send(agreed);
        });
    if let Err(e) = spawned {
        log::warn!("cannot start the full-resolution dialog thread: {e}");
    }
}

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
