//! Start-up, teardown and the UI rebuild of the application.

use crate::app::integrations;
use crate::app::{
    App, AppInit, Drag, EndSessionAction, TIMER_ANIM, TIMER_CAST_RECAST, TIMER_CAST_SEARCH,
    TIMER_CAST_TICK, TIMER_CLICK, TIMER_IDLE, TIMER_INTEGRATE, TIMER_MEASURE, TIMER_MEASURE_LIMIT,
    TIMER_OSD, TIMER_THUMB, TIMER_UPDATE, TIMER_WORKING, end_session_action,
};
use crate::draw::Ui;
use crate::draw::anim::Animator;
use crate::empty_state::recent_ui;
use crate::i18n::language;
use crate::menus::menu::Aspect;
use crate::panels::settings::preferences::{self, AbLoop};
use crate::platform::timing;
use crate::speech::{auto_translate_ui, speech_ui, translate_ui};
use crate::video::engine::CoreEvent;
use crate::window::{self};
use lanterna_core::{PlaybackState, Projection, Repeat};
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
            speech_dirs,
            libmpv,
            engine,
            events,
            win,
        } = init;
        let loading = opts.starts_with_media;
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
            thumb_dir: data_dir.join("thumbnails"),
            registry_auto_update: OnceCell::new(),
            startup_version_checked: false,
            update_checked: false,
            update_check: crate::panels::settings::settings_panel::UpdateCheckStatus::Idle,
            manual_update_ready: false,
            engine,
            events,
            ui: None,
            rebuild_pending: false,
            needs_commit: false,
            dirty_bar: true,
            dirty_empty: true,
            scale: dpi as f32 / 96.0,
            anim: Animator::default(),
            anim_timer: false,
            working_timer: false,
            win,
            audio_resize_start: None,
            center_first_video,
            video_fit_pending: None,
            integrations: integrations::Integrations::default(),
            language_updates: language::LanguageUpdates::default(),
            cast: crate::cast::CastState::new(),
            speech: speech_ui::SpeechUi::new(speech_dirs),
            auto: auto_translate_ui::AutoUi::default(),
            translate: translate_ui::TranslateUi::new(),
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
            about_open: false,
            shortcuts_open: false,
            playlist_open: false,
            dirty_settings: false,
            st: PlaybackState {
                speed: 1.0,
                ..PlaybackState::default()
            },
            file_prefs: lanterna_core::FilePrefs::default(),
            info: None,
            has_media: false,
            loading,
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
            wheel_rest: Default::default(),
            focus: None,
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
            projection: Projection::flat(),
            proj_choice: None,
            look: None,
            inertia: None,
            inertia_t: Instant::now(),
            view_reset: None,
            orient_pressed: false,
            epoch: Instant::now(),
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
                log::error!("cannot create the UI layer: {e}");
                return;
            }
        }
        self.after_geometry_change();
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
        log::warn!("graphics device lost, rebuilding the UI layer");
        self.rebuild_pending = false;
        self.ui = None;
        let client = self.client();
        match Ui::new(self.hwnd, self.scale, client) {
            Ok(ui) => self.ui = Some(ui),
            Err(e) => {
                log::error!("cannot rebuild the UI layer: {e}");
                return;
            }
        }
        self.after_geometry_change();
        if self.win.audio {
            self.sync_audio_labels();
            if let Some(ui) = &mut self.ui {
                ui.set_audio_cover(self.cover.clone());
            }
        }
        if self.empty_visible() {
            self.sync_recent_view();
        }
        self.redraw_all();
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

    pub fn close_requested(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        self.save_settings();
        // SAFETY: plain window calls on our own window.
        unsafe {
            for id in [
                TIMER_ANIM,
                TIMER_IDLE,
                TIMER_CLICK,
                TIMER_OSD,
                TIMER_THUMB,
                TIMER_MEASURE,
                TIMER_MEASURE_LIMIT,
                TIMER_INTEGRATE,
                TIMER_UPDATE,
                TIMER_CAST_SEARCH,
                TIMER_CAST_TICK,
                TIMER_CAST_RECAST,
                TIMER_WORKING,
            ] {
                let _ = KillTimer(Some(self.hwnd), id);
            }
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.thumbs = None;
        self.integrations = integrations::Integrations::default();
        self.cast_shutdown();
        self.speech_shutdown();
        self.translation_shutdown();
        self.closing_recent = self.stop_recent();
        self.closing_engine = self.engine_ready || self.has_media;
        if self.closing_engine {
            self.engine.shutdown();
        }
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
            self.auto.question_withdrawn(false);
            self.save_settings();
            // SAFETY: plain window calls on our own window.
            unsafe {
                for id in [
                    TIMER_ANIM,
                    TIMER_IDLE,
                    TIMER_CLICK,
                    TIMER_OSD,
                    TIMER_THUMB,
                    TIMER_MEASURE,
                    TIMER_MEASURE_LIMIT,
                    TIMER_INTEGRATE,
                    TIMER_UPDATE,
                    TIMER_WORKING,
                ] {
                    let _ = KillTimer(Some(self.hwnd), id);
                }
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.thumbs = None;
            self.integrations = integrations::Integrations::default();
            self.closing_recent = self.stop_recent();
            self.closing_engine = self.engine_ready || self.has_media;
            if self.closing_engine {
                // The worker saves the resume position first, then stops mpv.
                self.engine.shutdown();
            }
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
        self.settings.volume = self.st.volume.round().clamp(0.0, 130.0) as u32;
        if !self.win.audio
            && self.video_fit_pending.is_none()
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
                Ok(crate::audio_mode::frame::save_audio_width(&dir, width)?)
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

fn is_device_lost(code: windows::core::HRESULT) -> bool {
    // DXGI_ERROR_DEVICE_REMOVED, DEVICE_HUNG, DEVICE_RESET and D2DERR_RECREATE_TARGET.
    matches!(
        code.0 as u32,
        0x887A0005 | 0x887A0006 | 0x887A0007 | 0x8899000C
    )
}

#[cfg(test)]
mod tests;
