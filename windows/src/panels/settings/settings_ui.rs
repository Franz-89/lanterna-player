//! The settings overlay on the application side: opening and closing, pointer and keyboard
//! routing, and persisting what the user changes.

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_OEM_COMMA};

use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::app::App;
use crate::draw::Ui;
use crate::draw::anim::Target;
use crate::draw::widgets::WidgetId;
use crate::input::{Mods, text_of};
use crate::panels::overlay::OverlayKind;
use crate::panels::overlay_input::{OverlayModel, nav_key, scroll_key};
use crate::panels::settings::settings_panel::{
    self, Outcome, PanelKey, Part, RowId, SettingsFacts, SettingsPanel, Updates,
};
use crate::theme;
use crate::video::engine::CoreEvent;

/// Remembers the size of the speech models folder so that rebuilding the rows (after every
/// change and on every progress event) does not walk the folder on the window thread each time.
///
/// The size is measured again when the panel opens, when it is older than [`Self::FRESH`], and
/// at every rebuild for [`Self::WATCH`] after a delete was asked for (the delete finishes on
/// another thread, so the rebuild that follows must see the new size).
#[derive(Default)]
pub(super) struct SpaceCache {
    measured: Option<(Instant, u64)>,
    watch_until: Option<Instant>,
}

impl SpaceCache {
    const FRESH: Duration = Duration::from_secs(3);
    const WATCH: Duration = Duration::from_secs(120);

    pub(super) fn get(&mut self, now: Instant, measure: impl FnOnce() -> u64) -> u64 {
        let watching = self.watch_until.is_some_and(|until| now < until);
        if !watching
            && let Some((at, bytes)) = self.measured
            && now.duration_since(at) < Self::FRESH
        {
            return bytes;
        }
        let bytes = measure();
        self.measured = Some((now, bytes));
        bytes
    }

    pub(super) fn forget(&mut self) {
        self.measured = None;
    }

    pub(super) fn watch_from(&mut self, now: Instant) {
        self.forget();
        self.watch_until = Some(now + Self::WATCH);
    }
}

thread_local! {
    static SPACE: RefCell<SpaceCache> = RefCell::new(SpaceCache::default());
}

impl OverlayModel for SettingsPanel {
    type Part = Part;
    fn hot_mut(&mut self) -> &mut Option<Part> {
        &mut self.hot
    }
    fn pressed_mut(&mut self) -> &mut Option<Part> {
        &mut self.pressed
    }
    fn wheel_scroll(&mut self, delta: f32) {
        self.scroll_by(delta);
    }
}

impl App {
    pub(crate) fn toggle_settings(&mut self) {
        if self.settings_rows_open() {
            self.close_settings();
        } else {
            self.open_settings();
        }
    }

    pub(crate) fn open_settings(&mut self) {
        if self.settings_rows_open() || self.win.is_pip() || self.ui.is_none() {
            return;
        }
        if self.leave_editor_for(App::open_settings) {
            return;
        }
        self.show_overlay(OverlayKind::Settings, |app| {
            SPACE.with(|c| c.borrow_mut().forget());
            app.speech_tell(crate::speech::Input::HardwareWanted);
            let rows = app.settings_rows();
            app.with_ui(|ui| ui.open_settings(rows));
        });
    }

    pub(crate) fn close_settings(&mut self) {
        if !self.settings_open {
            return;
        }
        if self.editing() {
            self.end_photo_edit(true);
        }
        let restore_gear_focus =
            self.gear_open && self.has_media && !self.win.is_pip() && self.profile.gear;
        let focus_visible = self.gear_ref().is_some_and(|g| g.focus_visible);
        let convert_focus = (self.convert_open && self.convert.from_start)
            .then(|| self.convert_model().is_some_and(|p| p.focus_visible));
        self.release_gear_capture();
        self.stop_statistics_poll();
        self.stop_image_info();
        self.remote.panel_open = false;
        self.settings_open = false;
        self.about_open = false;
        self.shortcuts_open = false;
        self.convert_panel_closed();
        self.release_playlist_capture();
        self.playlist_open = false;
        self.gear_open = false;
        self.gear_status = None;
        // The button the panel was opened from takes the focus back.
        let restore = if restore_gear_focus {
            Some((WidgetId::Settings, focus_visible))
        } else {
            convert_focus
                .filter(|_| self.empty_visible())
                .map(|visible| (WidgetId::Convert, visible))
        };
        if let Some((id, visible)) = restore {
            self.focus = Some(id);
            self.focus_visible = visible;
            if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id)) {
                w.focused = visible;
            }
            self.dirty_bar = true;
            self.dirty_empty = true;
            self.sync_volume_expand();
        }
        self.sync_bar();
        self.animate(Target::Settings, 0.0, theme::SETTINGS_FADE);
        self.notify_overlay_closed();
        self.speech_surroundings_changed();
        self.schedule_idle();
        self.flush();
    }

    /// The rows of the panel for the current settings and the space the speech models use.
    pub(crate) fn settings_rows(&self) -> Vec<settings_panel::Row> {
        let facts = SettingsFacts {
            speech_bytes: SPACE
                .with(|c| c.borrow_mut().get(Instant::now(), || self.speech_space())),
            models: &self.models_view().facts(&text_of),
            updates: Some(Updates {
                automatic: self.auto_update_enabled(),
                check: &self.update_check,
                version: env!("CARGO_PKG_VERSION"),
            }),
            saves_beside_videos: true,
        };
        settings_panel::settings_rows(&self.settings, &facts, &text_of)
    }

    pub(crate) fn settings_model(&mut self) -> Option<&mut settings_panel::SettingsPanel> {
        self.ui
            .as_mut()
            .and_then(|u| u.settings.as_mut())
            .map(|s| &mut s.model)
    }

    /// Applies what the panel reported: persists a change, closes on request.
    pub(crate) fn settings_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::None => {}
            Outcome::Close => self.close_settings(),
            Outcome::Changed(change) if change.row == RowId::StatisticsCopy => {
                self.copy_statistics()
            }
            Outcome::Changed(change) if change.row == RowId::RemoteStop => {
                self.stop_phone_remote();
                self.close_settings();
            }
            Outcome::Changed(change) if change.row == RowId::RemoteAddress => {
                self.copy_phone_remote();
            }
            Outcome::Changed(change) if change.row == RowId::SpeechSpace => {
                SPACE.with(|c| c.borrow_mut().watch_from(Instant::now()));
                self.speech_tell(crate::speech::Input::DeleteModels)
            }
            Outcome::Changed(change) if change.row == RowId::UpdateCheck => self.update_check_now(),
            Outcome::Changed(change) if change.row == RowId::ProcessorCheck => {
                self.speech_tell(crate::speech::Input::CheckProcessor)
            }
            Outcome::Changed(change) => {
                if settings_panel::apply_change(&mut self.settings, change) {
                    if change.row == RowId::WindowSize {
                        self.refit_current_video();
                    }
                    if change.row == RowId::TranslateAuto {
                        self.speech_automatic_option(self.settings.translate_auto);
                    }
                    self.commit_settings(change.row != RowId::UiLanguage);
                    match change.row {
                        RowId::UiLanguage => {
                            self.change_ui_language();
                            self.speech_surroundings_changed();
                        }
                        RowId::RememberRecent if !self.settings.remember_recent => {
                            self.clear_recent()
                        }
                        RowId::RememberRecent => self.refresh_recent(),
                        RowId::CastAutoSearch => self.on_cast_search_timer(),
                        RowId::ClearerDialogue => self.clearer_dialogue_notice(),
                        RowId::SkipIntro | RowId::AutoNextEpisode => self.series_settings_changed(),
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
        if self.update_check == UpdateCheckStatus::Running
            || self.opts.measure
            || self.shutting_down
        {
            return;
        }
        if !self.opts.updates_allowed {
            // A portable, developer or `--profile-dir` copy never installs a release.
            self.update_check = UpdateCheckStatus::Failed;
            self.dirty_settings = true;
            return;
        }
        self.update_check = UpdateCheckStatus::Running;
        let (data_dir, events) = (self.data_dir.clone(), Arc::clone(&self.events));
        let spawned = std::thread::Builder::new()
            .name("lanterna-update-manual".into())
            .spawn(move || {
                events.push(CoreEvent::UpdateCheck(
                    crate::updates::update::check_and_download(&data_dir, true),
                ));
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

    fn settings_rows_open(&self) -> bool {
        self.settings_open
            && !self.about_open
            && !self.convert_open
            && !self.shortcuts_open
            && !self.playlist_open
            && !self.gear_open
            && self.statistics_poll.is_none()
            && self.image_info_poll.is_none()
            && !self.remote.panel_open
            && !self.editing()
    }

    pub(crate) fn refresh_settings_rows(&mut self) {
        if self.settings_rows_open() {
            let rows = self.settings_rows();
            if let Some(panel) = self.settings_model() {
                panel.set_rows(rows);
                self.dirty_settings = true;
                // Rows may have moved under a still pointer: hover what is there now.
                if self.mouse_inside {
                    let (x, y) = self.mouse;
                    self.overlay_hover(x, y, Ui::settings_hit, Self::settings_model);
                }
            }
        }
    }

    pub(crate) fn commit_settings(&mut self, live: bool) {
        if live {
            let new = self.settings.clone();
            self.engine
                .run("update settings", move |p| p.update_settings(new));
            self.refresh_settings_rows();
        }
        if !self.opts.measure
            && let Err(e) = self.settings.save(&self.config_dir)
        {
            log::warn!("cannot save settings: {e}");
        }
        self.speech_surroundings_changed();
    }

    pub(crate) fn settings_hover(&mut self, x: i32, y: i32) {
        if self.convert_open {
            return self.convert_hover(x, y);
        }
        if self.about_open {
            return self.about_hover(x, y);
        }
        if self.shortcuts_open {
            return self.shortcuts_hover(x, y);
        }
        if self.playlist_open {
            return self.playlist_hover(x, y);
        }
        if self.gear_open {
            return self.gear_hover(x, y);
        }
        self.overlay_hover(x, y, Ui::settings_hit, Self::settings_model);
    }

    /// Returns true when the click belongs to the overlay (or closes it).
    pub(crate) fn settings_button_down(&mut self, x: i32, y: i32) -> bool {
        if self.convert_open {
            return self.convert_button_down(x, y);
        }
        if self.about_open {
            return self.about_button_down(x, y);
        }
        if self.shortcuts_open {
            return self.shortcuts_button_down(x, y);
        }
        if self.playlist_open {
            return self.playlist_button_down(x, y);
        }
        if self.gear_open {
            return self.gear_button_down(x, y);
        }
        self.overlay_press(x, y, Ui::settings_hit, Self::settings_model)
    }

    /// Completes a click that started on a control of the overlay.
    pub(crate) fn settings_button_up(&mut self, x: i32, y: i32) -> bool {
        if self.convert_open {
            return self.convert_button_up(x, y);
        }
        if self.about_open {
            return self.about_button_up(x, y);
        }
        if self.shortcuts_open {
            return self.shortcuts_button_up(x, y);
        }
        if self.playlist_open {
            return self.playlist_button_up(x, y);
        }
        if self.gear_open {
            return self.gear_button_up(x, y);
        }
        let Some((part, still_over)) =
            self.overlay_release(x, y, Ui::settings_hit, Self::settings_model)
        else {
            return false;
        };
        self.dirty_settings = true;
        if still_over && let Some(outcome) = self.settings_model().map(|m| m.click(part)) {
            self.settings_outcome(outcome);
        }
        true
    }

    pub(crate) fn settings_capture_lost(&mut self) {
        if self.convert_open {
            return self.convert_capture_lost();
        }
        if self.about_open {
            return self.about_capture_lost();
        }
        if self.shortcuts_open {
            return self.shortcuts_capture_lost();
        }
        if self.playlist_open {
            return self.playlist_capture_lost();
        }
        if self.gear_open {
            return self.gear_capture_lost();
        }
        self.overlay_capture_lost(Self::settings_model);
    }

    pub(crate) fn settings_wheel(&mut self, delta: i32) -> bool {
        if self.convert_open {
            return self.convert_wheel(delta);
        }
        if self.about_open {
            return self.about_wheel(delta);
        }
        if self.shortcuts_open {
            return self.shortcuts_wheel(delta);
        }
        if self.playlist_open {
            return self.playlist_wheel(delta);
        }
        if self.gear_open {
            return self.gear_wheel(delta);
        }
        self.overlay_wheel(delta, Ui::settings_hit, Self::settings_model)
    }

    /// Keys the overlay consumes while it is open; everything else keeps its normal meaning.
    pub(crate) fn settings_key(&mut self, vk: u16, mods: Mods, repeat: bool) -> bool {
        if self.convert_open {
            return self.convert_key(vk, mods, repeat);
        }
        if self.about_open {
            return self.about_key(vk, mods);
        }
        if self.shortcuts_open {
            return self.shortcuts_key(vk, mods);
        }
        if self.playlist_open {
            return self.playlist_key(vk, mods, repeat);
        }
        if self.gear_open {
            return self.gear_key(vk, mods, repeat);
        }
        if self.editing() {
            return self.edit_key(vk, mods, repeat);
        }
        let key = match vk {
            v if v == VK_ESCAPE.0 => {
                self.close_settings();
                return true;
            }
            v if v == VK_OEM_COMMA.0 && mods.primary && !self.info_panel_open() => {
                self.close_settings();
                return true;
            }
            _ => {
                if !mods.primary
                    && !mods.alt
                    && let Some(scroll) = scroll_key(vk)
                {
                    if let Some(m) = self.settings_model() {
                        m.scroll_key(scroll);
                    }
                    self.dirty_settings = true;
                    return true;
                }
                match nav_key(vk, mods) {
                    // No row of the picture information takes them: they step to another picture.
                    Some(PanelKey::Left | PanelKey::Right) if self.image_info_poll.is_some() => {
                        return false;
                    }
                    Some(key) => key,
                    None => return false,
                }
            }
        };
        if mods.primary || mods.alt {
            return false;
        }
        if let Some(outcome) = self.settings_model().map(|m| m.key(key)) {
            self.settings_outcome(outcome);
        }
        self.notify_focus_changed();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_models_folder_is_not_walked_again_while_the_size_is_fresh() {
        let mut cache = SpaceCache::default();
        let t0 = Instant::now();
        let walks = std::cell::Cell::new(0u64);
        let ask = |cache: &mut SpaceCache, at: Instant| {
            cache.get(at, || {
                walks.set(walks.get() + 1);
                walks.get() * 100
            })
        };
        assert_eq!(ask(&mut cache, t0), 100);
        assert_eq!(ask(&mut cache, t0 + Duration::from_secs(1)), 100);
        assert_eq!(
            walks.get(),
            1,
            "a rebuild right after the first reads the cache"
        );
        assert_eq!(ask(&mut cache, t0 + Duration::from_secs(4)), 200);
        cache.forget();
        assert_eq!(ask(&mut cache, t0 + Duration::from_secs(5)), 300);
    }

    #[test]
    fn after_a_delete_every_rebuild_measures_until_the_watch_ends() {
        let mut cache = SpaceCache::default();
        let t0 = Instant::now();
        let walks = std::cell::Cell::new(0u64);
        let ask = |cache: &mut SpaceCache, at: Instant| {
            cache.get(at, || {
                walks.set(walks.get() + 1);
                walks.get()
            })
        };
        ask(&mut cache, t0);
        cache.watch_from(t0);
        ask(&mut cache, t0);
        ask(&mut cache, t0 + Duration::from_millis(10));
        assert_eq!(walks.get(), 3);
        ask(&mut cache, t0 + SpaceCache::WATCH + Duration::from_secs(1));
        ask(&mut cache, t0 + SpaceCache::WATCH + Duration::from_secs(2));
        assert_eq!(
            walks.get(),
            4,
            "once the watch is over the cache is used again"
        );
    }
}
