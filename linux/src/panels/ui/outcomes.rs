//! What a click or a key on a panel causes: settings changes, the language, the shortcuts and the about panel.

use super::*;

impl Inner {
    // ------------------------------------------------------------------ outcomes

    /// Applies what the settings panel reported: a change goes to the player and to the file.
    pub(crate) fn settings_outcome(self: &Rc<Self>, outcome: settings::Outcome) {
        match outcome {
            settings::Outcome::None => {}
            settings::Outcome::Close => self.close_panel(),
            // A button, not a setting: it asks, and deletes the speech models.
            settings::Outcome::Changed(change) if change.row == settings::RowId::SpeechSpace => {
                self.speech_delete_models()
            }
            // The button of the statistics panel.
            settings::Outcome::Changed(change) if change.row == settings::RowId::StatisticsCopy => {
                self.copy_statistics()
            }
            // The buttons of the phone remote panel.
            settings::Outcome::Changed(change) if change.row == settings::RowId::RemoteStop => {
                self.turn_off_phone_remote()
            }
            settings::Outcome::Changed(change) if change.row == settings::RowId::RemoteAddress => {
                self.copy_phone_remote()
            }
            // The button of the processor check: measure it again.
            settings::Outcome::Changed(change) if change.row == settings::RowId::ProcessorCheck => {
                self.auto_run_processor_check()
            }
            // The option of the automatic translation: turning it on opts in (the engine is set up
            // and what is shown may be translated), turning it off ends the opt-in.
            settings::Outcome::Changed(change) if change.row == settings::RowId::TranslateAuto => {
                if change.index == 1 {
                    self.auto_enable_from_settings();
                } else {
                    self.auto_option_turned_off();
                    self.set_translate_auto(false);
                }
            }
            settings::Outcome::Changed(change) => {
                let mut current = self.controller.settings();
                let language_before = current.ui_language.clone();
                if settings::apply_change(&mut current, change) {
                    // First: the rows below are built in the new language.
                    if current.ui_language != language_before {
                        self.apply_language(current.ui_language.as_deref());
                    }
                    self.refresh_settings_rows_for(&current);
                    self.controller.update_settings(current);
                    if change.row == settings::RowId::TranslationModel {
                        // Another model: what is installed and what is ready must be judged again.
                        self.auto_refresh_engine();
                        self.auto_check();
                    }
                    if change.row == settings::RowId::SubtitleMode {
                        self.auto_recheck_source();
                    }
                    if change.row == settings::RowId::ClearerDialogue {
                        self.clearer_dialogue_notice();
                    }
                }
            }
        }
    }

    /// Switches the interface language at once: every label that is drawn follows on the next
    /// frame, the accessible names follow the model, and the widgets that keep their own text
    /// (the menus, the menu button, the empty window) are updated here.
    fn apply_language(self: &Rc<Self>, setting: Option<&str>) {
        i18n::apply_setting(setting);
        self.relabel_menus();
        self.empty.relabel();
        // The visible playback message and the seek tooltip keep text built before the switch.
        self.refresh_osd();
        self.update_tooltip();
        self.refresh_gear();
        self.measure_footnote();
        self.layer.queue_draw();
    }

    pub(crate) fn shortcuts_outcome(self: &Rc<Self>, outcome: shortcuts::Outcome) {
        if outcome == shortcuts::Outcome::Close {
            self.close_panel();
        }
    }

    pub(crate) fn about_outcome(self: &Rc<Self>, outcome: about::Outcome) {
        let licences = self.s.borrow().licences.clone().unwrap_or_default();
        match outcome {
            about::Outcome::None => {}
            about::Outcome::Close => self.close_panel(),
            about::Outcome::OpenLicences => {
                if let Some(folder) = licences.folder {
                    open_path(&folder);
                }
            }
            about::Outcome::OpenNotices => {
                if let Some(file) = licences.notices {
                    open_path(&file);
                }
            }
        }
    }
}
