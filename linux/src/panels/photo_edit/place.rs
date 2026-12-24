//! Where a copy goes when it cannot be written beside the picture: the system's save dialog. Inside the Flatpak it
//! goes through the portal, which lets the app write the one file the user chose.

use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;
use lanterna_core::image::save::{CopyProposal, OutputFormat};
use lanterna_core::panels::photo_edit::SessionId;

use crate::app::state::{Inner, alive};
use crate::dialogs::open;
use crate::input::text_of;

impl Inner {
    /// Asks where the copy of session `session` goes. The panel waits for the save meanwhile.
    pub(super) fn ask_copy_place(self: &Rc<Self>, session: SessionId, proposal: CopyProposal) {
        if std::mem::replace(&mut self.s.borrow_mut().dialog_open, true) {
            self.edit_do(|flow, panel| ((), flow.save_dropped(panel)));
            return;
        }
        let cancellable = gio::Cancellable::new();
        if let Some(editing) = self.photo_edit.borrow_mut().open.as_mut() {
            editing.choosing = Some(cancellable.clone());
        }
        let name = match proposal.format {
            OutputFormat::Jpeg => "JPEG",
            OutputFormat::Png => "PNG",
        };
        let filter = open::filter(name, &[proposal.format.extensions()]);
        let dialog = open::file_dialog(text_of("edit_save_copy"), &[&filter]);
        if let Some(folder) = &proposal.folder {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        dialog.set_initial_name(Some(&proposal.name.to_string_lossy()));
        let weak = Rc::downgrade(self);
        dialog.save(Some(&self.window), Some(&cancellable), move |result| {
            alive(&weak, |i| {
                i.s.borrow_mut().dialog_open = false;
                // The editor may be gone, or another one open.
                if !i.is_session(session) {
                    return;
                }
                if let Some(editing) = i.photo_edit.borrow_mut().open.as_mut() {
                    editing.choosing = None;
                }
                let target = match result {
                    Ok(file) => {
                        let path = file.path();
                        if path.is_none() {
                            // A place with no path (a network address): nothing can be written there.
                            let text = text_of("edit_error_not_writable");
                            i.osd_error(move || text.to_owned());
                        }
                        path
                    }
                    Err(e) => {
                        if !e.matches(gtk::DialogError::Dismissed) {
                            log::warn!("the save dialog failed: {e}");
                        }
                        None
                    }
                };
                i.edit_do(|flow, panel| {
                    let todo = match target {
                        Some(target) => flow.save_to(target),
                        None => flow.save_dropped(panel),
                    };
                    ((), todo)
                });
            })
        });
    }
}
