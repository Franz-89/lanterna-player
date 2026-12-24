//! The animation timer and the animated values.

use crate::app::App;
use crate::app::{ANIM_INTERVAL_MS, TIMER_ANIM};
use crate::draw::Ui;
use crate::draw::anim::Target;
use crate::draw::widgets::WidgetId;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// Display refresh interval for smooth animations, falling back to 60 Hz when unavailable.
fn anim_interval_ms() -> u32 {
    let mut timing = DWM_TIMING_INFO {
        cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    // SAFETY: plain DWM query with sized output struct.
    if unsafe {
        DwmGetCompositionTimingInfo(windows::Win32::Foundation::HWND::default(), &mut timing)
    }
    .is_ok()
        && timing.rateRefresh.uiNumerator > 0
        && timing.rateRefresh.uiDenominator > 0
    {
        let hz =
            f64::from(timing.rateRefresh.uiNumerator) / f64::from(timing.rateRefresh.uiDenominator);
        if (30.0..=240.0).contains(&hz) {
            return (1000.0 / hz).round().clamp(4.0, 33.0) as u32;
        }
    }
    ANIM_INTERVAL_MS
}

impl App {
    pub(crate) fn next_countdown_animating(&self) -> bool {
        self.series.next_shown
            && !self.st.paused
            && self.series_prompts_allowed()
            && self
                .ui
                .as_ref()
                .and_then(|u| u.prompts.next.as_ref())
                .and_then(|p| p.countdown)
                .is_some_and(|c| c.running)
    }

    fn current_value(&self, target: Target) -> f32 {
        match target {
            Target::Controls => self.ui.as_ref().map_or(0.0, Ui::controls_t),
            Target::Osd => self.osd_alpha,
            Target::Glyph => self.glyph_progress,
            Target::Settings => self.ui.as_ref().map_or(0.0, Ui::settings_t),
            Target::ViewReset => 0.0,
            Target::VolumeExpand => self.ui.as_ref().map_or(0.0, Ui::volume_expand_t),
            Target::Hover(id) => self
                .ui
                .as_ref()
                .and_then(|u| {
                    u.bar
                        .widget(id)
                        .or_else(|| u.empty_widgets.iter().find(|w| w.id == id))
                })
                .map_or(0.0, |w| w.hover_t),
        }
    }

    pub(crate) fn animate(&mut self, target: Target, to: f32, dur: Duration) {
        let from = self.current_value(target);
        self.anim.start(target, from, to, dur, Instant::now());
        self.arm_anim_timer();
    }

    pub(crate) fn arm_anim_timer(&mut self) {
        if (self.anim.is_active()
            || self.inertia.is_some()
            || self.next_countdown_animating()
            || self.model_animating())
            && !self.anim_timer
        {
            self.anim_timer = true;
            // SAFETY: plain timer call on our own window.
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_ANIM, anim_interval_ms(), None);
            }
        }
    }

    pub fn on_anim_timer(&mut self) {
        let values = self.anim.tick(Instant::now());
        for (target, v) in values {
            match target {
                Target::Controls => self.with_ui(|ui| ui.set_controls(v)),
                Target::Osd => {
                    if v <= 0.0 && self.osd_alpha > 0.0 {
                        self.osd_message = None;
                    }
                    self.osd_alpha = v;
                    self.with_ui(|ui| ui.set_osd_opacity(v));
                }
                Target::Glyph => {
                    self.glyph_progress = v;
                    self.with_ui(|ui| {
                        if v >= 1.0 {
                            ui.hide_glyph()
                        } else {
                            ui.set_glyph_progress(v)
                        }
                    });
                }
                Target::Settings => {
                    self.with_ui(|ui| ui.set_settings_t(v));
                    if v <= 0.0 && !self.settings_open {
                        self.with_ui(Ui::close_settings);
                        if self.series_prompts_allowed() {
                            self.on_series_timer();
                        }
                    }
                }
                Target::ViewReset => self.apply_view_reset(v),
                Target::VolumeExpand => {
                    let was_vol = self
                        .ui
                        .as_ref()
                        .and_then(|u| u.bar.widget(WidgetId::Volume))
                        .is_some_and(|w| w.visible);
                    self.with_ui(|ui| {
                        ui.set_volume_expand(v);
                        Ok(())
                    });
                    self.dirty_bar = true;
                    let now_vol = self
                        .ui
                        .as_ref()
                        .and_then(|u| u.bar.widget(WidgetId::Volume))
                        .is_some_and(|w| w.visible);
                    if v <= 0.0 {
                        self.schedule_idle();
                    }
                    if was_vol != now_vol {
                        self.uia_sync_bar_events();
                    }
                }
                Target::Hover(id) => {
                    if let Some(w) = self.ui.as_mut().and_then(|u| u.widget_mut(id)) {
                        w.hover_t = v;
                    }
                    if id.is_empty_state() {
                        self.dirty_empty = true;
                    } else {
                        self.dirty_bar = true;
                    }
                }
            }
        }
        self.tick_inertia();
        self.model_tick();
        if self.next_countdown_animating() {
            self.needs_commit = true;
        }
        if !self.controls_visible {
            self.sync_sub_inset();
        }
        if !self.anim.is_active()
            && self.inertia.is_none()
            && !self.next_countdown_animating()
            && !self.model_animating()
        {
            self.anim_timer = false;
            // SAFETY: plain timer call.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
            }
        }
        self.flush();
    }
}
