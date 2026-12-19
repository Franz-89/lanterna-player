//! Opening a file with the dialog.

use crate::app::state::Inner;
use crate::app::state::alive;
use crate::dialogs::open;
use crate::i18n;
use adw::prelude::*;
use gtk::gio;
use std::rc::Rc;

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
}
