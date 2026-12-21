//! The seek and volume sliders, the tooltip and the thumbnails.

use crate::app::App;
use crate::app::{Drag, TIMER_THUMB, WM_THUMB};
use crate::controls::osd::Osd;
use crate::controls::thumb::{ThumbRequest, ThumbResult, ThumbWorker};
use crate::draw::TooltipView;
use crate::draw::widgets::WidgetId;
use crate::platform::util::fmt_time;
use crate::strings::{self, Key};
use crate::theme;
use lanterna_core::SeekPrecision;
use std::path::PathBuf;
use std::time::Instant;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

impl App {
    fn slider_fraction(&self, id: WidgetId, x_px: i32) -> f32 {
        let Some(ui) = self.ui.as_ref() else {
            return 0.0;
        };
        ui.bar
            .widget(id)
            .map_or(0.0, |w| w.fraction_at(ui.bar_local_x(x_px)))
    }

    pub(crate) fn scrub_to(&mut self, x_px: i32, release: bool) {
        let dur = self.view_duration();
        if dur <= 0.0 {
            return;
        }
        let target = f64::from(self.slider_fraction(WidgetId::Seek, x_px)) * dur;
        if release {
            self.seek_to(target, SeekPrecision::Exact);
            return;
        }
        if !self.cast_active() {
            self.recent_user_seeked();
            self.engine.run_keyed("seek", move |p| {
                p.seek_absolute_with(target, SeekPrecision::Keyframes)
            });
        }
        self.scrub = Some(target);
        self.sync_bar();
    }

    pub(crate) fn seek_to(&mut self, value: f64, precision: SeekPrecision) -> bool {
        let duration = self.view_duration();
        if !value.is_finite() || duration <= 0.0 {
            return false;
        }
        if self.cast_active() {
            self.cast_seek_to(value);
        } else {
            let target = value.clamp(0.0, duration);
            self.recent_user_seeked();
            self.engine
                .run_keyed("seek", move |p| p.seek_absolute_with(target, precision));
            self.scrub = None;
            self.seek_shown = Some((target, Instant::now() + theme::SEEK_SETTLE));
            self.sync_bar();
        }
        true
    }

    pub(crate) fn volume_to(&mut self, x_px: i32) {
        let v = (f64::from(self.slider_fraction(WidgetId::Volume, x_px)) * 100.0).round();
        self.set_volume(v, true);
    }

    pub(crate) fn passthrough_active(&self) -> bool {
        self.st.audio_passthrough && !self.cast_active()
    }

    pub(crate) fn passthrough_volume_notice(&mut self) -> bool {
        if self.passthrough_active() {
            self.osd(Key::VolumePassthrough);
            return true;
        }
        false
    }

    pub(crate) fn set_volume(&mut self, v: f64, unmute: bool) {
        if self.cast_active() {
            return self.cast_set_volume(v);
        }
        if self.passthrough_volume_notice() {
            return;
        }
        let v = v.clamp(0.0, 130.0);
        self.st.volume = v;
        if self.series.fade.base.is_some() {
            // The user's own level while the sleep timer fades the sound.
            self.series.fade.base = Some(v);
        }
        self.engine.run_keyed("volume", move |p| p.set_volume(v));
        if unmute && self.st.muted && v > 0.0 {
            self.st.muted = false;
            self.engine.run("unmute", |p| p.set_muted(false));
        }
        self.sync_bar();
        self.osd(Osd::Volume(v));
    }

    /// Shows or hides the seek tooltip according to the pointer.
    pub(crate) fn update_tooltip(&mut self) {
        let over_seek = self.controls_visible
            && self.mouse_inside
            && (self.drag == Drag::Seek
                || (self.drag == Drag::None
                    && self.pressed.is_none()
                    && self.hover == Some(WidgetId::Seek)));
        let dur = self.view_duration();
        if !over_seek || dur <= 0.0 {
            if self.last_tooltip.take().is_some() {
                self.with_ui(|ui| {
                    ui.set_tooltip(None)?;
                    ui.set_thumb(None)
                });
                self.thumb_wanted = None;
                self.thumb_shown_for = None;
                if !self.win.audio
                    && let Some(w) = &self.thumbs
                {
                    w.cancel();
                }
                // SAFETY: plain timer call.
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_THUMB);
                }
            }
            return;
        }
        let secs = f64::from(self.slider_fraction(WidgetId::Seek, self.mouse.0)) * dur;
        let mut text = fmt_time(secs);
        if let Some(info) = &self.info
            && let Some((i, c)) = info
                .chapters
                .iter()
                .enumerate()
                .rev()
                .find(|(_, c)| c.start <= secs + 0.001)
            && !c.title.is_empty()
        {
            text = strings::chapter_tooltip(&text, &strings::chapter(i, &c.title));
        }
        let with_thumb = !self.win.audio
            && self.info.as_ref().is_some_and(|i| i.video_width > 0)
            && self.media_preview_allowed()
            && !self.thumbs.as_ref().is_some_and(ThumbWorker::unavailable)
            && self.engine_ready;
        let view = TooltipView {
            text,
            anchor_px: self.mouse.0 as f32,
            with_thumb,
        };
        if self.last_tooltip.as_ref() != Some(&view) {
            let v = view.clone();
            self.with_ui(|ui| ui.set_tooltip(Some(v)));
            self.last_tooltip = Some(view);
        }
        if with_thumb && self.thumb_wanted.is_none_or(|t| (t - secs).abs() > 0.2) {
            self.thumb_wanted = Some(secs);
            // SAFETY: plain timer call; each move restarts the debounce.
            unsafe {
                SetTimer(
                    Some(self.hwnd),
                    TIMER_THUMB,
                    theme::THUMB_DEBOUNCE.as_millis() as u32,
                    None,
                );
            }
        }
    }

    pub fn on_thumb_timer(&mut self) {
        // SAFETY: plain timer call.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_THUMB);
        }
        if self.win.audio || !self.media_preview_allowed() {
            return;
        }
        let (Some(secs), Some(info)) = (self.thumb_wanted, self.info.as_ref()) else {
            return;
        };
        if self.thumb_shown_for.is_some_and(|t| (t - secs).abs() < 0.2) {
            return;
        }
        let path = PathBuf::from(&info.path);
        self.thumb_worker()
            .request(ThumbRequest::Frame { path, secs });
    }

    pub(crate) fn thumb_worker(&mut self) -> &ThumbWorker {
        self.thumbs.get_or_insert_with(|| {
            ThumbWorker::spawn(
                self.libmpv.clone(),
                self.thumb_dir.clone(),
                self.hwnd,
                WM_THUMB,
            )
        })
    }

    pub fn on_thumb_ready(&mut self) {
        match self.thumbs.as_ref().and_then(ThumbWorker::take_result) {
            Some(ThumbResult::Cover(cover)) => self.on_cover_ready(cover),
            Some(ThumbResult::Next { path, image }) => self.on_next_thumb(path, image),
            Some(ThumbResult::Frame { secs, image })
                if !self.win.audio
                    && self.media_preview_allowed()
                    && self.last_tooltip.as_ref().is_some_and(|v| v.with_thumb) =>
            {
                self.thumb_shown_for = Some(secs);
                let view = self.last_tooltip.clone();
                self.with_ui(|ui| {
                    ui.set_thumb(Some(&image))?;
                    ui.set_tooltip(view)
                });
                self.flush();
            }
            _ => {}
        }
    }
}
