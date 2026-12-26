//! The text of the transcript to the clipboard and to a file. The save dialog and the write are on a
//! thread of their own, which reports back through the events of the window.

use std::path::Path;
use std::sync::Arc;

use lanterna_core::panels::transcript::Notice;
use lanterna_core::transcript::lines::to_txt;
use lanterna_core::transcript::save::{self, Format, suggested_name};
use windows::Win32::Foundation::HWND;

use crate::app::App;
use crate::dialogs::picker;
use crate::platform::clipboard;
use crate::strings;
use crate::video::engine::CoreEvent;

/// The folder of the file, where its text is offered to be saved.
pub(super) fn folder_of(media: &Path) -> Option<&Path> {
    media
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
}

impl App {
    pub(crate) fn transcript_copy(&mut self) {
        let controller = &self.transcript.controller;
        let text = to_txt(controller.lines(), controller.shows_translations());
        let notice = match clipboard::write(self.hwnd, &text) {
            Ok(()) => Notice::Copied,
            Err(e) => {
                log::warn!("cannot copy the transcript: {e}");
                Notice::CopyFailed
            }
        };
        self.transcript_notice(notice);
    }

    /// Asks where, then writes what the panel had when Save was pressed.
    pub(crate) fn transcript_save(&mut self) {
        let Some((_, media)) = &self.transcript.media else {
            return;
        };
        if self.transcript.saving || !self.transcript.controller.can_save() {
            return;
        }
        let name = suggested_name(Path::new(&media.path), Format::Txt);
        let folder = folder_of(Path::new(&media.path)).map(Path::to_path_buf);
        let lines = self.transcript.controller.lines().to_vec();
        let translations = self.transcript.controller.shows_translations();
        let (events, owner) = (Arc::clone(&self.events), self.hwnd.0 as isize);
        let spawned = std::thread::Builder::new()
            .name("lanterna-transcript-save".into())
            .spawn(move || {
                let filters = [("TXT", "*.txt"), (strings::subtitle_files(), "*.srt")];
                let owner = HWND(owner as *mut _);
                let chosen = picker::save_file(owner, folder.as_deref(), &name, &filters);
                let saved = chosen.map(|path| {
                    save::save(&path, &lines, translations)
                        .inspect_err(|e| log::warn!("cannot save the transcript: {e}"))
                        .is_ok()
                });
                events.push(CoreEvent::TranscriptSaved(saved));
            });
        match spawned {
            Ok(_) => self.transcript.saving = true,
            Err(e) => {
                log::warn!("cannot start the save dialog: {e}");
                self.transcript_notice(Notice::SaveFailed);
            }
        }
    }

    /// The save thread is done; `None` when the dialog was cancelled.
    pub(crate) fn on_transcript_saved(&mut self, saved: Option<bool>) {
        self.transcript.saving = false;
        if let Some(saved) = saved {
            self.transcript_notice(if saved {
                Notice::Saved
            } else {
                Notice::SaveFailed
            });
        }
    }
}
