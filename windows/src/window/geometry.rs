//! Window geometry: resizing, fitting the video, DPI changes, full screen and the title.

use crate::app::App;
use crate::app::{VideoFit, forced_fit, video_dimensions};
use crate::audio_mode::frame::{self, PanelDrag, dragged_panel};
use crate::platform::util::wide;
use crate::strings;
use crate::window;
use lanterna_core::common::audio_window::panel_share;
use lanterna_core::media::profile::SessionKind;
use lanterna_core::settings::WindowSize;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, SetWindowTextW,
};
use windows::core::PCWSTR;

impl App {
    pub fn on_size(&mut self) {
        // SAFETY: IsIconic is a plain query.
        if unsafe { IsIconic(self.hwnd) }.as_bool() {
            return;
        }
        if self.win.is_compact() {
            if self.win.audio_size_pending {
                frame::fit_to_audio(self.hwnd, &mut self.win);
            }
        } else {
            if self.video_fit_pending.is_some()
                && self.can_fit_video()
                && let Some(fit) = self.video_fit_pending.take()
            {
                self.apply_video_fit(fit);
            }
            self.place_container();
        }
        self.after_geometry_change();
        self.redraw_all();
        self.model_resized();
    }

    pub(crate) fn can_fit_video(&self) -> bool {
        !self.win.fullscreen && !self.win.is_pip() && window::normal(self.hwnd)
    }

    pub(crate) fn apply_video_fit(&self, fit: VideoFit) {
        window::fit_to_video(
            self.hwnd,
            fit.size,
            self.settings.window_size,
            fit.center_on_monitor,
        );
    }

    pub(crate) fn refit_current_video(&mut self) {
        if self.settings.window_size == WindowSize::Custom {
            self.video_fit_pending = None;
            return;
        }
        if self.win.is_compact() {
            return;
        }
        let Some(info) = &self.info else { return };
        if info.video_width == 0 || info.video_height == 0 {
            return;
        }
        let fit = VideoFit {
            size: video_dimensions(info),
            center_on_monitor: false,
            forced: forced_fit(self.video_fit_pending, false),
        };
        if self.can_fit_video() {
            self.video_fit_pending = None;
            self.apply_video_fit(fit);
        } else {
            // PiP, fullscreen, maximized or minimized: the next return to a normal window uses the new shape.
            self.video_fit_pending = Some(fit);
            if self.win.is_pip() {
                crate::pip::window::refit_pip(self.hwnd, self.display_aspect());
            }
        }
    }

    pub(crate) fn after_geometry_change(&mut self) {
        let (scale, client) = (self.scale, self.client());
        if self.win.is_compact() {
            self.sync_layout();
        }
        if let Some(ui) = self.ui.as_mut() {
            self.needs_commit = true;
            if let Err(e) = ui.set_geometry(scale, client) {
                self.gfx_failed(e);
            }
        }
        if let Some(ui) = self.ui.as_mut() {
            ui.sync_settings_height();
        }
        self.edit_geometry_changed();
        self.reconcile_focus();
        self.uia_sync_bar_events();
        self.dirty_bar = true;
        self.dirty_empty = true;
        self.dirty_settings = true;
        self.sync_sub_inset();
    }

    /// Keeps subtitles above the control bar while it is shown (including its fade-out) and puts
    /// them back once it is gone. Only talks to mpv when the wanted inset changes.
    pub(crate) fn sync_sub_inset(&mut self) {
        if !self.profile.subtitles {
            return;
        }
        let Some(ui) = self.ui.as_ref() else { return };
        let height = ui.client_px().1.max(0) as u32;
        let inset = (self.controls_visible || ui.controls_t() > 0.0).then(|| ui.bar_top_inset_px());
        if self.sub_inset == (inset, height) {
            return;
        }
        self.sub_inset = (inset, height);
        self.engine.run_keyed("subtitle inset", move |p| {
            p.set_subtitle_bottom_inset(inset, height)
        });
    }

    pub fn on_dpi_changed(&mut self, dpi: u32, suggested: RECT) {
        self.scale = self.opts.dpi_override.unwrap_or(dpi) as f32 / 96.0;
        let to = if self.win.is_compact() && !self.win.fullscreen && window::normal(self.hwnd) {
            // The suggested rectangle is the one on the new monitor.
            let work = window::work_area(&suggested);
            let panel = self.win.panel_height;
            let height = frame::compact_height(dpi, work.bottom - work.top, panel);
            frame::dpi_rect(
                frame::rect(suggested),
                height,
                frame::rect(work),
                panel.is_some(),
                self.in_move_loop,
            )
        } else {
            frame::rect(suggested)
        };
        // SAFETY: repositioning our own window to the rectangle Windows suggested.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                to.x as i32,
                to.y as i32,
                to.w as i32,
                to.h as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.taskbar_dpi_changed(dpi);
        // The resize above defers on_size; run it now so the scale applies even if the size did not change.
        self.on_size();
    }

    pub fn on_move_loop_end(&mut self) {
        self.in_move_loop = false;
    }

    pub fn on_enter_size_move(&mut self) {
        self.in_move_loop = true;
        if self.win.is_compact() {
            // A maximized window dragged out to restore it is not a width the user chose.
            self.audio_resize_start = window::normal(self.hwnd).then(|| self.audio_width_dip());
            self.panel_drag = (window::normal(self.hwnd) && self.win.panel_height.is_some())
                .then(|| PanelDrag::new(panel_share(self.audio_height_dip())));
        } else {
            self.win.user_shaped = true;
        }
    }

    pub fn on_exit_size_move(&mut self) {
        let width = self.audio_width_dip();
        if self
            .audio_resize_start
            .take()
            .is_some_and(|start| start != width)
        {
            self.win.audio_width = Some(width);
        }
        let height = self.audio_height_dip();
        if let Some(panel) = self
            .panel_drag
            .take()
            .and_then(|drag| dragged_panel(drag, height))
        {
            frame::set_panel(&mut self.win, Some(panel));
            self.win.panel_remembered = Some(panel);
        }
    }

    /// The user is resizing the framed window from `edge`.
    pub fn on_audio_sizing(&mut self, edge: u32) {
        if let Some(drag) = &mut self.panel_drag {
            drag.sizing(edge);
        }
    }

    fn audio_width_dip(&self) -> u32 {
        self.window_dip(self.client().0)
    }

    fn audio_height_dip(&self) -> u32 {
        self.window_dip(self.client().1)
    }

    fn window_dip(&self, px: i32) -> u32 {
        (px as f32 * 96.0 / window::dpi_of(self.hwnd) as f32).round() as u32
    }

    pub fn toggle_fullscreen(&mut self) {
        window::toggle_fullscreen(self.hwnd, &mut self.win);
        if self.win.is_compact() {
            self.after_geometry_change();
        }
        self.sync_bar();
        self.activity();
    }

    pub(crate) fn set_window_title(&self) {
        let title = if self.profile.session == SessionKind::Music {
            strings::audio_window_title(
                &self.title,
                self.info.as_ref().and_then(|i| i.artist.as_deref()),
            )
        } else {
            strings::window_title(Some(&self.title))
        };
        let text = wide(&title);
        // SAFETY: NUL-terminated string outliving the call.
        unsafe {
            let _ = SetWindowTextW(self.hwnd, PCWSTR(text.as_ptr()));
        }
    }
}
