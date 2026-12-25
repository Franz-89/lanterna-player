//! The text of the transcript to the clipboard and to a file.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use lanterna_core::panels::transcript::Notice;
use lanterna_core::transcript::lines::{Line, to_txt};
use lanterna_core::transcript::save::{self, Format, suggested_name};

use crate::app::state::{Inner, alive};
use crate::dialogs::open::{file_dialog, filter};
use crate::i18n;
use crate::platform::portal;

impl Inner {
    pub(crate) fn transcript_copy(self: &Rc<Self>) {
        let text = {
            let t = self.transcript.borrow();
            to_txt(t.controller.lines(), t.controller.shows_translations())
        };
        self.window.clipboard().set_text(&text);
        self.transcript_notice(Notice::Copied);
    }

    /// Asks where, then writes what the panel had when Save was pressed.
    pub(crate) fn transcript_save(self: &Rc<Self>) {
        let (media, lines, translations) = {
            let mut t = self.transcript.borrow_mut();
            if t.saving || !t.controller.can_save() {
                return;
            }
            let Some((_, media)) = &t.media else {
                return;
            };
            let media = PathBuf::from(&media.path);
            t.saving = true;
            let lines = t.controller.lines().to_vec();
            (media, lines, t.controller.shows_translations())
        };
        let text = filter("TXT", &[&["txt"]]);
        let subtitles = filter(i18n::subtitle_files(), &[&["srt"]]);
        let dialog = file_dialog("", &[&text, &subtitles]);
        dialog.set_initial_name(Some(&suggested_name(&media, Format::Txt)));
        // The folder of the audio.
        if let Some(folder) = media.parent().filter(|f| !f.as_os_str().is_empty()) {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let weak = Rc::downgrade(self);
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
            alive(&weak, |i| i.transcript_save_to(chosen, lines, translations));
        });
    }

    fn transcript_save_to(
        self: &Rc<Self>,
        chosen: Result<gio::File, glib::Error>,
        lines: Vec<Line>,
        translations: bool,
    ) {
        self.transcript.borrow_mut().saving = false;
        let path = match chosen {
            Ok(file) => file.path(),
            Err(e) if e.matches(gtk::DialogError::Dismissed) => return,
            Err(e) if e.matches(gtk::DialogError::Cancelled) => return,
            Err(e) => {
                log::warn!("cannot choose where to save the transcript: {e}");
                None
            }
        };
        let saved = path.is_some_and(|path| {
            write(&path, &lines, translations)
                .inspect_err(|e| log::warn!("cannot save the transcript: {e}"))
                .is_ok()
        });
        self.transcript_notice(if saved {
            Notice::Saved
        } else {
            Notice::SaveFailed
        });
    }
}

/// A path lent by the document portal is a view of the one file chosen: a temporary file written
/// beside it stays private to the portal, so that one is written in place.
fn write(path: &Path, lines: &[Line], translations: bool) -> std::io::Result<()> {
    if portal::is_document(path) {
        save::save_in_place(path, lines, translations)
    } else {
        save::save(path, lines, translations)
    }
}
