//! Opening a file with the dialog.

use crate::app::state::Inner;
use crate::app::state::alive;
use crate::dialogs::open;
use crate::i18n;
use adw::prelude::*;
use gtk::gio;
use std::rc::Rc;

impl Inner {
    /// The open dialog, modal to the window; the chosen file opens through the controller.
    pub(crate) fn open_dialog(self: &Rc<Self>) {
        if std::mem::replace(&mut self.s.borrow_mut().dialog_open, true) {
            return;
        }
        let weak = Rc::downgrade(self);
        open::dialog().open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            alive(&weak, |i| {
                i.s.borrow_mut().dialog_open = false;
                match result.map(|file| file.path()) {
                    Ok(Some(path)) => i.controller.open(path),
                    // A file that is not on this computer's disk (sftp://, trash://): nothing to play.
                    Ok(None) => i.osd_error(|| i18n::error_open().to_owned()),
                    // Cancelled.
                    Err(_) => {}
                }
            })
        });
    }
}
