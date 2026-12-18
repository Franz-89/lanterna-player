//! Confirmation dialogs: a question with two answers, in the app's own dark look (the whole app
//! runs with the dark style forced, so an `AdwAlertDialog` is dark like the panels; the system's
//! light message box is never used). The Windows counterpart is `windows/src/confirm.rs`.
//!
//! Linux has no firewall prompt; the questions are the download of the speech components and the
//! deletion of the speech models.

use adw::prelude::*;
use gtk::gio;

use crate::strings::{self, Key};

/// The answers a question offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Buttons {
    /// "OK" and "Cancel": the first is the main action.
    #[allow(dead_code, reason = "The questions of TV casting will use it")]
    OkCancel,
    /// "Download" and "Cancel".
    Download,
    /// "Yes" and "No".
    YesNo,
}

impl Buttons {
    /// The labels of the main answer and of the refusal, in the interface language.
    pub fn labels(self) -> (&'static str, &'static str) {
        let (accept, refuse) = match self {
            Buttons::OkCancel => (Key::DialogOk, Key::SetupCancel),
            Buttons::YesNo => (Key::SettingYes, Key::SettingNo),
            Buttons::Download => (Key::SpeechDownloadButton, Key::SetupCancel),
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
    let (accept, refuse) = buttons.labels();
    let dialog = adw::AlertDialog::new(None, Some(text));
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
    fn both_answers_have_a_text_in_every_language() {
        for lang in strings::Lang::ALL {
            strings::set_language(*lang);
            for buttons in [Buttons::OkCancel, Buttons::YesNo, Buttons::Download] {
                let (accept, refuse) = buttons.labels();
                assert!(!accept.is_empty() && !refuse.is_empty(), "{lang:?}");
                assert_ne!(accept, refuse, "{lang:?}");
            }
        }
    }
}
