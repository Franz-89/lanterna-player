//! The settings overlay on the application side: opening and closing, pointer and keyboard
//! routing, and persisting what the user changes.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_OEM_COMMA, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};

use std::sync::Arc;

use crate::app::App;
use crate::video::engine::CoreEvent;
use crate::input::Mods;
use crate::theme;
use crate::draw::anim::Target;
use crate::panels::settings::settings_panel::{self, Outcome, PanelKey, RowId};

/// Dip scrolled per wheel notch.
pub(crate) const WHEEL_STEP: f32 = 48.0;

impl App {
    pub(crate) fn toggle_settings(&mut self) {
        if self.settings_open && !self.about_open && !self.shortcuts_open && !self.playlist_open {
            self.close_settings();
        } else {
            self.open_settings();
        }
    }

    pub(crate) fn open_settings(&mut self) {
        if (self.settings_open && !self.about_open && !self.shortcuts_open && !self.playlist_open)
            || self.win.is_pip()
            || self.ui.is_none()
        {
            return;
        }
        self.settings_open = true;
        self.about_open = false;
        self.shortcuts_open = false;
        self.release_playlist_capture();
        self.playlist_open = false;
        self.focus_clear();
        self.hardware_probe();
        let rows = self.settings_rows();
        self.with_ui(|ui| ui.open_settings(rows));
        self.set_hover(None);
        self.update_tooltip();
        self.animate(Target::Settings, 1.0, theme::SETTINGS_FADE);
        self.dirty_settings = true;
        self.show_controls();
        self.flush();
    }

    pub(crate) fn close_settings(&mut self) {
        if !self.settings_open {
            return;
        }
        self.settings_open = false;
        self.about_open = false;
        self.shortcuts_open = false;
        self.release_playlist_capture();
        self.playlist_open = false;
        self.animate(Target::Settings, 0.0, theme::SETTINGS_FADE);
        self.auto_check();
        self.schedule_idle();
        self.flush();
    }

    pub(super) fn models_view(&self) -> settings_panel::ModelsView {
        settings_panel::ModelsView::from_hardware(
            self.auto.hardware.clone(),
            crate::speech::gpu::available_ram(),
            self.translation_cpu_check(),
        )
        .with_calibrating(self.translate.calibrating())
    }

    /// The rows of the panel for the current settings and the space the speech models use.
    pub(crate) fn settings_rows(&self) -> Vec<settings_panel::Row> {
        settings_panel::rows_with(
            &self.settings,
            self.auto_update_enabled(),
            self.speech_space(),
            &self.update_check,
            &self.models_view(),
        )
    }

    pub(crate) fn settings_model(&mut self) -> Option<&mut settings_panel::SettingsPanel> {
        self.ui.as_mut().and_then(|u| u.settings.as_mut()).map(|s| &mut s.model)
    }

    /// Applies what the panel reported: persists a change, closes on request.
    pub(crate) fn settings_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::None => {}
            Outcome::Close => self.close_settings(),
            Outcome::Changed(change) if change.row == RowId::SpeechSpace => self.speech_delete_models(),
            Outcome::Changed(change) if change.row == RowId::UpdateCheck => self.update_check_now(),
            Outcome::Changed(change) if change.row == RowId::ProcessorCheck => self.translation_rerun_calibration(),
            Outcome::Changed(change) => {
                if settings_panel::apply_change(&mut self.settings, change) {
                    if change.row == RowId::SubtitleMode {
                        self.auto_recheck_source();
                    }
                    if change.row == RowId::TranslationModel {
                        self.auto_refresh_engine();
                    }
                    if change.row == RowId::WindowSize {
                        self.refit_current_video();
                    }
                    if change.row == RowId::TranslateAuto && self.settings.translate_auto {
                        self.auto_enable_from_settings();
                    } else {
                        if change.row == RowId::TranslateAuto {
                            self.auto_option_turned_off();
                        }
                        self.commit_settings(change.row != RowId::UiLanguage);
                    }
                    match change.row {
                        RowId::UiLanguage => self.change_ui_language(),
                        RowId::RememberRecent if !self.settings.remember_recent => self.clear_recent(),
                        RowId::RememberRecent => self.refresh_recent(),
                        RowId::ClearerDialogue => self.clearer_dialogue_notice(),
                        _ => {}
                    }
                }
            }
        }
        self.dirty_settings = true;
    }

    /// The "check now" button: asks the feed regardless of the 24 h wait and of the automatic setting.
    fn update_check_now(&mut self) {
        use settings_panel::UpdateCheckStatus;
        if self.update_check == UpdateCheckStatus::Running || self.opts.measure || self.shutting_down {
            return;
        }
        self.update_check = UpdateCheckStatus::Running;
        let (data_dir, events) = (self.data_dir.clone(), Arc::clone(&self.events));
        let spawned = std::thread::Builder::new().name("lanterna-update-manual".into()).spawn(move || {
            events.push(CoreEvent::UpdateCheck(crate::updates::update::check_and_download(&data_dir, true)));
        });
        if let Err(e) = spawned {
            log::warn!("cannot start the manual update check: {e}");
            self.update_check = UpdateCheckStatus::Failed;
        }
        self.commit_settings(true);
    }

    /// The manual check finished.
    pub(crate) fn on_update_check(&mut self, outcome: crate::updates::update::CheckOutcome) {
        use crate::updates::update::CheckOutcome;
        use settings_panel::UpdateCheckStatus;
        self.update_check = match outcome {
            // A forced check never skips; treat it as the latest to stay total.
            CheckOutcome::Skipped | CheckOutcome::UpToDate => UpdateCheckStatus::Latest,
            CheckOutcome::Ready(version) => {
                self.manual_update_ready = true;
                UpdateCheckStatus::Ready(version)
            }
            CheckOutcome::Failed => UpdateCheckStatus::Failed,
        };
        self.commit_settings(true);
    }

    pub(crate) fn refresh_settings_rows(&mut self) {
        if self.settings_open && !self.about_open && !self.shortcuts_open && !self.playlist_open {
            let rows = self.settings_rows();
            if let Some(panel) = self.settings_model() {
                panel.set_rows(rows);
                self.dirty_settings = true;
            }
        }
    }

    pub(crate) fn commit_settings(&mut self, live: bool) {
        if live {
            let new = self.settings.clone();
            self.engine.run("update settings", move |p| p.update_settings(new));
            self.refresh_settings_rows();
        }
        if !self.opts.measure && let Err(e) = self.settings.save(&self.config_dir) {
            log::warn!("cannot save settings: {e}");
        }
    }

    pub(crate) fn settings_hover(&mut self, x: i32, y: i32) {
        if self.about_open {
            return self.about_hover(x, y);
        }
        if self.shortcuts_open {
            return self.shortcuts_hover(x, y);
        }
        if self.playlist_open {
            return self.playlist_hover(x, y);
        }
        let hit = self
            .ui
            .as_ref()
            .and_then(|u| u.settings_hit(x, y))
            .flatten();
        let pressed = self.settings_model().is_some_and(|m| m.pressed.is_some());
        if let Some(m) = self.settings_model()
            && m.hot != hit
            && !pressed
        {
            m.hot = hit;
            self.dirty_settings = true;
        }
    }

    /// Returns true when the click belongs to the overlay (or closes it).
    pub(crate) fn settings_button_down(&mut self, x: i32, y: i32) -> bool {
        if self.about_open {
            return self.about_button_down(x, y);
        }
        if self.shortcuts_open {
            return self.shortcuts_button_down(x, y);
        }
        if self.playlist_open {
            return self.playlist_button_down(x, y);
        }
        match self.ui.as_ref().and_then(|u| u.settings_hit(x, y)) {
            None => {
                // A click outside dismisses the panel and does nothing else.
                self.ignore_next_up = true;
                self.close_settings();
            }
            Some(None) => self.ignore_next_up = true,
            Some(Some(part)) => {
                if let Some(m) = self.settings_model() {
                    m.pressed = Some(part);
                }
                self.dirty_settings = true;
                // SAFETY: capturing the mouse for our own window.
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
        }
        true
    }

    /// Completes a click that started on a control of the overlay.
    pub(crate) fn settings_button_up(&mut self, x: i32, y: i32) -> bool {
        if self.about_open {
            return self.about_button_up(x, y);
        }
        if self.shortcuts_open {
            return self.shortcuts_button_up(x, y);
        }
        if self.playlist_open {
            return self.playlist_button_up(x, y);
        }
        let Some(part) = self.settings_model().and_then(|m| m.pressed.take()) else {
            return false;
        };
        // SAFETY: releasing our own capture.
        unsafe {
            let _ = ReleaseCapture();
        }
        let still_over = self.ui.as_ref().and_then(|u| u.settings_hit(x, y)).flatten() == Some(part);
        self.dirty_settings = true;
        if still_over && let Some(outcome) = self.settings_model().map(|m| m.click(part)) {
            self.settings_outcome(outcome);
        }
        true
    }

    pub(crate) fn settings_capture_lost(&mut self) {
        if self.about_open {
            return self.about_capture_lost();
        }
        if self.shortcuts_open {
            return self.shortcuts_capture_lost();
        }
        if self.playlist_open {
            return self.playlist_capture_lost();
        }
        if let Some(m) = self.settings_model() {
            m.pressed = None;
            self.dirty_settings = true;
        }
    }

    pub(crate) fn settings_wheel(&mut self, delta: i32) -> bool {
        if self.about_open {
            return self.about_wheel(delta);
        }
        if self.shortcuts_open {
            return self.shortcuts_wheel(delta);
        }
        if self.playlist_open {
            return self.playlist_wheel(delta);
        }
        let over = self
            .ui
            .as_ref()
            .is_some_and(|u| u.settings_hit(self.mouse.0, self.mouse.1).is_some());
        if over && let Some(m) = self.settings_model() {
            m.scroll_by(-(delta.signum() as f32) * WHEEL_STEP);
            self.dirty_settings = true;
        }
        over
    }

    /// Keys the overlay consumes while it is open; everything else keeps its normal meaning.
    pub(crate) fn settings_key(&mut self, vk: u16, mods: Mods, repeat: bool) -> bool {
        if self.about_open {
            return self.about_key(vk, mods);
        }
        if self.shortcuts_open {
            return self.shortcuts_key(vk, mods);
        }
        if self.playlist_open {
            return self.playlist_key(vk, mods, repeat);
        }
        let key = match vk {
            v if v == VK_TAB.0 => PanelKey::Tab { backwards: mods.shift },
            v if v == VK_LEFT.0 => PanelKey::Left,
            v if v == VK_RIGHT.0 => PanelKey::Right,
            v if v == VK_UP.0 => PanelKey::Up,
            v if v == VK_DOWN.0 => PanelKey::Down,
            v if v == VK_SPACE.0 || v == VK_RETURN.0 => PanelKey::Activate,
            v if v == VK_ESCAPE.0 => {
                self.close_settings();
                return true;
            }
            v if v == VK_OEM_COMMA.0 && mods.ctrl => {
                self.close_settings();
                return true;
            }
            _ => return false,
        };
        if mods.ctrl || mods.alt {
            return false;
        }
        if let Some(outcome) = self.settings_model().map(|m| m.key(key)) {
            self.settings_outcome(outcome);
        }
        self.notify_focus_changed();
        true
    }
}
