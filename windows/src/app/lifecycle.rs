//! Start-up, teardown and the UI rebuild of the application.

use crate::app::integrations;
use crate::app::{
    ALL_TIMERS, App, AppInit, Drag, EndSessionAction, TIMER_REBUILD, TIMER_UPDATE,
    TIMER_VOLUME_COLLAPSE, end_session_action,
};
use crate::draw::Ui;
use crate::draw::anim::Animator;
use crate::empty_state::recent_ui;
use crate::i18n::language;
use crate::menus::menu::Aspect;
use crate::panels::settings::preferences::{self, AbLoop};
use crate::platform::timing;
use crate::platform::util::WHEEL_NOTCH;
use crate::speech::speech_ui;
use crate::video::engine::CoreEvent;
use crate::window::{self};
use lanterna_core::input::WheelSteps;
use lanterna_core::{MediaProfile, PlaybackState, Projection, Repeat};
use std::cell::OnceCell;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::ExitProcess;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, KillTimer, PostMessageW, SW_HIDE, SetTimer, ShowWindow, WM_CLOSE,
};

impl App {
    pub fn new(init: AppInit) -> App {
        let AppInit {
            hwnd,
            container,
            opts,
            settings,
            config_dir,
            data_dir,
            thumb_dir,
            speech_dirs,
            libmpv,
            engine,
            events,
            win,
        } = init;
        let loading = opts.starts_with_media;
        let speech = speech_ui::SpeechUi::new(speech_dirs, &events, hwnd, opts.measure);
        let cast = crate::cast::CastState::new(&events);
        let dpi = opts.dpi_override.unwrap_or_else(|| window::dpi_of(hwnd));
        let center_first_video = settings.window.is_none();
        App {
            hwnd,
            container,
            opts,
            settings,
            config_dir,
            data_dir: data_dir.clone(),
            libmpv,
            thumb_dir,
            registry_auto_update: OnceCell::new(),
            startup_version_checked: false,
            update_checked: false,
            update_check: crate::panels::settings::settings_panel::UpdateCheckStatus::Idle,
            manual_update_ready: false,
            engine,
            events,
            ui: None,
            rebuild_pending: false,
            rebuild_attempts: 0,
            needs_commit: false,
            dirty_bar: true,
            dirty_empty: true,
            scale: dpi as f32 / 96.0,
            anim: Animator::default(),
            anim_timer: false,
            working_timer: false,
            win,
            audio_resize_start: None,
            panel_drag: None,
            in_move_loop: false,
            center_first_video,
            video_fit_pending: None,
            integrations: integrations::Integrations::default(),
            language_updates: language::LanguageUpdates::default(),
            cast,
            remote: crate::phone_remote::PhoneRemote::default(),
            speech,
            subtitle_sync: crate::tracks::sync::SubtitleUi::default(),
            transcript: crate::transcript::TranscriptUi::new(),
            pending_menu: None,
            menu_open: false,
            repeat: Repeat::Off,
            ab_loop: AbLoop::Off,
            shuffled: false,
            fill_screen: false,
            devices: preferences::Devices::default(),
            recent: recent_ui::History::default(),
            aspect: Aspect::Auto,
            topmost: false,
            settings_open: false,
            statistics_poll: None,
            image_info_poll: None,
            photo_edit: Default::default(),
            address_dialog_open: false,
            about_open: false,
            convert_open: false,
            convert: Default::default(),
            shortcuts_open: false,
            playlist_open: false,
            gear_open: false,
            gear_status: None,
            dirty_settings: false,
            st: PlaybackState {
                speed: 1.0,
                ..PlaybackState::default()
            },
            file_prefs: lanterna_core::FilePrefs::default(),
            log_colors: Default::default(),
            lut_target: None,
            info: None,
            last_subtitle_track: None,
            last_secondary_subtitle_track: None,
            has_media: false,
            profile: MediaProfile::default(),
            loading,
            stepping: false,
            engine_ready: false,
            folder: None,
            show_remaining: false,
            title: String::new(),
            controls_visible: false,
            sub_inset: (None, 0),
            last_activity: Instant::now(),
            mouse: (-1, -1),
            mouse_inside: false,
            leave_tracked: false,
            hover: None,
            pressed: None,
            drag: Drag::None,
            press: None,
            ignore_next_up: false,
            wheel_rest: WheelSteps::new(f64::from(WHEEL_NOTCH)),
            focus: None,
            focus_visible: false,
            scrub: None,
            seek_shown: None,
            osd_alpha: 0.0,
            osd_message: None,
            glyph_progress: 1.0,
            thumbs: None,
            cover: None,
            thumb_wanted: None,
            thumb_shown_for: None,
            last_tooltip: None,
            bar_tooltip_candidate: None,
            bar_tooltip_for: None,
            volume_opening: Default::default(),
            projection: Projection::flat(),
            proj_choice: None,
            look: None,
            image_pan: None,
            model_drag: None,
            pinch_distance: None,
            model: Default::default(),
            inertia: None,
            inertia_t: Instant::now(),
            view_reset: None,
            orient_pressed: false,
            epoch: Instant::now(),
            series: crate::series::SeriesState::new(),
            shutting_down: false,
            closing_engine: false,
            closing_recent: false,
            pending_window_drag: None,
        }
    }

    /// Creates the UI layer. Called once the window is visible.
    pub fn init_ui(&mut self) {
        let client = window::client_size(self.hwnd);
        match Ui::new(self.hwnd, self.scale, client) {
            Ok(ui) => self.ui = Some(ui),
            Err(e) => {
                // The GPU may be resetting (typical at logon): the rebuild path retries on a
                // timer, so the window does not stay black until the next start.
                let delay = rebuild_retry_delay_ms(self.rebuild_attempts);
                log::error!("cannot create the UI layer ({e}); retrying in {delay} ms");
                self.rebuild_pending = true;
                self.rebuild_attempts = self.rebuild_attempts.saturating_add(1);
                // SAFETY: plain timer call on our own window.
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_REBUILD, delay, None);
                }
            }
        }
        if self.ui.is_some() {
            self.after_geometry_change();
        }
        if self.loading {
            self.show_controls();
        } else if !self.opts.measure {
            // If no file is opened, check for updates 10 s after startup.
            // (The search for TVs starts below in every case.)
            // SAFETY: plain timer call on our own window.
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_UPDATE, 10_000, None);
            }
        }
        if !self.opts.measure {
            self.schedule_cast_search();
        }
        self.redraw_all();
    }

    pub(crate) fn client(&self) -> (i32, i32) {
        window::client_size(self.hwnd)
    }

    pub(crate) fn rebuild_ui(&mut self) {
        log::warn!("rebuilding the UI layer");
        self.rebuild_pending = false;
        self.release_gear_capture();
        self.park_photo_edit();
        self.ui = None;
        let client = self.client();
        match Ui::new(self.hwnd, self.scale, client) {
            Ok(ui) => {
                self.ui = Some(ui);
                self.rebuild_attempts = 0;
                // SAFETY: plain timer call on our own window.
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_REBUILD);
                }
            }
            Err(e) => {
                // The GPU may still be resetting (typical right after a resume): try again later.
                let delay = rebuild_retry_delay_ms(self.rebuild_attempts);
                log::error!("cannot rebuild the UI layer ({e}); retrying in {delay} ms");
                self.rebuild_pending = true;
                self.rebuild_attempts = self.rebuild_attempts.saturating_add(1);
                // SAFETY: plain timer call on our own window.
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_REBUILD, delay, None);
                }
                return;
            }
        }
        // The new layer has no panel: close whatever the app believed was open, so both agree.
        if !self.restore_photo_edit() {
            self.close_settings();
        }
        if std::mem::take(&mut self.volume_opening).closing {
            // SAFETY: plain timer call on our own window.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_VOLUME_COLLAPSE);
            }
        }
        if self.win.is_compact() {
            self.sync_layout();
            self.sync_audio_labels();
            if let Some(ui) = &mut self.ui {
                ui.set_audio_cover(self.cover.clone());
            }
        } else if self.win.is_pip() {
            self.with_ui(|ui| ui.set_pip(true));
        } else {
            self.sync_layout();
        }
        if self.empty_visible() {
            self.sync_recent_view();
        }
        // The new layer shows the 3D model that is open again.
        self.model_attach_chain();
        // Restore the bar model before after_geometry_change() reconciles keyboard focus.
        self.sync_bar();
        self.after_geometry_change();
        if let Some(id) = self.focus
            && let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id))
        {
            w.focused = self.focus_visible;
        }
        self.sync_volume_expand();
        self.redraw_all();
    }

    /// The retry timer of a failed rebuild.
    pub fn on_rebuild_timer(&mut self) {
        if self.rebuild_pending {
            self.rebuild_ui();
        } else {
            // SAFETY: plain timer call on our own window.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_REBUILD);
            }
        }
    }

    /// The system resumed from sleep or the displays changed: draw once so a lost graphics device is
    /// noticed now instead of at the next input.
    pub fn on_display_or_power_change(&mut self) {
        self.dirty_bar = true;
        self.dirty_empty = true;
        self.dirty_settings = true;
        self.needs_commit = true;
        self.sync_hdr_screen();
        self.flush();
    }

    pub(crate) fn gfx_failed(&mut self, e: windows::core::Error) {
        log::warn!("graphics error: {e}");
        if is_device_lost(e.code()) {
            self.rebuild_pending = true;
        }
    }

    pub(crate) fn with_ui(&mut self, f: impl FnOnce(&mut Ui) -> windows::core::Result<()>) {
        if let Some(ui) = self.ui.as_mut() {
            self.needs_commit = true;
            if let Err(e) = f(ui) {
                self.gfx_failed(e);
            }
        }
    }

    /// Hides the window and stops every timer of the app: nothing may tick and repaint while the
    /// engine and the jobs shut down, however the session ends.
    fn hide_and_stop_timers(&self) {
        // SAFETY: plain window calls on our own window.
        unsafe {
            for id in ALL_TIMERS {
                let _ = KillTimer(Some(self.hwnd), id);
            }
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn close_requested(&mut self) {
        if self.shutting_down
            || self.leave_editor_for(App::close_requested)
            || self.convert_holds_close()
        {
            return;
        }
        self.shutting_down = true;
        self.stop_phone_remote();
        self.series.session.close_intro();
        self.stop_statistics_poll();
        self.stop_image_info();
        self.save_settings();
        self.hide_and_stop_timers();
        self.thumbs = None;
        self.integrations = integrations::Integrations::default();
        self.convert_shutdown();
        self.cast_shutdown();
        self.speech_shutdown();
        self.cancel_subtitle_sync(false);
        self.closing_recent = self.stop_recent();
        self.closing_engine = self.engine_ready || self.has_media || self.engine.has_player();
        self.engine.shutdown();
        if self.closing_engine || self.closing_recent {
            // Safety net: if mpv ever hangs while stopping, do not leave a zombie process.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(5));
                log::error!("shutdown watchdog fired");
                // SAFETY: terminating our own process.
                unsafe { ExitProcess(0) };
            });
        } else {
            self.destroy_window();
        }
    }

    /// Windows is ending the session (shutdown, restart, log off, or a Restart Manager close):
    /// saves the settings and the resume position synchronously, because the process can be killed
    /// as soon as the handler returns. No UI, no animation, and it never waits for later messages.
    pub fn end_session(&mut self, flags: u32) {
        let action = end_session_action(flags);
        let already = self.shutting_down;
        if !already {
            self.shutting_down = true;
            self.stop_phone_remote();
            self.series.session.close_intro();
            self.stop_statistics_poll();
            self.stop_image_info();
            self.save_settings();
            self.hide_and_stop_timers();
            self.thumbs = None;
            self.integrations = integrations::Integrations::default();
            // A conversion is stopped, with no question and no wait.
            self.convert_stop();
            // Jobs that start child processes are told to stop. The TV is told to stop in the
            // background and waited for below, inside the time of the loop that waits for the engine.
            self.cast.mode.quit();
            self.speech_shutdown();
            self.cancel_subtitle_sync(false);
            self.closing_recent = self.stop_recent();
            self.closing_engine = self.engine_ready || self.has_media || self.engine.has_player();
            // The worker saves the resume position first, then stops mpv.
            self.engine.shutdown();
        }
        // Wait (bounded) for the worker, so the position is on disk before we return.
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while (self.closing_engine || self.closing_recent) && std::time::Instant::now() < deadline {
            for event in self.events.drain() {
                match event {
                    CoreEvent::ShutdownDone => self.closing_engine = false,
                    CoreEvent::RecentStopped => self.closing_recent = false,
                    _ => {}
                }
            }
            if self.closing_engine || self.closing_recent {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        // What is left of the time goes to the stop on its way to the TV.
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        self.cast.mode.stops().wait(left);
        if action == EndSessionAction::SaveAndClose || already {
            self.destroy_window();
        }
    }

    pub(crate) fn destroy_window(&self) {
        // SAFETY: destroying our own window; WM_DESTROY posts the quit message.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    pub(crate) fn save_settings(&mut self) {
        if self.opts.measure {
            return;
        }
        // The state holds the user's volume, never the faded output.
        self.settings.volume = self.st.volume.round().clamp(0.0, lanterna_core::VOLUME_MAX) as u32;
        if !self.win.is_compact()
            && crate::app::geometry_is_the_users(self.video_fit_pending)
            && let Some(g) = window::capture_geometry(self.hwnd, &self.win)
        {
            self.settings.window = Some(g);
        }
        if let Err(e) = self.settings.save(&self.config_dir) {
            log::warn!("cannot save settings: {e}");
        }
        if let Some(width) = self.win.audio_width {
            let dir = self.config_dir.clone();
            self.engine.run("save audio width", move |_| {
                lanterna_core::common::audio_window::save_width(&dir, width)
            });
        }
        if let Some(height) = self.win.panel_remembered {
            let dir = self.config_dir.clone();
            self.engine.run("save audio panel height", move |_| {
                lanterna_core::common::audio_window::save_panel_height(&dir, height)
            });
        }
    }

    pub fn request_close(&self) {
        // SAFETY: posting to our own window.
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    pub fn on_measure_timer(&mut self) {
        timing::emit();
        self.request_close();
    }
}

/// Where the thumbnail cache lives: `%LOCALAPPDATA%\Lanterna\thumbnails`, so a roaming profile does not
/// carry it around. A run with `--profile-dir` keeps it inside the profile.
pub fn thumbnails_dir(
    data_dir: &std::path::Path,
    local_app_data: Option<&std::path::Path>,
) -> std::path::PathBuf {
    match local_app_data {
        Some(local) => local.join("Lanterna").join("thumbnails"),
        None => data_dir.join("thumbnails"),
    }
}

/// `%LOCALAPPDATA%` (the non-roaming data folder), when the shell knows it.
pub fn local_app_data() -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT};
    lanterna_kit::util::known_folder(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT).ok()
}

/// Delay before the next try after `attempts` failed rebuilds in a row: 0.5 s, doubling up to 8 s.
fn rebuild_retry_delay_ms(attempts: u32) -> u32 {
    500u32.saturating_mul(1 << attempts.min(4))
}

fn is_device_lost(code: windows::core::HRESULT) -> bool {
    // DXGI_ERROR_DEVICE_REMOVED, DEVICE_HUNG, DEVICE_RESET, DRIVER_INTERNAL_ERROR and D2DERR_RECREATE_TARGET.
    matches!(
        code.0 as u32,
        0x887A0005 | 0x887A0006 | 0x887A0007 | 0x887A0020 | 0x8899000C
    )
}

#[cfg(test)]
mod tests;
