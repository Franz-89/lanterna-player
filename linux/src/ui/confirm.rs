//! Confirmation dialogs: a question with two answers, in the app's own dark look (the whole app
//! runs with the dark style forced, so an `AdwAlertDialog` is dark like the panels; the system's
//! light message box is never used). The Windows counterpart is `windows/src/confirm.rs`.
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

use crate::strings::{self, Key};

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
        };
        (strings::text(accept), strings::text(refuse))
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
mod tests {
    use super::*;

    #[test]
    fn the_download_question_offers_download_and_cancel() {
        strings::set_language(strings::Lang::En);
        assert_eq!(Buttons::Download.labels(), ("Download", "Cancel"));
    }

    #[test]
    fn the_translation_question_offers_translate_and_no() {
        strings::set_language(strings::Lang::En);
        assert_eq!(Buttons::Translate.labels(), ("Yes, translate", "No"));
    }

    #[test]
    fn a_link_in_the_text_becomes_a_link_and_the_rest_is_escaped() {
        let url = "https://ai.google.dev/gemma/terms";
        let markup = linked_markup(&format!("Saved in /home/a&b/<m>\nTerms: {url}\nDone"), url);
        assert_eq!(
            markup,
            format!("Saved in /home/a&amp;b/&lt;m&gt;\nTerms: <a href=\"{url}\">{url}</a>\nDone")
        );
        assert_eq!(linked_markup("a < b", ""), "a &lt; b");
        // GTK labels read `<a>` themselves; Pango alone must parse everything else.
        let without_link = markup
            .replace(&format!("<a href=\"{url}\">"), "")
            .replace("</a>", "");
        let (_, plain, _) = gtk::pango::parse_markup(&without_link, '\0').unwrap();
        assert!(plain.contains(url) && plain.contains("a&b/<m>"), "{plain}");
    }

    #[test]
    fn both_answers_have_a_text_in_every_language() {
        for lang in strings::Lang::ALL {
            strings::set_language(*lang);
            for buttons in [
                Buttons::OkCancel,
                Buttons::YesNo,
                Buttons::Download,
                Buttons::Translate,
                Buttons::DeleteKeep,
            ] {
                let (accept, refuse) = buttons.labels();
                assert!(!accept.is_empty() && !refuse.is_empty(), "{lang:?}");
                assert_ne!(accept, refuse, "{lang:?}");
            }
        }
    }
}
