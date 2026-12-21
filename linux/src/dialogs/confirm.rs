//! Confirmation dialogs: a question with two answers, in the app's own dark look (the whole app
//! runs with the dark style forced, so an `AdwAlertDialog` is dark like the panels; the system's
//! light message box is never used). The Windows counterpart is `windows/src/dialogs/confirm.rs`.
//!
//! Linux has no firewall prompt; the questions are the download of the speech components, the
//! deletion of the speech models and the notices of the subtitle translation.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::i18n;
use crate::i18n::Key;

/// The answers a question offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Buttons {
    /// "OK" and "Cancel": the first is the main action.
    OkCancel,
    /// "Download" and "Cancel".
    Download,
    /// "Yes" and "No".
    YesNo,
    /// "Yes, translate" and "No": the question of the automatic translation.
    Translate,
    /// "Delete the model" and "Keep it".
    DeleteKeep,
    /// "Play at full resolution" and "Keep the preview": the question of an Insta360 preview.
    FullResolution,
}

impl Buttons {
    /// The labels of the main answer and of the refusal, in the interface language.
    pub fn labels(self) -> (&'static str, &'static str) {
        let (accept, refuse) = match self {
            Buttons::OkCancel => (Key::DialogOk, Key::SetupCancel),
            Buttons::YesNo => (Key::SettingYes, Key::SettingNo),
            Buttons::Download => (Key::SpeechDownloadButton, Key::SetupCancel),
            Buttons::Translate => (Key::TranslateAskYes, Key::TranslateAskNo),
            Buttons::DeleteKeep => (Key::TranslationDeleteModel, Key::TranslationKeepModel),
            Buttons::FullResolution => (Key::Insta360PlayFull, Key::Insta360KeepPreview),
        };
        (i18n::text(accept), i18n::text(refuse))
    }
}

/// Asks `text` over `parent`'s window; `answer` gets true for the main answer and false for the
/// refusal (the second button, Esc, or closing the dialog). Enter picks the main answer.
pub fn ask(
    parent: &impl IsA<gtk::Widget>,
    text: &str,
    buttons: Buttons,
    answer: impl FnOnce(bool) + 'static,
) {
    present(
        parent,
        adw::AlertDialog::new(None, Some(text)),
        buttons,
        answer,
    );
}

/// Asks whether to play the original of the Insta360 preview the user opened, over `parent`'s
/// window; `answer` gets true for "Play at full resolution" (the default) and false for "Keep the
/// preview", Esc or a close. The returned dialog may be closed by the application (`force_close`)
/// when something else is opened meanwhile.
pub fn ask_full_resolution(
    parent: &impl IsA<gtk::Widget>,
    answer: impl FnOnce(bool) + 'static,
) -> adw::AlertDialog {
    let text = format!(
        "{}\n\n{}",
        i18n::text(Key::Insta360FullQuestion),
        i18n::text(Key::Insta360FullDetail)
    );
    let dialog = adw::AlertDialog::new(None, Some(&text));
    let (accept, refuse) = Buttons::FullResolution.labels();
    dialog.add_responses(&[("refuse", refuse), ("accept", accept)]);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("accept"));
    dialog.set_close_response("refuse");
    dialog
        .clone()
        .choose(Some(parent), gio::Cancellable::NONE, move |response| {
            answer(response == "accept")
        });
    dialog
}

/// How the question before suspending or shutting down was answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerChoice {
    /// "Do it now".
    Now,
    /// The Cancel button.
    Cancel,
    /// Esc, or the dialog was closed by the application.
    Closed,
}

/// Asks `text` over `parent`'s window with Cancel as the default answer and "Do it now" as the
/// second one. The returned dialog may be closed by the application (`force_close`) when time runs
/// out, and its text may change while it is open.
pub fn ask_power(
    parent: &impl IsA<gtk::Widget>,
    text: &str,
    answer: impl FnOnce(PowerChoice) + 'static,
) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::new(None, Some(text));
    dialog.add_responses(&[
        ("cancel", i18n::text(Key::SetupCancel)),
        ("now", i18n::text(Key::SleepNow)),
    ]);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("closed");
    dialog
        .clone()
        .choose(Some(parent), gio::Cancellable::NONE, move |response| {
            answer(match response.as_str() {
                "now" => PowerChoice::Now,
                "cancel" => PowerChoice::Cancel,
                _ => PowerChoice::Closed,
            });
        });
    dialog
}

/// Like [`ask`], with `link` (an address inside `text`) clickable in the body.
pub fn ask_linked(
    parent: &impl IsA<gtk::Widget>,
    text: &str,
    link: &str,
    buttons: Buttons,
    answer: impl FnOnce(bool) + 'static,
) {
    let dialog = adw::AlertDialog::new(None, None);
    dialog.set_body_use_markup(true);
    dialog.set_body(&linked_markup(text, link));
    present(parent, dialog, buttons, answer);
}

/// How often a question that the application may take back looks at the flag that says so.
const WITHDRAW_POLL: Duration = Duration::from_millis(150);

/// Like [`ask`], with a check box labelled `check` under the text; `answer` gets the answer and
/// whether the box was ticked. The dialog closes by itself (as a refusal) soon after `withdraw` is
/// set: the caller reads the flag to tell that from a refusal of the user.
pub fn ask_with_check(
    parent: &impl IsA<gtk::Widget>,
    text: &str,
    check: &str,
    buttons: Buttons,
    withdraw: Arc<AtomicBool>,
    answer: impl FnOnce(bool, bool) + 'static,
) {
    let dialog = adw::AlertDialog::new(None, Some(text));
    let tick = gtk::CheckButton::with_label(check);
    tick.set_halign(gtk::Align::Center);
    dialog.set_extra_child(Some(&tick));
    let (accept, refuse) = buttons.labels();
    dialog.add_responses(&[("refuse", refuse), ("accept", accept)]);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("accept"));
    dialog.set_close_response("refuse");
    let open = Rc::new(Cell::new(true));
    {
        let (dialog, open) = (dialog.clone(), Rc::clone(&open));
        glib::timeout_add_local(WITHDRAW_POLL, move || {
            if !open.get() {
                return glib::ControlFlow::Break;
            }
            if withdraw.load(Ordering::SeqCst) {
                dialog.force_close();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }
    dialog.choose(Some(parent), gio::Cancellable::NONE, move |response| {
        open.set(false);
        answer(response == "accept", tick.is_active());
    });
}

/// `text` as Pango markup, with every occurrence of `link` turned into a link to it. All the rest is
/// escaped, so a folder name with `<` or `&` in it cannot break the markup.
pub fn linked_markup(text: &str, link: &str) -> String {
    let escaped = gtk::glib::markup_escape_text(text).to_string();
    let target = gtk::glib::markup_escape_text(link).to_string();
    if target.is_empty() {
        return escaped;
    }
    escaped.replace(&target, &format!("<a href=\"{target}\">{target}</a>"))
}

fn present(
    parent: &impl IsA<gtk::Widget>,
    dialog: adw::AlertDialog,
    buttons: Buttons,
    answer: impl FnOnce(bool) + 'static,
) {
    let (accept, refuse) = buttons.labels();
    dialog.add_responses(&[("refuse", refuse), ("accept", accept)]);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("accept"));
    dialog.set_close_response("refuse");
    dialog.choose(Some(parent), gio::Cancellable::NONE, move |response| {
        answer(response == "accept");
    });
}

#[cfg(test)]
mod tests;
