//! The seek and volume sliders, the tooltip (seek preview and bar buttons) and the thumbnails.

use crate::app::App;
use crate::app::{Drag, TIMER_BAR_TOOLTIP, TIMER_THUMB, TIMER_VOLUME_COLLAPSE, WM_THUMB};
use crate::controls::osd::Osd;
use crate::controls::thumb::{ThumbRequest, ThumbResult, ThumbWorker};
use crate::draw::TooltipView;
use crate::draw::anim::Target;
use crate::draw::widgets::WidgetId;
use crate::input::{self, Command};
use crate::platform::util::fmt_bar_time;
use crate::strings::{self, Key};
use crate::theme;
use lanterna_core::{SeekPrecision, TrackKind};
use std::path::PathBuf;
use std::time::Instant;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// Builds the localized tooltip for a bar button (`"Name (key)"` when bound).
pub(crate) fn tooltip_for_widget(
    id: WidgetId,
    paused: bool,
    ended: bool,
    muted: bool,
    has_subtitles: bool,
    fullscreen: bool,
    show_remaining: bool,
) -> Option<String> {
    let with_key = |label: &str, cmd: Command| -> String {
        match input::tooltip_key(cmd) {
            Some(key) => strings::bar_tooltip_with_key(label, &key),
            None => label.to_string(),
        }
    };
    Some(match id {
        WidgetId::PlayPause => {
            let label = if ended {
                strings::acc_replay()
            } else if paused {
                strings::acc_play()
            } else {
                strings::acc_pause()
            };
            with_key(label, Command::TogglePause)
        }
        WidgetId::Next => with_key(strings::acc_next(), Command::NextFile),
        WidgetId::Mute => with_key(
            if muted {
                strings::acc_unmute()
            } else {
                strings::acc_mute()
            },
            Command::ToggleMute,
        ),
        WidgetId::Subtitles => {
            if !has_subtitles {
                strings::subtitles_unavailable().to_string()
            } else {
                with_key(strings::acc_subtitles(), Command::ToggleSubtitles)
            }
        }
        WidgetId::Settings => strings::settings_title().to_string(),
        WidgetId::Pip => with_key(strings::picture_in_picture(), Command::TogglePip),
        WidgetId::Cast => strings::text(Key::AccCast).to_string(),
        WidgetId::Fullscreen => with_key(
            if fullscreen {
                strings::acc_windowed()
            } else {
                strings::acc_fullscreen()
            },
            Command::ToggleFullscreen,
        ),
        WidgetId::Time => strings::text(if show_remaining {
            Key::ShowElapsedTime
        } else {
            Key::ShowRemainingTime
        })
        .to_string(),
        WidgetId::Chapter => strings::text(Key::AccChapters).to_string(),
        WidgetId::Restore => strings::pip_restore().to_string(),
        WidgetId::Close => strings::pip_close().to_string(),
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VolumeExpandStep {
    None,
    StartExpand,
    CancelPendingExpand,
    ArmCollapseTimer,
    CollapseNow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VolumeExpandState {
    pub expand_wanted: bool,
    pub collapse_armed: bool,
}

pub(crate) fn is_volume_expanded(expand_t: f32, expand_wanted: bool, collapse_armed: bool) -> bool {
    expand_t > 0.0 || expand_wanted || collapse_armed
}

pub(crate) fn decide_volume_expand(
    state: VolumeExpandState,
    wanted: bool,
    controls_visible: bool,
    expand_t: f32,
) -> (VolumeExpandState, VolumeExpandStep) {
    if wanted {
        let next = VolumeExpandState {
            expand_wanted: true,
            collapse_armed: false,
        };
        let step = if !state.expand_wanted {
            VolumeExpandStep::StartExpand
        } else {
            VolumeExpandStep::None
        };
        return (next, step);
    }

    if expand_t <= 0.0 {
        let step = if state.expand_wanted || state.collapse_armed {
            VolumeExpandStep::CancelPendingExpand
        } else {
            VolumeExpandStep::None
        };
        return (
            VolumeExpandState {
                expand_wanted: false,
                collapse_armed: false,
            },
            step,
        );
    }

    if !controls_visible {
        let step = if state.expand_wanted || state.collapse_armed {
            VolumeExpandStep::CollapseNow
        } else {
            VolumeExpandStep::None
        };
        return (
            VolumeExpandState {
                expand_wanted: false,
                collapse_armed: false,
            },
            step,
        );
    }

    if state.expand_wanted && !state.collapse_armed {
        return (
            VolumeExpandState {
                expand_wanted: false,
                collapse_armed: true,
            },
            VolumeExpandStep::ArmCollapseTimer,
        );
    }

    (
        VolumeExpandState {
            expand_wanted: false,
            collapse_armed: state.collapse_armed,
        },
        VolumeExpandStep::None,
    )
}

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

    pub(crate) fn volume_expanded(&self) -> bool {
        let expand_t = self.ui.as_ref().map_or(0.0, |u| u.volume_expand_t());
        is_volume_expanded(
            expand_t,
            self.volume_expand_wanted,
            self.volume_collapse_armed,
        )
    }

    /// Expands the inline volume slider on hover or focus over Mute/Volume, and collapses it
    /// after a short delay once the pointer and focus leave.
    pub(crate) fn sync_volume_expand(&mut self) {
        let hovered = self.mouse_inside
            && self.controls_visible
            && !self.settings_open
            && !self.menu_open
            && (matches!(self.hover, Some(WidgetId::Mute | WidgetId::Volume))
                || self.ui.as_ref().is_some_and(|u| {
                    let bar = u.bar_rect_px();
                    let lx = (self.mouse.0 as f32 - bar.x) / self.scale;
                    let ly = (self.mouse.1 as f32 - bar.y) / self.scale;
                    u.bar.is_in_volume_zone(lx, ly)
                }));
        let focused = matches!(self.focus, Some(WidgetId::Mute | WidgetId::Volume));
        let wanted = self.controls_visible
            && self.has_media
            && !self.win.is_pip()
            && (hovered || focused || self.drag == Drag::Volume);

        let expand_t = self.ui.as_ref().map_or(0.0, |u| u.volume_expand_t());
        let prev = VolumeExpandState {
            expand_wanted: self.volume_expand_wanted,
            collapse_armed: self.volume_collapse_armed,
        };
        let (next, step) = decide_volume_expand(prev, wanted, self.controls_visible, expand_t);
        self.volume_expand_wanted = next.expand_wanted;
        self.volume_collapse_armed = next.collapse_armed;

        if prev.collapse_armed && !next.collapse_armed {
            // SAFETY: plain timer call on our own window.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_VOLUME_COLLAPSE);
            }
        }
        match step {
            VolumeExpandStep::None => {}
            VolumeExpandStep::StartExpand => {
                self.animate(Target::VolumeExpand, 1.0, theme::VOLUME_EXPAND);
            }
            VolumeExpandStep::CancelPendingExpand => {
                self.anim.cancel(Target::VolumeExpand);
            }
            VolumeExpandStep::ArmCollapseTimer => {
                // SAFETY: plain timer call on our own window.
                unsafe {
                    SetTimer(
                        Some(self.hwnd),
                        TIMER_VOLUME_COLLAPSE,
                        theme::VOLUME_COLLAPSE.as_millis() as u32,
                        None,
                    );
                }
            }
            VolumeExpandStep::CollapseNow => {
                self.animate(Target::VolumeExpand, 0.0, theme::VOLUME_EXPAND);
            }
        }
    }

    pub fn on_volume_collapse_timer(&mut self) {
        // SAFETY: plain timer call on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_VOLUME_COLLAPSE);
        }
        self.volume_collapse_armed = false;
        if !self.volume_expand_wanted {
            self.animate(Target::VolumeExpand, 0.0, theme::VOLUME_EXPAND);
            self.schedule_idle();
            self.flush();
        }
    }

    fn disabled_bar_hit(&self) -> Option<WidgetId> {
        if !self.controls_visible || !self.has_media {
            return None;
        }
        let ui = self.ui.as_ref()?;
        let bar = ui.bar_rect_px();
        let (x, y) = (self.mouse.0 as f32, self.mouse.1 as f32);
        bar.contains(x, y)
            .then(|| {
                ui.bar
                    .disabled_hit((x - bar.x) / self.scale, (y - bar.y) / self.scale)
            })
            .flatten()
    }

    fn bar_tooltip_text(&self, id: WidgetId) -> Option<String> {
        let playback = self.playback_view();
        let has_subtitles = self
            .info
            .as_ref()
            .is_some_and(|i| i.tracks.iter().any(|t| t.kind == TrackKind::Subtitle));
        tooltip_for_widget(
            id,
            playback.paused,
            self.st.eof_reached && !self.cast_active(),
            playback.muted,
            has_subtitles,
            self.win.fullscreen,
            self.show_remaining,
        )
    }

    fn bar_widget_center_x_px(&self, id: WidgetId) -> Option<f32> {
        let ui = self.ui.as_ref()?;
        let w = ui.bar.widget(id).filter(|w| w.visible)?;
        Some(ui.bar_rect_px().x + w.rect.center().0 * self.scale)
    }

    pub(crate) fn sync_bar_tooltip(&mut self) {
        let candidate = if self.controls_visible
            && self.mouse_inside
            && self.drag == Drag::None
            && self.pressed.is_none()
            && !self.menu_open
            && !self.settings_open
            && self.hover != Some(WidgetId::Seek)
        {
            self.hover
                .or_else(|| self.disabled_bar_hit())
                .filter(|id| self.bar_tooltip_text(*id).is_some())
        } else {
            None
        };
        if candidate != self.bar_tooltip_candidate {
            self.bar_tooltip_candidate = candidate;
            self.bar_tooltip_for = None;
            // SAFETY: plain timer call on our own window.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_BAR_TOOLTIP);
                if candidate.is_some() {
                    SetTimer(
                        Some(self.hwnd),
                        TIMER_BAR_TOOLTIP,
                        theme::BAR_TOOLTIP_DELAY.as_millis() as u32,
                        None,
                    );
                }
            }
        }
    }

    pub fn on_bar_tooltip_timer(&mut self) {
        // SAFETY: plain timer call on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_BAR_TOOLTIP);
        }
        self.bar_tooltip_for = self.bar_tooltip_candidate;
        self.update_tooltip();
        self.flush();
    }

    fn hide_tooltip(&mut self) {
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
    }

    /// Shows or hides the seek tooltip or a hovered bar-button tooltip according to the pointer.
    pub(crate) fn update_tooltip(&mut self) {
        let over_seek = self.controls_visible
            && self.mouse_inside
            && (self.drag == Drag::Seek
                || (self.drag == Drag::None
                    && self.pressed.is_none()
                    && self.hover == Some(WidgetId::Seek)));
        let dur = self.view_duration();
        if over_seek && dur > 0.0 {
            let secs = f64::from(self.slider_fraction(WidgetId::Seek, self.mouse.0)) * dur;
            let mut text = fmt_bar_time(secs);
            if let Some(info) = &self.info
                && let Some((i, c)) = info
                    .chapters
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(_, c)| c.start <= secs + 0.001)
                && !lanterna_core::media::chapters::is_generic_title(&c.title)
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
            return;
        }

        if self.controls_visible
            && self.mouse_inside
            && self.drag == Drag::None
            && self.pressed.is_none()
            && !self.menu_open
            && !self.settings_open
            && let Some(id) = self.bar_tooltip_for
            && let Some(text) = self.bar_tooltip_text(id)
            && let Some(anchor_px) = self.bar_widget_center_x_px(id)
        {
            self.thumb_wanted = None;
            self.thumb_shown_for = None;
            let view = TooltipView {
                text,
                anchor_px,
                with_thumb: false,
            };
            if self.last_tooltip.as_ref() != Some(&view) {
                let v = view.clone();
                self.with_ui(|ui| {
                    ui.set_thumb(None)?;
                    ui.set_tooltip(Some(v))
                });
                self.last_tooltip = Some(view);
            }
            return;
        }

        self.hide_tooltip();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_tooltips_include_key_from_bindings_and_localised_label() {
        strings::set_language(strings::Lang::It);
        assert_eq!(
            tooltip_for_widget(
                WidgetId::Fullscreen,
                false,
                false,
                false,
                true,
                false,
                false
            )
            .as_deref(),
            Some("Schermo intero (f)")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::PlayPause, true, false, false, true, false, false)
                .as_deref(),
            Some("Riproduci (k)")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Mute, false, false, false, true, false, false).as_deref(),
            Some("Disattiva audio (m)")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Subtitles, false, false, false, true, false, false)
                .as_deref(),
            Some("Sottotitoli (c)")
        );
        assert_eq!(
            tooltip_for_widget(
                WidgetId::Subtitles,
                false,
                false,
                false,
                false,
                false,
                false
            )
            .as_deref(),
            Some("Sottotitoli non disponibili")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Settings, false, false, false, true, false, false)
                .as_deref(),
            Some("Impostazioni")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Pip, false, false, false, true, false, false).as_deref(),
            Some("Picture-in-Picture (i)")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Time, false, false, false, true, false, false).as_deref(),
            Some("Mostra il tempo rimanente")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Time, false, false, false, true, false, true).as_deref(),
            Some("Mostra il tempo trascorso")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Seek, false, false, false, true, false, false),
            None
        );
    }

    #[test]
    fn leaving_speaker_at_zero_width_cancels_pending_expansion() {
        let initial = VolumeExpandState {
            expand_wanted: false,
            collapse_armed: false,
        };
        let (hovered, step) = decide_volume_expand(initial, true, true, 0.0);
        assert_eq!(
            hovered,
            VolumeExpandState {
                expand_wanted: true,
                collapse_armed: false,
            }
        );
        assert_eq!(step, VolumeExpandStep::StartExpand);
        assert!(is_volume_expanded(
            0.0,
            hovered.expand_wanted,
            hovered.collapse_armed
        ));

        // Leave before the first animation tick: no collapse timer is armed and the pending
        // expansion is cancelled so auto-hide is no longer blocked.
        let (left, step) = decide_volume_expand(hovered, false, true, 0.0);
        assert_eq!(
            left,
            VolumeExpandState {
                expand_wanted: false,
                collapse_armed: false,
            }
        );
        assert_eq!(step, VolumeExpandStep::CancelPendingExpand);
        assert!(!is_volume_expanded(
            0.0,
            left.expand_wanted,
            left.collapse_armed
        ));
    }

    #[test]
    fn leaving_after_expansion_arms_collapse_and_hiding_controls_collapses_now() {
        let expanded = VolumeExpandState {
            expand_wanted: true,
            collapse_armed: false,
        };
        let (armed, step) = decide_volume_expand(expanded, false, true, 0.4);
        assert_eq!(
            armed,
            VolumeExpandState {
                expand_wanted: false,
                collapse_armed: true,
            }
        );
        assert_eq!(step, VolumeExpandStep::ArmCollapseTimer);
        assert!(is_volume_expanded(
            0.4,
            armed.expand_wanted,
            armed.collapse_armed
        ));

        // Re-entering cancels the collapse timer and resumes expansion.
        let (reentered, step) = decide_volume_expand(armed, true, true, 0.4);
        assert_eq!(
            reentered,
            VolumeExpandState {
                expand_wanted: true,
                collapse_armed: false,
            }
        );
        assert_eq!(step, VolumeExpandStep::StartExpand);

        // Hiding controls while expanded collapses immediately without arming a delay timer.
        let (hidden, step) = decide_volume_expand(reentered, false, false, 1.0);
        assert_eq!(
            hidden,
            VolumeExpandState {
                expand_wanted: false,
                collapse_armed: false,
            }
        );
        assert_eq!(step, VolumeExpandStep::CollapseNow);
    }
}
