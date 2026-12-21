//! Opening a file with the dialog.

use crate::app::state::Inner;
use crate::app::state::alive;
use crate::dialogs::{confirm, open};
use crate::i18n;
use adw::prelude::*;
use gtk::gio;
use lanterna_core::video360::insta360::full_resolution_for_lrv;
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

    /// The open dialog, modal to the window; the chosen file opens through the controller.
    pub(crate) fn open_dialog(self: &Rc<Self>) {
        self.pick_file(
            open::dialog(),
            |i, path| i.controller.open(path),
            i18n::error_open,
        );
    }

    /// The user opened an Insta360 preview that has a complete original: asks which to play.
    /// Nothing else acts behind the question; a newer open or load takes it back
    /// ([`Inner::withdraw_full_question`]); closing the window leaves nothing opened.
    pub(crate) fn ask_full_resolution(
        self: &Rc<Self>,
        serial: u64,
        mut paths: Vec<PathBuf>,
        index: usize,
    ) {
        // Another open came after this one, or one question is already up: this one is void.
        if self.controller.open_serial() != serial || self.s.borrow().full_question.is_some() {
            self.controller.drop_open_request();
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
                {
                    let mut s = i.s.borrow_mut();
                    s.dialog_open = false;
                    s.full_question = None;
                }
                if !i.window.is_visible() || i.controller.open_serial() != serial {
                    i.controller.drop_open_request();
                    return;
                }
                if full && let Some(original) = full_resolution_for_lrv(&paths[index]) {
                    paths[index] = original;
                }
                i.controller.open_resolved(std::mem::take(&mut paths));
            })
        });
        let mut s = self.s.borrow_mut();
        s.dialog_open = true;
        s.full_question = Some(FullQuestion { dialog, withdrawn });
    }

    /// Takes the Insta360 question back, if it is on screen: something else is being opened.
    pub(crate) fn withdraw_full_question(&self) {
        let Some(question) = self.s.borrow_mut().full_question.take() else {
            return;
        };
        self.s.borrow_mut().dialog_open = false;
        question.withdrawn.set(true);
        question.dialog.force_close();
        self.controller.drop_open_request();
    }
}
