//! Opening a file with the dialog.

use crate::app::state::Inner;
use crate::app::state::alive;
use crate::dialogs::{confirm, open};
use crate::i18n;
use adw::prelude::*;
use gtk::gio;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

/// The question about the Insta360 original that is on screen.
pub(crate) struct FullQuestion {
    dialog: adw::AlertDialog,
    /// The question was taken back: its closing answers nothing.
    withdrawn: Rc<Cell<bool>>,
}

impl Inner {
    /// Shows `dialog`, modal to the window, and hands the chosen local file to `chosen`. A file that is not on
    /// this computer's disk (sftp://, trash://) shows the `not_local` error; cancelling does nothing.
    pub(crate) fn pick_file(
        self: &Rc<Self>,
        dialog: gtk::FileDialog,
        chosen: impl FnOnce(&Rc<Self>, std::path::PathBuf) + 'static,
        not_local: fn() -> &'static str,
    ) {
        if std::mem::replace(&mut self.s.borrow_mut().dialog_open, true) {
            return;
        }
        let weak = Rc::downgrade(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            alive(&weak, |i| {
                i.s.borrow_mut().dialog_open = false;
                match result.map(|file| file.path()) {
                    Ok(Some(path)) => chosen(i, path),
                    Ok(None) => i.osd_error(move || not_local().to_owned()),
                    // Cancelled.
                    Err(_) => {}
                }
            })
        });
    }

    /// Like [`Inner::pick_file`], for any number of files; those that are not on this computer's
    /// disk show the error and the others are still handed over.
    pub(crate) fn pick_files(
        self: &Rc<Self>,
        dialog: gtk::FileDialog,
        chosen: impl FnOnce(&Rc<Self>, Vec<PathBuf>) + 'static,
        not_local: fn() -> &'static str,
    ) {
        if std::mem::replace(&mut self.s.borrow_mut().dialog_open, true) {
            return;
        }
        let weak = Rc::downgrade(self);
        dialog.open_multiple(Some(&self.window), gio::Cancellable::NONE, move |result| {
            alive(&weak, |i| {
                i.s.borrow_mut().dialog_open = false;
                // Cancelled.
                let Ok(files) = result else { return };
                let all = files.iter::<gio::File>().flatten().count();
                let paths: Vec<PathBuf> = files
                    .iter::<gio::File>()
                    .flatten()
                    .filter_map(|file| file.path())
                    .collect();
                if paths.len() < all {
                    i.osd_error(move || not_local().to_owned());
                }
                if !paths.is_empty() {
                    chosen(i, paths);
                }
            })
        });
    }

    /// Like [`Inner::pick_file`], for a folder.
    pub(crate) fn select_folder(
        self: &Rc<Self>,
        dialog: gtk::FileDialog,
        chosen: impl FnOnce(&Rc<Self>, PathBuf) + 'static,
        not_local: fn() -> &'static str,
    ) {
        if std::mem::replace(&mut self.s.borrow_mut().dialog_open, true) {
            return;
        }
        let weak = Rc::downgrade(self);
        dialog.select_folder(Some(&self.window), gio::Cancellable::NONE, move |result| {
            alive(&weak, |i| {
                i.s.borrow_mut().dialog_open = false;
                match result.map(|folder| folder.path()) {
                    Ok(Some(path)) => chosen(i, path),
                    Ok(None) => i.osd_error(move || not_local().to_owned()),
                    // Cancelled.
                    Err(_) => {}
                }
            })
        });
    }

    /// The open dialog, modal to the window; the chosen files open through the controller, several
    /// as one playlist in the order given. A file that is not on this computer's disk (sftp://,
    /// trash://) shows the error; the others still open.
    pub(crate) fn open_dialog(self: &Rc<Self>) {
        if std::mem::replace(&mut self.s.borrow_mut().dialog_open, true) {
            return;
        }
        let weak = Rc::downgrade(self);
        open::dialog().open_multiple(Some(&self.window), gio::Cancellable::NONE, move |result| {
            alive(&weak, |i| {
                i.s.borrow_mut().dialog_open = false;
                // Cancelled.
                let Ok(files) = result else { return };
                let all = files.iter::<gio::File>().flatten().count();
                let paths: Vec<PathBuf> = files
                    .iter::<gio::File>()
                    .flatten()
                    .filter_map(|file| file.path())
                    .collect();
                if paths.len() < all || all == 0 {
                    i.osd_error(move || i18n::error_open().to_owned());
                }
                if !paths.is_empty() {
                    i.after_editor(move |i| i.controller.open_paths(paths));
                }
            })
        });
    }

    /// The user opened an Insta360 preview that has a complete original: asks which to play.
    /// Nothing else acts behind the question; a newer open takes it back
    /// ([`Inner::withdraw_full_question`]), and so does closing the window, so the answer can
    /// never queue an open while the app quits. `original` is the file to play instead.
    pub(crate) fn ask_full_resolution(
        self: &Rc<Self>,
        serial: u64,
        mut paths: Vec<PathBuf>,
        index: usize,
        original: PathBuf,
    ) {
        // Another open came after this one, the window is closing, or a question is already up:
        // this one is void.
        if self.controller.open_serial() != serial
            || self.s.borrow().closing
            || self.s.borrow().full_question.is_some()
        {
            self.end_loading_request();
            return;
        }
        let withdrawn = Rc::new(Cell::new(false));
        let weak = Rc::downgrade(self);
        let flag = Rc::clone(&withdrawn);
        let dialog = confirm::ask_full_resolution(&self.window, move |full| {
            alive(&weak, |i| {
                if flag.get() {
                    return;
                }
                i.s.borrow_mut().full_question = None;
                if i.s.borrow().closing || i.controller.open_serial() != serial {
                    i.end_loading_request();
                    return;
                }
                if full {
                    paths[index] = original;
                }
                i.controller.open_resolved(std::mem::take(&mut paths));
            })
        });
        self.s.borrow_mut().full_question = Some(FullQuestion { dialog, withdrawn });
        // The pointer and the controls come back, also in full screen or PiP with them hidden.
        self.activity();
    }

    /// Takes the Insta360 question back, if it is on screen: something else is being opened, or
    /// the window is closing. The request it held stops counting as loading.
    pub(crate) fn withdraw_full_question(self: &Rc<Self>) {
        let Some(question) = self.s.borrow_mut().full_question.take() else {
            return;
        };
        question.withdrawn.set(true);
        question.dialog.force_close();
        self.end_loading_request();
    }
}
