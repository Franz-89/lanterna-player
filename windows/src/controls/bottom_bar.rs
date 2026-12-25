//! The floating control bar: model synchronisation and drawing. Its layout is core's.

use crate::draw::gfx::{Align, Canvas, Result};
use crate::draw::icons::Icon;
use crate::draw::widgets::{Kind, Slider, Widget, WidgetId, track_segments};
use crate::input::text_of;
use crate::panels::settings::preferences::AbLoop;
use crate::platform::util::{Rect, fmt_bar_time};
use crate::strings;
use crate::theme;
pub use lanterna_core::controls::BarMode;
use lanterna_core::controls::{
    BarFacts, BarLayout, LayoutParams, VolumeTrack, bar_layout, nearest_usable, rough_time_width,
    time_width, widest_times,
};
use lanterna_core::{VOLUME_MAX, VOLUME_NORMAL};

/// Where 100 % is on the local volume slider: the mark that splits its track.
const NORMAL_FRACTION: f32 = (VOLUME_NORMAL / VOLUME_MAX) as f32;

/// What the bar shows; built by the app from the playback state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarView {
    /// What the controls depend on.
    pub facts: BarFacts,
    pub position: f64,
    pub duration: f64,
    pub buffered: f64,
    pub volume: f64,
    /// Chapter start times in seconds.
    pub chapters: Vec<f64>,
    pub ab_loop: AbLoop,
}

pub struct BottomBar {
    pub widgets: Vec<Widget>,
    pub mode: BarMode,
    facts: BarFacts,
    /// Where the shown controls are, and what that was computed from.
    layout: BarLayout,
    params: LayoutParams,
}

fn slider(track_h: f32, hover_h: f32) -> Kind {
    Kind::Slider(Slider {
        value: 0.0,
        buffered: 0.0,
        loop_points: None,
        ticks: Vec::new(),
        track_h,
        track_hover_h: hover_h,
    })
}

impl BottomBar {
    pub fn new() -> BottomBar {
        let icon = |ic: Icon, size: f32| Kind::IconButton { icon: ic, size };
        let label = || Kind::Label {
            text: String::new(),
            right_aligned: false,
        };
        let widgets = vec![
            Widget::new(
                WidgetId::Previous,
                icon(Icon::SkipPrevious, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::PlayPause,
                icon(Icon::PlayArrow, theme::BAR_ICON_SIZE),
            ),
            Widget::new(WidgetId::Next, icon(Icon::SkipNext, theme::PANEL_ICON_SIZE)),
            Widget::new(WidgetId::Mute, icon(Icon::VolumeUp, theme::PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Volume,
                slider(theme::VOLUME_TRACK_H, theme::VOLUME_TRACK_H + 2.0),
            ),
            Widget {
                clickable: true,
                ..Widget::new(WidgetId::Elapsed, label())
            },
            Widget::new(
                WidgetId::Seek,
                slider(theme::SEEK_TRACK_H, theme::SEEK_TRACK_HOVER_H),
            ),
            Widget {
                clickable: true,
                ..Widget::new(WidgetId::Total, label())
            },
            Widget::new(
                WidgetId::Transcript,
                icon(Icon::Transcript, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Subtitles,
                icon(Icon::ClosedCaption, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Zoom, icon(Icon::ZoomIn, theme::PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Rotate,
                icon(Icon::RotateRight, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Edit, icon(Icon::Edit, theme::PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Motion,
                icon(Icon::MotionPhotosOn, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Slideshow,
                icon(Icon::Slideshow, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Info, icon(Icon::Info, theme::PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::ResetView,
                icon(Icon::CenterFocusStrong, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Turntable,
                icon(Icon::Rotation3d, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Wireframe,
                icon(Icon::DeployedCode, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Settings,
                icon(Icon::Settings, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Pip,
                icon(Icon::PictureInPictureAlt, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Cast, icon(Icon::Cast, theme::PANEL_ICON_SIZE)),
            Widget::new(
                WidgetId::Fullscreen,
                icon(Icon::Fullscreen, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(
                WidgetId::Restore,
                icon(Icon::FullscreenExit, theme::PANEL_ICON_SIZE),
            ),
            Widget::new(WidgetId::Close, icon(Icon::Close, theme::PANEL_ICON_SIZE)),
        ];
        let params = LayoutParams::default();
        let mut bar = BottomBar {
            widgets,
            mode: params.mode,
            facts: BarFacts::default(),
            layout: BarLayout::default(),
            params,
        };
        bar.relayout();
        bar
    }

    /// The width of the bar.
    pub fn width(&self) -> f32 {
        self.layout.width
    }

    /// The caller gives the new bar its width.
    pub fn set_mode(&mut self, mode: BarMode) {
        self.mode = mode;
    }

    pub fn widget(&self, id: WidgetId) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.id == id)
    }

    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        self.widgets.iter_mut().find(|w| w.id == id)
    }

    pub fn volume_expand_t(&self) -> f32 {
        self.params.volume_open
    }

    pub fn set_volume_expand(&mut self, t: f32) -> bool {
        let t = t.clamp(0.0, 1.0);
        let shown = self.params.volume_open;
        let endpoint = (t == 0.0 || t == 1.0) && shown != t;
        if !endpoint && (shown - t).abs() < 1e-4 {
            return false;
        }
        self.params.volume_open = t;
        self.relayout();
        true
    }

    /// Re-lays out the widgets for an available bar width `width` dip.
    pub fn set_width(&mut self, width: f32) {
        self.params.width = width;
        self.relayout();
    }

    fn relayout(&mut self) {
        let LayoutParams {
            width,
            volume_open,
            elapsed_w,
            total_w,
            ..
        } = self.params;
        self.params = self
            .facts
            .layout_params(self.mode, width, volume_open, (elapsed_w, total_w));
        self.layout = bar_layout(&self.params);
        for w in &mut self.widgets {
            let rect = self.layout.rect(w.id);
            w.visible = rect.is_some();
            w.rect = rect.unwrap_or(w.rect);
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        self.layout.hit(x, y, |id| self.facts.usable(id))
    }

    /// Disabled visible button under `(x, y)` (for informational tooltips without click/hover).
    pub fn disabled_hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        self.layout.hit_disabled(x, y, |id| !self.facts.enabled(id))
    }

    /// True when the pointer sits on the speaker button, the expanded slider, or between them.
    pub fn is_in_volume_zone(&self, x: f32, y: f32) -> bool {
        self.layout.on_volume(x, y)
    }

    /// Ids of the widgets Tab can reach, in visual order.
    pub fn focus_order(&self) -> Vec<WidgetId> {
        self.layout.focus_order(|id| self.facts.usable(id))
    }

    /// Returns `id` if it is currently interactive, otherwise the nearest interactive widget.
    pub fn nearest_interactive(&self, id: WidgetId) -> Option<WidgetId> {
        nearest_usable(&WidgetId::BAR, id, |other| {
            self.widget(other).is_some_and(Widget::is_interactive)
        })
    }

    /// Bar widgets in visual reading order, always including Volume after Mute so screen readers can
    /// reach the volume slider even while it is collapsed.
    pub fn a11y_order(&self) -> Vec<WidgetId> {
        self.layout.reading_order()
    }

    /// Copies the playback view into the widgets. Returns true when anything visible changed.
    #[cfg(test)]
    pub fn apply_view(&mut self, v: &BarView) -> bool {
        self.apply_view_with_widths(v, None)
    }

    /// `measured` are the widths of the elapsed and total time; without them they are estimated.
    pub fn apply_view_with_widths(&mut self, v: &BarView, measured: Option<(f32, f32)>) -> bool {
        // Whether a widget changed, found widget by widget while applying: a copy of every widget
        // (with its labels and tick lists) per state tick would cost more than it tells.
        let mut changed = false;
        let dur = v.duration.max(0.0);
        let (elapsed_w, total_w) = measured.unwrap_or_else(|| {
            let (elapsed, total) = widest_times(dur, &text_of);
            (
                time_width(rough_time_width(&elapsed)),
                time_width(rough_time_width(&total)),
            )
        });
        if (self.params.elapsed_w - elapsed_w).abs() > 0.5
            || (self.params.total_w - total_w).abs() > 0.5
        {
            self.params.elapsed_w = elapsed_w;
            self.params.total_w = total_w;
            changed = true;
        }
        self.facts = v.facts;
        let LayoutParams {
            width,
            mode,
            volume_open,
            elapsed_w,
            total_w,
            ..
        } = self.params;
        if changed
            || v.facts
                .layout_params(mode, width, volume_open, (elapsed_w, total_w))
                != self.params
        {
            self.relayout();
            changed = true;
        }
        let frac = |t: f64| {
            if dur > 0.0 {
                (t / dur).clamp(0.0, 1.0) as f32
            } else {
                0.0
            }
        };
        let (play_icon_s, icon_s) = self.mode.icon_sizes();
        for w in &mut self.widgets {
            let (enabled, active) = (v.facts.enabled(w.id), v.facts.active(w.id));
            let clickable = w.id.is_time() && v.facts.usable(w.id);
            if (w.enabled, w.active, w.clickable) != (enabled, active, clickable) {
                (w.enabled, w.active, w.clickable) = (enabled, active, clickable);
                changed = true;
            }
            if let Kind::IconButton { icon, size } = &mut w.kind {
                let next = (
                    shown_icon(w.id, v).unwrap_or(*icon),
                    if w.id == WidgetId::PlayPause {
                        play_icon_s
                    } else {
                        icon_s
                    },
                );
                if (*icon, *size) != next {
                    (*icon, *size) = next;
                    changed = true;
                }
            }
        }
        // The labels and the seek slider own heap data: they are compared with what is shown
        // before anything is written, so an unchanged tick copies and allocates nothing for them.
        let mut set_label = |bar: &mut BottomBar, id: WidgetId, text: String| {
            if let Some(Widget {
                kind: Kind::Label { text: shown, .. },
                ..
            }) = bar.widget_mut(id)
                && *shown != text
            {
                *shown = text;
                changed = true;
            }
        };
        set_label(self, WidgetId::Elapsed, fmt_bar_time(v.position));
        let total_text = if v.facts.show_remaining && dur > 0.0 {
            strings::remaining_time(dur - v.position)
        } else {
            fmt_bar_time(dur)
        };
        set_label(self, WidgetId::Total, total_text);
        if let Some(w) = self.widget_mut(WidgetId::Seek) {
            // time-pos arrives many times a second: move the knob and the buffered fill only by a
            // visible amount (a quarter dip, under half a pixel up to 200% scale), so an unchanged
            // picture costs no redraw. Matters in the audio window, where the bar never hides.
            let min_step = 0.25 / w.rect.w.max(1.0);
            if let Some(s) = w.slider_mut() {
                let (value, buffered) = (frac(v.position), frac(v.buffered));
                if (value - s.value).abs() >= min_step || value == 0.0 || value == 1.0 {
                    changed |= s.value != value;
                    s.value = value;
                }
                if (buffered - s.buffered).abs() >= min_step || buffered <= s.value {
                    let next = buffered.max(s.value);
                    changed |= s.buffered != next;
                    s.buffered = next;
                }
                let same_ticks = s.ticks.len() == v.chapters.len()
                    && s.ticks.iter().zip(&v.chapters).all(|(t, c)| *t == frac(*c));
                if !same_ticks {
                    s.ticks = v.chapters.iter().map(|c| frac(*c)).collect();
                    changed = true;
                }
                let loop_points = match v.ab_loop {
                    AbLoop::Off => None,
                    AbLoop::Point(a) => Some((frac(a), None)),
                    AbLoop::Range(a, b) => Some((frac(a), Some(frac(b)))),
                };
                if s.loop_points != loop_points {
                    s.loop_points = loop_points;
                    changed = true;
                }
            }
        }
        if let Some(w) = self.widget_mut(WidgetId::Volume)
            && let Some(s) = w.slider_mut()
        {
            let casting = v.facts.casting;
            let value = if v.facts.muted {
                0.0
            } else {
                (v.volume / lanterna_core::volume_limit(casting)).clamp(0.0, 1.0) as f32
            };
            let marks: &[f32] = if casting { &[] } else { &[NORMAL_FRACTION] };
            if s.value != value || s.ticks != marks {
                s.value = value;
                s.ticks.clear();
                s.ticks.extend_from_slice(marks);
                changed = true;
            }
        }
        changed
    }

    pub fn draw(&self, c: &Canvas) -> Result<()> {
        for w in self.widgets.iter().filter(|w| w.visible) {
            draw_widget(c, w)?;
        }
        Ok(())
    }
}

/// The icon of a button whose icon tells a state; `None` for the ones that never change.
fn shown_icon(id: WidgetId, v: &BarView) -> Option<Icon> {
    let f = &v.facts;
    let either = |on: bool, then: Icon, or: Icon| if on { then } else { or };
    Some(match id {
        WidgetId::PlayPause if f.has_media && f.ended => Icon::Replay,
        WidgetId::PlayPause => either(!f.has_media || f.paused, Icon::PlayArrow, Icon::Pause),
        WidgetId::Mute if f.muted || v.volume <= 0.5 => Icon::VolumeOff,
        WidgetId::Mute => either(v.volume < 50.0, Icon::VolumeDown, Icon::VolumeUp),
        WidgetId::Subtitles => either(
            f.has_subtitles,
            Icon::ClosedCaption,
            Icon::ClosedCaptionDisabled,
        ),
        WidgetId::Zoom => either(f.image_zoomed, Icon::ZoomOut, Icon::ZoomIn),
        WidgetId::Cast => either(f.casting, Icon::CastConnected, Icon::Cast),
        WidgetId::Fullscreen => either(f.fullscreen, Icon::FullscreenExit, Icon::Fullscreen),
        _ => return None,
    })
}

/// Additional light above the base surface, faded by the compositor. The
/// slider overlay contains its larger track and thumb at their final size.
pub fn hover_bounds(w: &Widget) -> Rect {
    if matches!(w.kind, Kind::Slider(_)) {
        w.rect.inflate(10.0, 10.0)
    } else {
        w.rect
    }
}

pub fn draw_hover(c: &Canvas, w: &Widget) {
    let area = hover_bounds(w);
    let r = Rect::new(0.0, 0.0, area.w, area.h);
    if let Kind::Slider(s) = &w.kind {
        draw_slider(c, r.inflate(-10.0, -10.0), w.id, s, true, true);
    } else {
        c.fill_rrect(r, r.h / 2.0, theme::HOVER_BG);
        c.stroke_rrect(r, r.h / 2.0, c.hairline(), theme::BUTTON_BORDER);
    }
}

/// Draws one widget; shared with the empty-state button.
pub fn draw_widget(c: &Canvas, w: &Widget) -> Result<()> {
    let r = w.rect;
    let radius = r.h / 2.0;
    match &w.kind {
        Kind::IconButton { icon, size } => {
            if w.pressed && w.enabled {
                c.fill_rrect(r.inflate(-1.0, -1.0), radius - 1.0, theme::PRESSED_BG);
            }
            let color = if !w.enabled {
                theme::ICON_DISABLED
            } else if (w.id == WidgetId::Cast || (w.id.is_toggle() && w.id != WidgetId::Subtitles))
                && w.active
            {
                theme::WARM
            } else {
                theme::ICON
            };
            let angle = if w.id == WidgetId::Settings && w.active {
                30.0_f32.to_radians()
            } else {
                0.0
            };
            c.icon_rotated(*icon, r, *size, color, angle)?;
            if w.id.is_toggle() && w.active {
                let (cx, cy) = r.center();
                c.fill_rrect(
                    Rect::new(
                        cx - theme::CC_UNDERLINE_W / 2.0,
                        cy + theme::CC_UNDERLINE_OFFSET,
                        theme::CC_UNDERLINE_W,
                        theme::CC_UNDERLINE_H,
                    ),
                    theme::CC_UNDERLINE_H / 2.0,
                    theme::WARM,
                );
            }
        }
        // Beside the Open button, which is the one the start screen is about: outlined, quieter.
        Kind::TextButton { label } if w.id == WidgetId::Convert => {
            let radius = r.h / 2.0;
            let hot = if w.pressed {
                theme::PRESSED_BG
            } else {
                theme::BUTTON_BG
            };
            c.fill_rrect(r, radius, hot);
            c.stroke_rrect(r, radius, 1.5, theme::WARM);
            c.label(label, r, Align::Center, theme::TEXT);
        }
        Kind::TextButton { label } => {
            lanterna_kit::controls::draw_honey_face(c, r, false, w.pressed)?;
            let label_w = c.fonts.measure(label, &c.fonts.button);
            let x = r.center().0 - (label_w + 26.0) / 2.0;
            c.icon(
                Icon::Folder,
                Rect::new(x, r.y, 18.0, r.h),
                theme::PANEL_ICON_SIZE,
                theme::INK,
            )?;
            c.text(
                label,
                Rect::new(x + 24.0, r.y, label_w + 4.0, r.h),
                &c.fonts.button,
                theme::INK,
            );
        }
        Kind::Label {
            text,
            right_aligned,
        } => {
            if w.pressed && w.clickable {
                c.fill_rrect(r, radius, theme::PRESSED_BG);
            }
            if w.id == WidgetId::Elapsed || w.id == WidgetId::Total {
                c.text(
                    text,
                    r,
                    &c.fonts.time,
                    if w.enabled {
                        theme::TEXT
                    } else {
                        theme::TEXT_DIM
                    },
                );
            } else {
                let color = if w.enabled && *right_aligned {
                    theme::TEXT
                } else {
                    theme::TEXT_DIM
                };
                c.label(
                    text,
                    r,
                    if *right_aligned {
                        Align::Right
                    } else {
                        Align::Left
                    },
                    color,
                );
            }
        }
        Kind::Slider(s) => {
            draw_slider(c, r, w.id, s, w.enabled, w.pressed || w.focused);
            if w.focused {
                c.focus(r.inflate(5.0, 8.0), 10.0);
            }
            return Ok(());
        }
    }
    if w.focused {
        c.focus(r, radius);
    }
    Ok(())
}

fn draw_slider(c: &Canvas, rect: Rect, id: WidgetId, s: &Slider, enabled: bool, expanded: bool) {
    let th = if expanded { s.track_hover_h } else { s.track_h };
    let (_, cy) = rect.center();
    let track = Rect::new(rect.x, cy - th / 2.0, rect.w, th);
    let dim = if enabled { 1.0 } else { 0.5 };
    // The volume of a TV has no mark at 100 %, and no boost after it.
    let volume = (id == WidgetId::Volume).then(|| VolumeTrack::new(track.w, s.ticks.is_empty()));
    let knob = volume.map_or(s.value, |v| v.knob(f64::from(s.value) * v.limit()));
    let parts = volume.and_then(|v| v.parts);
    let played_x = track.x + track.w * knob;
    let buffered_x = track.x + track.w * s.buffered;
    for (a, b) in track_segments(&s.ticks) {
        let gap = theme::CHAPTER_GAP / 2.0;
        let (x0, x1) = if let Some((normal_end, boost_start)) = parts {
            if a == 0.0 {
                (track.x, track.x + track.w * normal_end)
            } else {
                (track.x + track.w * boost_start, track.right())
            }
        } else {
            (
                track.x + track.w * a + if a > 0.0 { gap } else { 0.0 },
                track.x + track.w * b - if b < 1.0 { gap } else { 0.0 },
            )
        };
        let played_color = if id == WidgetId::Volume && (a > 0.0 || parts.is_none()) {
            theme::WARM
        } else {
            theme::SLIDER_PLAYED
        };
        if x1 <= x0 {
            continue;
        }
        let seg = Rect::new(x0, track.y, x1 - x0, track.h);
        c.push_clip(seg);
        c.fill_rrect(track, th / 2.0, theme::SLIDER_REST.faded(dim));
        if buffered_x > x0 {
            c.fill_rrect(
                Rect::new(track.x, track.y, buffered_x - track.x, track.h),
                th / 2.0,
                theme::SLIDER_BUFFERED.faded(dim),
            );
        }
        if played_x > x0 {
            c.fill_rrect(
                Rect::new(track.x, track.y, played_x - track.x, track.h),
                th / 2.0,
                played_color.faded(dim),
            );
        }
        c.pop_clip();
    }
    if enabled {
        if let Some((a, b)) = s.loop_points {
            let ax = track.x + track.w * a;
            if let Some(b) = b {
                let width = track.w * (b - a);
                c.fill_rrect(
                    Rect::new(ax, track.y, width.max(1.0), th),
                    (width / 2.0).clamp(0.0, th / 2.0),
                    theme::WARM,
                );
            } else {
                c.fill_rrect(
                    Rect::new(ax - 1.0, track.y - 4.0, 2.0, th + 8.0),
                    1.0,
                    theme::WARM,
                );
            }
        }
        let knob = if id == WidgetId::Seek {
            if expanded {
                theme::BAR_KNOB_HOVER_R
            } else {
                theme::BAR_KNOB_REST_R
            }
        } else {
            theme::BAR_KNOB_REST_R
        };
        let knob_color = if id == WidgetId::Seek {
            theme::WARM
        } else {
            theme::SLIDER_PLAYED
        };
        c.fill_circle(played_x, cy + 0.75, knob + 1.0, theme::Color::black(0.28));
        c.fill_circle(played_x, cy, knob, knob_color);
        if let Some(notch) = volume.and_then(|v| v.notch(track, played_x, knob)) {
            c.fill_rrect(notch, 0.5, theme::GLASS);
        }
    }
}

#[cfg(test)]
mod tests;
