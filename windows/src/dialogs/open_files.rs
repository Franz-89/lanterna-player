//! Opening files: from the command line, other instances, the picker and drops.

use crate::app::App;
use crate::controls::osd::Osd;
use crate::dialogs::{self, Buttons, PickKind};
use crate::platform::clipboard;
use crate::strings::{self, Key};
use crate::video::engine::CoreEvent;
use lanterna_core::media::address;
use lanterna_core::media::profile::Artwork;
use std::panic::catch_unwind;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use windows::Win32::Foundation::{E_FAIL, HWND};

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
    pub(crate) fn prompt_address(&mut self) {
        if self.address_dialog_open {
            return;
        }
        let owner = self.hwnd.0 as isize;
        let events = Arc::clone(&self.events);
        match std::thread::Builder::new()
            .name("lanterna-address-dialog".into())
            .spawn(move || {
                let picked = catch_unwind(|| dialogs::confirm::address(HWND(owner as *mut _)))
                    .unwrap_or_else(|_| Err(E_FAIL.into()));
                events.push(CoreEvent::AddressPicked(picked));
            }) {
            Ok(_) => self.address_dialog_open = true,
            Err(e) => {
                log::warn!("cannot start address dialog: {e}");
                self.osd(Osd::error(Key::AddressFailed));
            }
        }
    }

    pub(crate) fn on_address_picked(&mut self, picked: windows::core::Result<Option<String>>) {
        self.address_dialog_open = false;
        match picked {
            Ok(Some(input)) => self.open_address_input(&input),
            Ok(None) => {}
            Err(e) => {
                log::warn!("cannot show address dialog: {e}");
                self.osd(Osd::error(Key::AddressFailed));
            }
        }
    }

    pub(crate) fn paste_address(&mut self) {
        if let Ok(input) = clipboard::read(self.hwnd) {
            self.open_address_input(&input);
        }
    }

    fn open_address_input(&mut self, input: &str) {
        if let Ok(url) = address::parse(input) {
            if !self.editing() {
                self.close_settings();
            }
            self.open_path(PathBuf::from(url));
        } else {
            self.osd(Osd::error(Key::AddressInvalid));
        }
    }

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
        if self.editing() {
            self.leave_editor_for(move |app| app.open_paths_from(paths, external));
            return;
        }
        self.cancel_photo_edit_opening();
        // Whoever opens a file is awake: no suspend or shut down after it.
        self.end_countdown_cancelled("another file was requested");
        self.cancel_recent_resume();
        self.stop_recent_thumbs();
        self.loading = true;
        self.speech_opening();
        if self.gear_open {
            self.close_settings();
        }
        self.focus_clear();
        // A TV playing the old file keeps playing until the new file has loaded (`cast_file_loaded`), so a
        // refused open does not drop the cast.
        if self.profile.artwork == Artwork::Cover {
            self.clear_cover();
        }
        self.cancel_subtitle_sync(false);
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

    /// Dropped files go into the list of the conversion panel when they land on it, else they open.
    pub fn files_dropped(&mut self, paths: Vec<PathBuf>, x: i32, y: i32) {
        if !self.convert_drop(&paths, x, y) {
            self.open_paths(paths);
        }
    }

    pub fn on_file_picked(&mut self) {
        match dialogs::take_picked() {
            Some((PickKind::Media, paths)) => self.open_paths(paths),
            Some((PickKind::Subtitles, paths)) => {
                if let Some(p) = paths.into_iter().next() {
                    self.load_subtitles(p)
                }
            }
            Some((PickKind::Lut, paths)) => {
                if let (Some(path), Some(load)) = (paths.into_iter().next(), self.lut_target.take())
                {
                    self.set_log_colors_for(
                        load,
                        lanterna_core::media::log_video::LogColors::Lut(path),
                    );
                }
            }
            Some((
                kind @ (PickKind::ConvertFiles | PickKind::ConvertFolder | PickKind::ConvertTarget),
                paths,
            )) => self.convert_picked(kind, paths),
            None => {}
        }
    }
}
