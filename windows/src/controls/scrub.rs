//! The seek and volume sliders, the tooltip (seek preview and bar buttons) and the thumbnails.

use crate::app::App;
use crate::app::{Drag, TIMER_BAR_TOOLTIP, TIMER_THUMB, TIMER_VOLUME_COLLAPSE, WM_THUMB};
use crate::controls::bottom_bar::VolumeTrack;
use crate::controls::osd::Osd;
use crate::controls::thumb::{ThumbRequest, ThumbResult, ThumbWorker};
use crate::draw::TooltipView;
use crate::draw::anim::Target;
use crate::draw::widgets::WidgetId;
use crate::input::{self, Command};
use crate::platform::util::{Rect, fmt_bar_time};
use crate::strings::{self, Key};
use crate::theme;
use lanterna_core::{SeekPrecision, TrackKind, VOLUME_MAX};
use std::path::PathBuf;
use std::time::Instant;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// Inputs for building a bar button's localized tooltip.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TooltipState {
    pub paused: bool,
    pub ended: bool,
    pub muted: bool,
    pub has_subtitles: bool,
    pub fullscreen: bool,
    pub show_remaining: bool,
    pub image_zoomed: bool,
    pub slideshow: bool,
    pub motion: bool,
    pub scope: Option<input::KeyScope>,
}

/// Builds the localized tooltip for a bar button (`"Name (key)"` when bound).
pub(crate) fn tooltip_for_widget(id: WidgetId, state: TooltipState) -> Option<String> {
    let scope = state.scope.unwrap_or(input::KeyScope::Timed);
    let with_key = |label: &str, cmd: Command| -> String {
        match input::tooltip_key(cmd, scope) {
            Some(key) => strings::bar_tooltip_with_key(label, &key),
            None => label.to_string(),
        }
    };
    Some(match id {
        WidgetId::Previous => with_key(strings::acc_previous(), Command::PreviousFile),
        WidgetId::PlayPause => {
            let label = if state.ended {
                strings::acc_replay()
            } else if state.paused {
                strings::acc_play()
            } else {
                strings::acc_pause()
            };
            with_key(label, Command::TogglePause)
        }
        WidgetId::Next => with_key(strings::acc_next(), Command::NextFile),
        WidgetId::Mute => with_key(
            if state.muted {
                strings::acc_unmute()
            } else {
                strings::acc_mute()
            },
            Command::ToggleMute,
        ),
        WidgetId::Subtitles => {
            if !state.has_subtitles {
                strings::subtitles_unavailable().to_string()
            } else {
                with_key(strings::acc_subtitles(), Command::ToggleSubtitles)
            }
        }
        WidgetId::Zoom => with_key(
            strings::text(if state.image_zoomed {
                Key::ZoomFit
            } else {
                Key::ZoomActual
            }),
            Command::ImageToggleActualSize,
        ),
        WidgetId::Rotate => with_key(strings::text(Key::RotateClockwise), Command::RotateStep(1)),
        WidgetId::Slideshow => with_key(
            strings::text(if state.slideshow {
                Key::SlideshowStop
            } else {
                Key::SlideshowStart
            }),
            Command::ToggleSlideshow,
        ),
        WidgetId::Motion => with_key(
            strings::text(if state.motion {
                Key::MotionStop
            } else {
                Key::MotionPlay
            }),
            Command::ToggleMotion,
        ),
        WidgetId::Info => with_key(strings::text(Key::ImageInfo), Command::ShowImageInfo),
        WidgetId::ResetView => with_key(strings::reset_view(), Command::ModelResetView),
        WidgetId::Turntable => with_key(
            strings::text(Key::ModelAutoRotate),
            Command::ToggleTurntable,
        ),
        WidgetId::Wireframe => {
            with_key(strings::text(Key::ModelWireframe), Command::ToggleWireframe)
        }
        WidgetId::Settings => strings::settings_title().to_string(),
        WidgetId::Pip => with_key(strings::picture_in_picture(), Command::TogglePip),
        WidgetId::Cast => strings::text(Key::AccCast).to_string(),
        WidgetId::Fullscreen => with_key(
            if state.fullscreen {
                strings::acc_windowed()
            } else {
                strings::acc_fullscreen()
            },
            Command::ToggleFullscreen,
        ),
        WidgetId::Elapsed | WidgetId::Total => strings::text(if state.show_remaining {
            Key::ShowElapsedTime
        } else {
            Key::ShowRemainingTime
        })
        .to_string(),
        WidgetId::Restore => strings::pip_restore().to_string(),
        WidgetId::Close => strings::pip_close().to_string(),
        _ => return None,
    })
}

/// Formats the hovered time and optional chapter label for the seek preview tooltip.
pub(crate) fn seek_tooltip_parts(
    secs: f64,
    chapters: &[lanterna_core::Chapter],
) -> (String, Option<String>) {
    let time = fmt_bar_time(secs);
    let starts: Vec<f64> = chapters.iter().map(|c| c.start).collect();
    let chapter = lanterna_core::media::chapters::index_at(&starts, secs).map(|i| {
        lanterna_core::media::chapters::shown_title(&chapters[i].title)
            .map_or_else(|| strings::chapter(i, ""), str::to_string)
    });
    (time, chapter)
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

fn seek_drag_fraction(track: Rect, x_px: i32) -> f64 {
    f64::from(((x_px as f32 - track.x) / track.w).clamp(0.0, 1.0))
}

impl App {
    pub(crate) fn begin_scrub(&mut self, x_px: i32) {
        let Some(ui) = &self.ui else { return };
        let Some(seek) = ui.bar.widget(WidgetId::Seek).filter(|w| w.rect.w > 0.0) else {
            return;
        };
        let bar = ui.bar_rect_px();
        let track = Rect::new(
            bar.x + seek.rect.x * self.scale,
            0.0,
            seek.rect.w * self.scale,
            0.0,
        );
        self.drag = Drag::Seek(track);
        self.anim.cancel(Target::VolumeExpand);
        self.volume_expand_wanted = false;
        self.volume_collapse_armed = false;
        // SAFETY: this timer belongs to our window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_VOLUME_COLLAPSE);
        }
        self.scrub_to(track, x_px, false);
    }

    fn slider_fraction(&self, id: WidgetId, x_px: i32) -> f32 {
        let Some(ui) = self.ui.as_ref() else {
            return 0.0;
        };
        ui.bar
            .widget(id)
            .map_or(0.0, |w| w.fraction_at(ui.bar_local_x(x_px)))
    }

    pub(crate) fn scrub_to(&mut self, track: Rect, x_px: i32, release: bool) {
        let dur = self.view_duration();
        if dur <= 0.0 {
            return;
        }
        let target = seek_drag_fraction(track, x_px) * dur;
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

    pub(crate) fn volume_to(&mut self, x_px: i32, dragging: bool) {
        let Some(ui) = self.ui.as_ref() else { return };
        let Some(widget) = ui.bar.widget(WidgetId::Volume) else {
            return;
        };
        let fraction = widget.fraction_at(ui.bar_local_x(x_px));
        let v = if self.cast_active() {
            (f64::from(fraction) * 100.0).round()
        } else {
            VolumeTrack::new(widget.rect.w).volume(fraction, dragging)
        };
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
        let v = v.clamp(0.0, VOLUME_MAX);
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
        if matches!(self.drag, Drag::Seek(_)) {
            return;
        }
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
        if !self.volume_expand_wanted && !matches!(self.drag, Drag::Seek(_)) {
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
        if id.is_prompt() {
            return self.ui.as_ref()?.prompts.description(id).map(str::to_owned);
        }
        let playback = self.playback_view();
        if id == WidgetId::Volume {
            let value = if playback.muted { 0.0 } else { playback.volume };
            return Some(format!("{value:.0} %"));
        }
        let has_subtitles = self
            .info
            .as_ref()
            .is_some_and(|i| i.tracks.iter().any(|t| t.kind == TrackKind::Subtitle));
        tooltip_for_widget(
            id,
            TooltipState {
                paused: playback.paused,
                ended: self.st.eof_reached && !self.cast_active(),
                muted: playback.muted,
                has_subtitles,
                fullscreen: self.win.fullscreen,
                show_remaining: self.show_remaining,
                image_zoomed: self.image_view_state().is_some_and(|s| !s.fit),
                slideshow: self.st.slideshow,
                motion: self.st.motion,
                scope: Some(self.key_scope()),
            },
        )
    }

    fn bar_widget_center_x_px(&self, id: WidgetId) -> Option<f32> {
        let ui = self.ui.as_ref()?;
        if id.is_prompt() {
            return Some(ui.prompts.widget_rect(id)?.center().0 * self.scale);
        }
        let w = ui.bar.widget(id).filter(|w| w.visible)?;
        Some(ui.bar_rect_px().x + w.rect.center().0 * self.scale)
    }

    pub(crate) fn sync_bar_tooltip(&mut self) {
        let candidate = if (self.controls_visible || self.hover.is_some_and(WidgetId::is_prompt))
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
            if self.profile.seek_preview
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
            && (matches!(self.drag, Drag::Seek(_))
                || (self.drag == Drag::None
                    && self.pressed.is_none()
                    && self.hover == Some(WidgetId::Seek)));
        let dur = self.view_duration();
        if over_seek && dur > 0.0 {
            let fraction = match self.drag {
                Drag::Seek(track) => seek_drag_fraction(track, self.mouse.0),
                _ => f64::from(self.slider_fraction(WidgetId::Seek, self.mouse.0)),
            };
            let secs = fraction * dur;
            let chapters = self
                .info
                .as_ref()
                .map_or(&[][..], |i| i.chapters.as_slice());
            let (text, chapter) = seek_tooltip_parts(secs, chapters);
            let with_thumb = self.profile.seek_preview
                && self.info.as_ref().is_some_and(|i| i.video_width > 0)
                && self.media_preview_allowed()
                && !self.thumbs.as_ref().is_some_and(ThumbWorker::unavailable)
                && self.engine_ready;
            let view = TooltipView {
                text,
                chapter,
                anchor_px: self.mouse.0 as f32,
                prompt: None,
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

        if (self.controls_visible || self.hover.is_some_and(WidgetId::is_prompt))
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
                chapter: None,
                anchor_px,
                prompt: id.is_prompt().then_some(id),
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
        if !self.profile.seek_preview || !self.media_preview_allowed() {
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
            Some(ThumbResult::Frame { secs, image })
                if self.profile.seek_preview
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
    #[test]
    fn drag_uses_the_track_captured_on_press_through_release() {
        let pressed_track = Rect::new(100.0, 0.0, 200.0, 0.0);
        let collapsed_track = Rect::new(52.0, 0.0, 248.0, 0.0);
        assert_eq!(seek_drag_fraction(pressed_track, 200), 0.5);
        assert_ne!(seek_drag_fraction(collapsed_track, 200), 0.5);
        assert_eq!(seek_drag_fraction(pressed_track, 99), 0.0);
        assert_eq!(seek_drag_fraction(pressed_track, 301), 1.0);
    }

    use super::*;

    #[test]
    fn bar_tooltips_include_key_from_bindings_and_localised_label() {
        strings::set_language(strings::Lang::It);
        let timed = TooltipState {
            has_subtitles: true,
            ..TooltipState::default()
        };
        assert_eq!(
            tooltip_for_widget(WidgetId::Fullscreen, timed).as_deref(),
            Some("Schermo intero (f)")
        );
        assert_eq!(
            tooltip_for_widget(
                WidgetId::PlayPause,
                TooltipState {
                    paused: true,
                    ..timed
                }
            )
            .as_deref(),
            Some("Riproduci (k)")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Mute, timed).as_deref(),
            Some("Disattiva audio (m)")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Subtitles, timed).as_deref(),
            Some("Sottotitoli (c)")
        );
        assert_eq!(
            tooltip_for_widget(
                WidgetId::Subtitles,
                TooltipState {
                    has_subtitles: false,
                    ..timed
                }
            )
            .as_deref(),
            Some("Sottotitoli non disponibili")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Settings, timed).as_deref(),
            Some("Impostazioni")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Pip, timed).as_deref(),
            Some("Picture-in-Picture (i)")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Previous, timed).as_deref(),
            Some("File precedente (p)")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Next, timed).as_deref(),
            Some("File successivo (n)")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Elapsed, timed).as_deref(),
            Some("Mostra il tempo rimanente")
        );
        assert_eq!(
            tooltip_for_widget(
                WidgetId::Total,
                TooltipState {
                    show_remaining: true,
                    ..timed
                }
            )
            .as_deref(),
            Some("Mostra il tempo trascorso")
        );
        assert_eq!(tooltip_for_widget(WidgetId::Seek, timed), None);

        strings::set_language(strings::Lang::En);
        let image = TooltipState {
            scope: Some(input::KeyScope::Image),
            ..TooltipState::default()
        };
        assert_eq!(
            tooltip_for_widget(WidgetId::Previous, image).as_deref(),
            Some("Previous file (\u{2190})")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Next, image).as_deref(),
            Some("Next file (\u{2192})")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Zoom, image).as_deref(),
            Some("Actual size (z)")
        );
        assert_eq!(
            tooltip_for_widget(
                WidgetId::Zoom,
                TooltipState {
                    image_zoomed: true,
                    ..image
                }
            )
            .as_deref(),
            Some("Fit (z)")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Rotate, image).as_deref(),
            Some("Rotate clockwise (r)")
        );
        assert_eq!(
            tooltip_for_widget(WidgetId::Slideshow, image).as_deref(),
            Some("Start slideshow (Space)")
        );
        assert_eq!(
            tooltip_for_widget(
                WidgetId::Slideshow,
                TooltipState {
                    slideshow: true,
                    ..image
                }
            )
            .as_deref(),
            Some("Stop slideshow (Space)")
        );
    }

    #[test]
    fn seek_tooltip_selects_meaningful_generic_or_no_chapter() {
        use lanterna_core::Chapter;

        strings::set_language(strings::Lang::It);
        assert_eq!(seek_tooltip_parts(42.0, &[]), ("0:42".into(), None));

        let chapters = vec![
            Chapter {
                title: "  Prologo  ".into(),
                start: 0.0,
            },
            Chapter {
                title: "Chapter 02".into(),
                start: 30.0,
            },
            Chapter {
                title: "00:01:00".into(),
                start: 60.0,
            },
            Chapter {
                title: String::new(),
                start: 90.0,
            },
            Chapter {
                title: "Epilogo".into(),
                start: 120.0,
            },
        ];
        assert_eq!(
            seek_tooltip_parts(10.0, &chapters),
            ("0:10".into(), Some("Prologo".into()))
        );
        assert_eq!(
            seek_tooltip_parts(45.0, &chapters),
            ("0:45".into(), Some("Capitolo 2".into()))
        );
        assert_eq!(
            seek_tooltip_parts(75.0, &chapters),
            ("1:15".into(), Some("Capitolo 3".into()))
        );
        assert_eq!(
            seek_tooltip_parts(95.0, &chapters),
            ("1:35".into(), Some("Capitolo 4".into()))
        );
        assert_eq!(
            seek_tooltip_parts(125.0, &chapters),
            ("2:05".into(), Some("Epilogo".into()))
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
