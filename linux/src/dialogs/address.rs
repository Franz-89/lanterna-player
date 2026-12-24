//! Opening a network address: the dialog that asks for one and the paste of a copied one.

use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;
use lanterna_core::media::address;

use crate::app::state::{Inner, alive};
use crate::i18n::{self, Key};

/// The text that the player opens for what the user typed or copied: a direct HTTP or HTTPS
/// address, trimmed. Anything else (another scheme, spaces inside, no host) gives `None`.
pub fn address_to_open(input: &str) -> Option<PathBuf> {
    address::parse(input).ok().map(PathBuf::from)
}

impl Inner {
    /// Ctrl+L and Open ▸ Address…: asks for an address and opens it.
    pub(crate) fn address_dialog(self: &Rc<Self>) {
        if self.dialog_blocks_keys() {
            return;
        }
        self.s.borrow_mut().dialog_open = true;
        // A clipboard answer still on its way must not replace what this dialog opens.
        self.controller.bump_open_serial();
        let prompt = i18n::text(Key::AddressPrompt);
        let dialog = adw::AlertDialog::new(None, Some(prompt));
        let entry = gtk::Entry::builder()
            .activates_default(true)
            .width_chars(40)
            .input_purpose(gtk::InputPurpose::Url)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label(prompt)]);
        dialog.set_extra_child(Some(&entry));
        dialog.add_responses(&[
            ("cancel", i18n::text(Key::SetupCancel)),
            ("open", i18n::text(Key::AddressOpen)),
        ]);
        dialog.set_response_appearance("open", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("open"));
        dialog.set_close_response("cancel");
        // The typing starts in the box, not in the window behind the dialog.
        dialog.set_focus(Some(&entry));
        let weak = Rc::downgrade(self);
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            move |response| {
                alive(&weak, |i| {
                    i.s.borrow_mut().dialog_open = false;
                    if response == "open" {
                        i.open_address_input(entry.text().as_str());
                    }
                })
            },
        );
    }

    /// Ctrl+V: opens the address on the clipboard. The clipboard is read without blocking; text
    /// that is not an address shows the same notice as a bad one typed in the dialog.
    pub(crate) fn paste_address(self: &Rc<Self>) {
        if self.dialog_blocks_keys() {
            return;
        }
        // The answer counts only if nothing else asked for a file (an open, the dialog, another
        // paste) while the clipboard was being read.
        let serial = self.controller.bump_open_serial();
        let weak = Rc::downgrade(self);
        self.window
            .clipboard()
            .read_text_async(gio::Cancellable::NONE, move |text| {
                alive(&weak, |i| {
                    if i.controller.open_serial() != serial || i.dialog_blocks_keys() {
                        return;
                    }
                    // Nothing, or something that is not text, on the clipboard: nothing to open.
                    if let Ok(Some(text)) = text {
                        i.open_address_input(text.as_str());
                    }
                })
            });
    }

    /// A dialog is on screen (ours or the portal's): the window behind takes no commands.
    pub(crate) fn dialog_blocks_keys(&self) -> bool {
        self.s.borrow().dialog_open
            || self.s.borrow().full_question.is_some()
            || self.window.visible_dialog().is_some()
    }

    /// Opens `input` when it is an address the player accepts; otherwise says so. Side panels
    /// close, as they do when a file opens from the picker.
    pub(crate) fn open_address_input(self: &Rc<Self>, input: &str) {
        match address_to_open(input) {
            Some(path) => self.after_editor(move |i| {
                i.close_panel();
                i.close_gear();
                i.controller.open(path);
            }),
            None => self.osd_error(|| i18n::text(Key::AddressInvalid).to_owned()),
        }
    }
}

#[cfg(test)]
mod tests;
