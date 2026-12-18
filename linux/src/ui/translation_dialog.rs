//! The dialog of the online translation service: service, address, model and API key, a Test
//! button and Save/Cancel. An `AdwAlertDialog` (the frame of every other question) with a small
//! form inside, made of real GTK widgets so that the keyboard, the clipboard and screen readers
//! work as they do everywhere. The rules about the form are in `speech/form.rs` and are the same
//! as on Windows.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gio, glib};
use lanterna_core::speech::service::{self, SERVICES};

use crate::speech::form::{self, Form};
use crate::strings::{self, Key};

/// What the form remembers between two edits.
struct State {
    /// The service and address the key that was saved belongs to.
    saved_pair: (String, String),
    /// The saved key, put back when the pair is the saved one again.
    initial_key: String,
    /// The pair the key field belongs to now.
    key_pair: (String, String),
    /// The status line shows the hint about the key and not a result.
    hint_shown: bool,
    testing: bool,
    /// The status line shows that the key cannot go over plain http.
    http_warning: bool,
}

struct Ui {
    dialog: adw::AlertDialog,
    service: gtk::DropDown,
    address: gtk::Entry,
    model: gtk::Entry,
    key: gtk::PasswordEntry,
    test: gtk::Button,
    status: gtk::Label,
    state: RefCell<State>,
    /// The fields are being filled by the dialog itself, not by the user.
    filling: Cell<bool>,
}

/// Asks the user for the online service. `initial` is what is saved (with its key, empty when none);
/// `done` gets the form that was saved, or `None` when the dialog was cancelled.
pub fn show(
    parent: &impl IsA<gtk::Widget>,
    initial: Form,
    done: impl FnOnce(Option<Form>) + 'static,
) {
    let ui = Ui::build(&initial);
    ui.refresh();
    let kept = Rc::clone(&ui);
    ui.dialog
        .clone()
        .choose(Some(parent), gio::Cancellable::NONE, move |response| {
            // `kept` is dropped after the answer: until then the handlers of the widgets can reach the form.
            done((response == "save").then(|| kept.form()));
        });
}

fn label(text: &str, target: &impl IsA<gtk::Widget>) -> gtk::Label {
    let label = gtk::Label::builder().label(text).xalign(0.0).build();
    label.set_mnemonic_widget(Some(target));
    label
}

impl Ui {
    fn build(initial: &Form) -> Rc<Ui> {
        let names: Vec<String> = SERVICES.iter().map(|s| form::service_name(s.id)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let service = gtk::DropDown::from_strings(&names);
        service.set_hexpand(true);
        service.set_selected(
            SERVICES
                .iter()
                .position(|s| s.id == initial.service)
                .unwrap_or(0) as u32,
        );
        let entry = |text: &str| {
            gtk::Entry::builder()
                .text(text)
                .hexpand(true)
                .activates_default(true)
                .build()
        };
        let address = entry(&initial.address);
        let model = entry(&initial.model);
        let key = gtk::PasswordEntry::builder()
            .show_peek_icon(true)
            .hexpand(true)
            .activates_default(true)
            .build();
        key.set_text(&initial.key);
        let test = gtk::Button::with_label(strings::text(Key::TranslationTest));
        let status = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .build();

        let grid = gtk::Grid::builder()
            .row_spacing(10)
            .column_spacing(12)
            .build();
        let rows: [(&str, &gtk::Widget); 4] = [
            (
                strings::text(Key::TranslationServiceLabel),
                service.upcast_ref(),
            ),
            (
                strings::text(Key::TranslationAddressLabel),
                address.upcast_ref(),
            ),
            (
                strings::text(Key::TranslationModelLabel),
                model.upcast_ref(),
            ),
            (
                strings::text(Key::TranslationKeyLabelKeyring),
                key.upcast_ref(),
            ),
        ];
        for (i, (text, widget)) in rows.iter().enumerate() {
            grid.attach(&label(text, *widget), 0, i as i32, 1, 1);
            grid.attach(*widget, 1, i as i32, 1, 1);
        }
        let result = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();
        result.append(&test);
        result.append(&status);
        grid.attach(&result, 1, rows.len() as i32, 1, 1);

        let dialog = adw::AlertDialog::new(Some(strings::text(Key::TranslationDialogTitle)), None);
        dialog.set_extra_child(Some(&grid));
        dialog.add_responses(&[
            ("cancel", strings::text(Key::SetupCancel)),
            ("save", strings::text(Key::TranslationSave)),
        ]);
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("save"));
        dialog.set_close_response("cancel");
        dialog.set_content_width(520);

        let pair = initial.pair();
        let ui = Rc::new(Ui {
            dialog,
            service,
            address,
            model,
            key,
            test,
            status,
            state: RefCell::new(State {
                saved_pair: pair.clone(),
                initial_key: initial.key.clone(),
                key_pair: pair,
                hint_shown: false,
                testing: false,
                http_warning: false,
            }),
            filling: Cell::new(false),
        });
        // The handlers hold the form weakly: the dialog's answer keeps it alive, the widgets do not.
        let weak = Rc::downgrade(&ui);
        let chosen = on(&weak, Ui::choose_service);
        ui.service.connect_selected_notify(move |_| chosen());
        let edited = on(&weak, Ui::edited);
        ui.address.connect_changed({
            let edited = edited.clone();
            move |_| edited()
        });
        ui.model.connect_changed({
            let edited = edited.clone();
            move |_| edited()
        });
        ui.key.connect_changed(move |_| edited());
        let weak_test = weak.clone();
        ui.test.connect_clicked(move |_| {
            if let Some(ui) = weak_test.upgrade() {
                ui.start_test();
            }
        });
        ui
    }

    /// The form as it is now. The service id is that of the drop-down.
    fn form(&self) -> Form {
        Form {
            service: SERVICES
                .get(self.service.selected() as usize)
                .map(|s| s.id.to_string())
                .unwrap_or_default(),
            address: self.address.text().trim().to_string(),
            model: self.model.text().trim().to_string(),
            key: self.key.text().trim().to_string(),
        }
    }

    fn refresh(&self) {
        let form = self.form();
        let testing = self.state.borrow().testing;
        let ok = form.is_usable() && !testing;
        self.dialog.set_response_enabled("save", ok);
        self.test.set_sensitive(ok);
        let warn = form.sends_key_in_clear();
        let changed = {
            let mut state = self.state.borrow_mut();
            let changed = warn != state.http_warning;
            state.http_warning = warn;
            changed
        };
        if changed {
            if warn {
                self.show_status(strings::text(Key::TranslationErrorHttpKey), Some(false));
            } else {
                self.show_status("", None);
            }
        }
    }

    /// `verdict`: `Some(true)` a success, `Some(false)` a failure, `None` plain information.
    fn show_status(&self, text: &str, verdict: Option<bool>) {
        self.state.borrow_mut().hint_shown = false;
        self.status.set_text(text);
        self.status.remove_css_class("success");
        self.status.remove_css_class("error");
        match verdict {
            Some(true) => self.status.add_css_class("success"),
            Some(false) => self.status.add_css_class("error"),
            None => {}
        }
    }

    /// The service changed: its address and model replace the ones shown.
    fn choose_service(&self) {
        if self.filling.get() {
            return;
        }
        if let Some(preset) = SERVICES.get(self.service.selected() as usize) {
            self.filling.set(true);
            self.address.set_text(preset.address);
            self.model.set_text(preset.model);
            self.filling.set(false);
        }
        self.show_status("", None);
        self.pair_changed();
        self.refresh();
    }

    /// The user typed in the address, the model or the key.
    fn edited(&self) {
        if self.filling.get() {
            return;
        }
        self.pair_changed();
        self.refresh();
    }

    /// A key belongs to one service and address: when either changes, the field is emptied (it comes
    /// back when the pair is the saved one again) and the status says why.
    fn pair_changed(&self) {
        let pair = self.form().pair();
        let (back, key, hint) = {
            let mut state = self.state.borrow_mut();
            if pair == state.key_pair {
                return;
            }
            let back = pair == state.saved_pair;
            state.key_pair = pair;
            let key = if back {
                state.initial_key.clone()
            } else {
                String::new()
            };
            (back, key, state.hint_shown)
        };
        if self.key.text().trim() != key {
            self.filling.set(true);
            self.key.set_text(&key);
            self.filling.set(false);
        }
        let (had_key, testing) = {
            let state = self.state.borrow();
            (!state.initial_key.is_empty(), state.testing)
        };
        if !back && had_key && !testing {
            self.show_status(strings::text(Key::TranslationKeyElsewhere), None);
            self.state.borrow_mut().hint_shown = true;
        } else if back && hint {
            self.show_status("", None);
        }
    }

    fn start_test(self: &Rc<Self>) {
        let form = self.form();
        if !form.is_usable() || self.state.borrow().testing {
            return;
        }
        self.state.borrow_mut().testing = true;
        self.show_status(strings::text(Key::TranslationTestRunning), None);
        self.refresh();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || form::test_service(&form))
                .await
                .unwrap_or_else(|_| Err(strings::text(Key::TranslationReasonOther).to_string()));
            if let Some(ui) = weak.upgrade() {
                ui.test_done(result);
            }
        });
    }

    fn test_done(&self, result: Result<(), String>) {
        self.state.borrow_mut().testing = false;
        match result {
            Ok(()) => self.show_status(strings::text(Key::TranslationTestOk), Some(true)),
            Err(why) => {
                let text = strings::text_with(Key::TranslationTestFailed, &[("reason", &why)]);
                self.show_status(&text, Some(false));
            }
        }
        self.refresh();
    }
}

/// A callback that runs `f` on the form while it is alive.
fn on(weak: &Weak<Ui>, f: fn(&Ui)) -> impl Fn() + Clone + 'static {
    let weak = weak.clone();
    move || {
        if let Some(ui) = weak.upgrade() {
            f(&ui);
        }
    }
}

/// The form for the service that is saved in the settings (without its key), or the first preset.
pub fn initial_form(s: &lanterna_core::Settings) -> Form {
    let id = s
        .translation_service
        .clone()
        .unwrap_or_else(|| SERVICES[0].id.to_string());
    let preset = Form::preset(&id);
    Form {
        address: s.translation_address.clone().unwrap_or(preset.address),
        model: s.translation_model.clone().unwrap_or(preset.model),
        ..Form::preset(&id)
    }
}

/// The online service as the settings say it, without a key; `None` when none is set up.
pub fn configured_form(s: &lanterna_core::Settings) -> Option<Form> {
    let id = s.translation_service.clone()?;
    service::find(&id)?;
    let form = initial_form(s);
    form.is_complete().then_some(form)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_initial_form_is_the_saved_service_or_the_first_preset() {
        let mut s = lanterna_core::Settings::default();
        let first = initial_form(&s);
        assert_eq!(first.service, SERVICES[0].id);
        assert_eq!(first.address, SERVICES[0].address);
        assert!(configured_form(&s).is_none(), "nothing is set up yet");
        s.translation_service = Some("ollama".into());
        let ollama = initial_form(&s);
        assert_eq!(ollama.address, "http://127.0.0.1:11434/v1");
        assert_eq!(ollama.model, "gemma3:4b");
        s.translation_model = Some("gemma3:12b".into());
        s.translation_address = Some("http://192.168.1.5:11434/v1".into());
        let custom = configured_form(&s).unwrap();
        assert_eq!(
            (custom.model.as_str(), custom.address.as_str()),
            ("gemma3:12b", "http://192.168.1.5:11434/v1")
        );
        assert!(custom.key.is_empty(), "the key comes from the keyring");
        // A saved service that no longer exists is not a service.
        s.translation_service = Some("gone".into());
        assert!(configured_form(&s).is_none());
    }
}
