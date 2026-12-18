//! The floating control bar: layout, model synchronisation and drawing.

use super::gfx::{Align, Canvas, Result};
use super::widgets::{Kind, Slider, Widget, WidgetId, glyph, hit_test, track_segments};
use crate::app::AbLoop;
use crate::strings;
use crate::theme;
use crate::util::{Rect, fmt_time};

/// What the bar shows; built by the app from the playback state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarView {
    pub has_media: bool,
    pub position: f64,
    pub duration: f64,
    pub buffered: f64,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
    pub has_previous: bool,
    pub has_next: bool,
    pub subtitles_on: bool,
    /// A TV is known: the cast button is shown.
    pub cast_available: bool,
    /// The window is a remote control for a TV.
    pub casting: bool,
    pub fullscreen: bool,
    pub show_remaining: bool,
    /// Chapter start times in seconds.
    pub chapters: Vec<f64>,
    pub ab_loop: AbLoop,
}

/// Which set of controls the bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarMode {
    #[default]
    Full,
    /// Picture-in-Picture: restore, play/pause and close only.
    Pip,
    /// Two rows of controls to the right of the cover in the compact audio window.
    Audio,
}

impl BarMode {
    pub fn height(self) -> f32 {
        match self {
            BarMode::Full => theme::BAR_H,
            BarMode::Pip => theme::PIP_BAR_H,
            BarMode::Audio => theme::AUDIO_BAR_H,
        }
    }

    pub fn margin(self) -> f32 {
        match self {
            BarMode::Full => theme::BAR_MARGIN,
            BarMode::Pip => theme::PIP_BAR_MARGIN,
            BarMode::Audio => theme::AUDIO_PAD,
        }
    }
}

/// Panel-local rectangles for a bar `width` dip wide, without the cast button.
#[cfg(test)]
pub fn compute_layout(width: f32, mode: BarMode) -> Vec<(WidgetId, Rect)> {
    compute_layout_with(width, mode, false)
}

/// Like [`compute_layout`]; `cast` adds the cast button (full bar only, never at the cost of the seek bar).
pub fn compute_layout_with(width: f32, mode: BarMode, cast: bool) -> Vec<(WidgetId, Rect)> {
    use theme::*;
    let cy = mode.height() / 2.0;
    let btn = |x: f32, w: f32, h: f32| Rect::new(x, cy - h / 2.0, w, h);
    if mode == BarMode::Pip {
        return vec![
            (WidgetId::Restore, btn(6.0, BUTTON_SIZE, BUTTON_SIZE)),
            (WidgetId::PlayPause, btn((width - PLAY_SIZE) / 2.0, PLAY_SIZE, PLAY_SIZE)),
            (WidgetId::Close, btn(width - 6.0 - BUTTON_SIZE, BUTTON_SIZE, BUTTON_SIZE)),
        ];
    }
    if mode == BarMode::Audio {
        let time_y = 14.0;
        let controls_y = 46.0;
        let button = |x, side| Rect::new(x, controls_y - side / 2.0, side, side);
        let small = 28.0;
        let play = 36.0;
        let pad = 8.0;
        let elapsed = Rect::new(pad, time_y - 10.0, 47.0, 20.0);
        let total = Rect::new(width - pad - 54.0, time_y - 10.0, 54.0, 20.0);
        let seek_x = elapsed.right() + 8.0;
        let vol_w = (width - 148.0).clamp(34.0, VOLUME_W);
        let vol_x = width - pad - vol_w;
        return vec![
            (WidgetId::Elapsed, elapsed),
            (WidgetId::Seek, Rect::new(seek_x, time_y - SEEK_TRACK_H / 2.0, (total.x - seek_x - 8.0).max(1.0), SEEK_TRACK_H)),
            (WidgetId::Total, total),
            (WidgetId::Previous, button(pad, small)),
            (WidgetId::PlayPause, button(pad + small, play)),
            (WidgetId::Next, button(pad + small + play, small)),
            (WidgetId::Mute, button(vol_x - small - 6.0, small)),
            (WidgetId::Volume, Rect::new(vol_x, controls_y - VOLUME_TRACK_H / 2.0, vol_w, VOLUME_TRACK_H)),
        ];
    }
    // Least important elements go first: volume, then previous/next/mute, then the times.
    let show_volume = width >= BAR_COMPACT_W;
    let show_skip = width >= BAR_NARROW_W;
    let show_times = width >= BAR_TINY_W;
    let mut out = Vec::new();
    let mut x = BAR_PAD;
    if show_skip {
        out.push((WidgetId::Previous, btn(x, BUTTON_SIZE, BUTTON_SIZE)));
        x += BUTTON_SIZE + BAR_GAP;
    }
    out.push((WidgetId::PlayPause, btn(x, PLAY_SIZE, PLAY_SIZE)));
    x += PLAY_SIZE;
    if show_skip {
        x += BAR_GAP;
        out.push((WidgetId::Next, btn(x, BUTTON_SIZE, BUTTON_SIZE)));
        x += BUTTON_SIZE;
    }
    x += 8.0;
    if show_times {
        out.push((WidgetId::Elapsed, btn(x, TIME_W, 24.0)));
        x += TIME_W + 8.0;
    }
    let seek_x = x;

    let mut rx = width - BAR_PAD;
    rx -= BUTTON_SIZE;
    out.push((WidgetId::Fullscreen, btn(rx, BUTTON_SIZE, BUTTON_SIZE)));
    rx -= BAR_GAP + BUTTON_SIZE;
    out.push((WidgetId::Subtitles, btn(rx, BUTTON_SIZE, BUTTON_SIZE)));
    // Room for it only once the bar is a button wider than the narrow layout needs.
    if cast && width >= BAR_NARROW_W + BUTTON_SIZE + BAR_GAP {
        rx -= BAR_GAP + BUTTON_SIZE;
        out.push((WidgetId::Cast, btn(rx, BUTTON_SIZE, BUTTON_SIZE)));
    }
    if show_volume {
        rx -= 8.0 + VOLUME_W;
        out.push((WidgetId::Volume, Rect::new(rx, cy - VOLUME_TRACK_H / 2.0, VOLUME_W, VOLUME_TRACK_H)));
    }
    if show_skip {
        rx -= 8.0 + BUTTON_SIZE;
        out.push((WidgetId::Mute, btn(rx, BUTTON_SIZE, BUTTON_SIZE)));
    }
    if show_times {
        rx -= 8.0 + TOTAL_W;
        out.push((WidgetId::Total, btn(rx, TOTAL_W, 24.0)));
    }
    let seek_w = (rx - 8.0 - seek_x).max(20.0);
    out.push((WidgetId::Seek, Rect::new(seek_x, cy - SEEK_TRACK_H / 2.0, seek_w, SEEK_TRACK_H)));
    out
}

/// Width of the bar in dip for a client area `client_w` dip wide.
pub fn bar_width(client_w: f32, mode: BarMode) -> f32 {
    let max = if mode == BarMode::Pip { theme::PIP_BAR_MAX_W } else { theme::BAR_MAX_W };
    (client_w - 2.0 * mode.margin()).clamp(0.0, max)
}

pub struct BottomBar {
    pub widgets: Vec<Widget>,
    pub width: f32,
    pub mode: BarMode,
    /// The cast button takes part in the layout.
    cast: bool,
}

fn slider(track_h: f32, hover_h: f32) -> Kind {
    Kind::Slider(Slider {
        value: 0.0, buffered: 0.0, loop_points: None, ticks: Vec::new(), track_h, track_hover_h: hover_h,
    })
}

impl BottomBar {
    pub fn new() -> BottomBar {
        let icon = |g: char, size: f32| Kind::IconButton { glyph: g, size };
        let label = |right_aligned: bool| Kind::Label { text: String::new(), right_aligned };
        let widgets = vec![
            Widget::new(WidgetId::Previous, icon(glyph::PREVIOUS, theme::ICON_SIZE)),
            Widget::new(WidgetId::PlayPause, icon(glyph::PLAY, theme::PLAY_ICON_SIZE)),
            Widget::new(WidgetId::Next, icon(glyph::NEXT, theme::ICON_SIZE)),
            Widget::new(WidgetId::Elapsed, label(true)),
            Widget::new(WidgetId::Seek, slider(theme::SEEK_TRACK_H, theme::SEEK_TRACK_HOVER_H)),
            Widget { clickable: true, ..Widget::new(WidgetId::Total, label(false)) },
            Widget::new(WidgetId::Mute, icon(glyph::VOLUME_HIGH, theme::ICON_SIZE)),
            Widget::new(WidgetId::Volume, slider(theme::VOLUME_TRACK_H, theme::VOLUME_TRACK_H + 2.0)),
            Widget::new(WidgetId::Subtitles, icon(glyph::SUBTITLES, theme::ICON_SIZE)),
            Widget::new(WidgetId::Cast, icon(glyph::TV, theme::ICON_SIZE)),
            Widget::new(WidgetId::Fullscreen, icon(glyph::FULLSCREEN, theme::ICON_SIZE)),
            Widget::new(WidgetId::Restore, icon(glyph::WINDOWED, theme::ICON_SIZE)),
            Widget::new(WidgetId::Close, icon(glyph::CLOSE, theme::ICON_SIZE)),
        ];
        let mut bar = BottomBar { widgets, width: 0.0, mode: BarMode::Full, cast: false };
        bar.set_width(theme::BAR_MAX_W);
        bar
    }

    pub fn set_mode(&mut self, mode: BarMode) {
        self.mode = mode;
    }

    pub fn widget(&self, id: WidgetId) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.id == id)
    }

    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        self.widgets.iter_mut().find(|w| w.id == id)
    }

    /// Re-lays out the widgets for a bar `width` dip wide.
    pub fn set_width(&mut self, width: f32) {
        self.width = width;
        let layout = compute_layout_with(width, self.mode, self.cast);
        for w in &mut self.widgets {
            match layout.iter().find(|(id, _)| *id == w.id) {
                Some((_, r)) => {
                    w.rect = *r;
                    w.visible = true;
                }
                None => w.visible = false,
            }
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        hit_test(&self.widgets, x, y, theme::SLIDER_HIT_H)
    }

    /// Ids of the widgets Tab can reach, in order.
    pub fn focus_order(&self) -> Vec<WidgetId> {
        self.widgets.iter().filter(|w| w.is_interactive()).map(|w| w.id).collect()
    }

    /// Copies the playback view into the widgets. Returns true when anything visible changed.
    pub fn apply_view(&mut self, v: &BarView) -> bool {
        let before = self.widgets.clone();
        if self.cast != v.cast_available {
            self.cast = v.cast_available;
            self.set_width(self.width);
        }
        let dur = v.duration.max(0.0);
        let frac = |t: f64| if dur > 0.0 { (t / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let set = |bar: &mut BottomBar, id: WidgetId, f: &dyn Fn(&mut Widget)| {
            if let Some(w) = bar.widget_mut(id) {
                f(w);
            }
        };
        set(self, WidgetId::PlayPause, &|w| {
            w.enabled = v.has_media;
            w.kind = Kind::IconButton { glyph: if v.paused { glyph::PLAY } else { glyph::PAUSE }, size: theme::PLAY_ICON_SIZE };
        });
        set(self, WidgetId::Previous, &|w| w.enabled = v.has_previous);
        set(self, WidgetId::Next, &|w| w.enabled = v.has_next);
        set(self, WidgetId::Elapsed, &|w| {
            w.kind = Kind::Label { text: fmt_time(v.position), right_aligned: true };
        });
        set(self, WidgetId::Total, &|w| {
            let text = if v.show_remaining { strings::remaining_time(dur - v.position) } else { fmt_time(dur) };
            w.enabled = v.has_media;
            w.kind = Kind::Label { text, right_aligned: false };
        });
        set(self, WidgetId::Seek, &|w| {
            w.enabled = v.has_media && dur > 0.0;
            // time-pos arrives many times a second: move the knob and the buffered fill only by a
            // visible amount (a quarter dip, under half a pixel up to 200% scale), so an unchanged
            // picture costs no redraw. Matters in the audio window, where the bar never hides.
            let min_step = 0.25 / w.rect.w.max(1.0);
            if let Some(s) = w.slider_mut() {
                let (value, buffered) = (frac(v.position), frac(v.buffered));
                if (value - s.value).abs() >= min_step || value == 0.0 || value == 1.0 {
                    s.value = value;
                }
                if (buffered - s.buffered).abs() >= min_step || buffered <= s.value {
                    s.buffered = buffered.max(s.value);
                }
                s.ticks = v.chapters.iter().map(|c| frac(*c)).collect();
                s.loop_points = match v.ab_loop {
                    AbLoop::Off => None,
                    AbLoop::Point(a) => Some((frac(a), None)),
                    AbLoop::Range(a, b) => Some((frac(a), Some(frac(b)))),
                };
            }
        });
        let silent = v.muted || v.volume <= 0.5;
        set(self, WidgetId::Mute, &|w| {
            let g = if silent {
                glyph::MUTE
            } else if v.volume < 34.0 {
                glyph::VOLUME_LOW
            } else if v.volume < 67.0 {
                glyph::VOLUME_MID
            } else {
                glyph::VOLUME_HIGH
            };
            w.kind = Kind::IconButton { glyph: g, size: theme::ICON_SIZE };
        });
        set(self, WidgetId::Volume, &|w| {
            if let Some(s) = w.slider_mut() {
                s.value = if v.muted { 0.0 } else { (v.volume / 100.0).clamp(0.0, 1.0) as f32 };
            }
        });
        set(self, WidgetId::Subtitles, &|w| {
            w.enabled = v.has_media;
            w.active = v.subtitles_on;
        });
        set(self, WidgetId::Cast, &|w| w.active = v.casting);
        set(self, WidgetId::Fullscreen, &|w| {
            w.kind = Kind::IconButton {
                glyph: if v.fullscreen { glyph::WINDOWED } else { glyph::FULLSCREEN },
                size: theme::ICON_SIZE,
            };
        });
        before != self.widgets
    }

    pub fn draw(&self, c: &Canvas) -> Result<()> {
        for w in self.widgets.iter().filter(|w| w.visible) {
            draw_widget(c, w)?;
        }
        Ok(())
    }
}

/// Additional light above the base surface, faded by the compositor. The
/// slider overlay contains its larger track and thumb at their final size.
pub fn hover_bounds(w: &Widget) -> Rect {
    if matches!(w.kind, Kind::Slider(_)) { w.rect.inflate(8.0, 8.0) } else { w.rect }
}

pub fn draw_hover(c: &Canvas, w: &Widget) {
    let area = hover_bounds(w);
    let r = Rect::new(0.0, 0.0, area.w, area.h);
    if let Kind::Slider(s) = &w.kind {
        draw_slider(c, r.inflate(-8.0, -8.0), s, true, true);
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
        Kind::IconButton { glyph: icon, size } => {
            if w.id == WidgetId::PlayPause {
                c.fill_rrect(r, radius, theme::MEDALLION);
                c.rim(r, radius)?;
            }
            if w.pressed && w.enabled {
                c.fill_rrect(r.inflate(-1.0, -1.0), radius - 1.0, theme::PRESSED_BG);
            }
            let color = if !w.enabled {
                theme::ICON_DISABLED
            } else if w.active {
                theme::WARM
            } else {
                theme::ICON
            };
            // The visual centre of the triangular play glyph is left of its box centre.
            let glyph_rect = Rect { x: r.x + if *icon == glyph::PLAY { 1.0 } else { 0.0 }, ..r };
            c.icon(*icon, glyph_rect, *size, color);
            if w.active {
                let (x, y) = r.center();
                c.fill_circle(x, y + 13.0, 1.6, theme::WARM);
            }
        }
        Kind::TextButton { label } => {
            lanterna_kit::controls::draw_honey_face(c, r, false, w.pressed)?;
            let label_w = c.fonts.measure(label, &c.fonts.button);
            let x = r.center().0 - (label_w + 26.0) / 2.0;
            c.icon(glyph::FOLDER, Rect::new(x, r.y, 18.0, r.h), theme::ICON_SIZE, theme::INK);
            c.text(label, Rect::new(x + 24.0, r.y, label_w + 4.0, r.h), &c.fonts.button, theme::INK);
        }
        Kind::Label { text, right_aligned } => {
            let color = if w.enabled && *right_aligned { theme::TEXT } else { theme::TEXT_DIM };
            if w.pressed && w.clickable {
                c.fill_rrect(r, radius, theme::PRESSED_BG);
            }
            c.label(text, r, if *right_aligned { Align::Right } else { Align::Left }, color);
        }
        Kind::Slider(s) => {
            draw_slider(c, r, s, w.enabled, w.pressed || w.focused);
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

fn draw_slider(c: &Canvas, rect: Rect, s: &Slider, enabled: bool, expanded: bool) {
    let th = if expanded { s.track_hover_h } else { s.track_h };
    let (_, cy) = rect.center();
    let track = Rect::new(rect.x, cy - th / 2.0, rect.w, th);
    let dim = if enabled { 1.0 } else { 0.5 };
    let played_x = track.x + track.w * s.value;
    let buffered_x = track.x + track.w * s.buffered;
    for (a, b) in track_segments(&s.ticks) {
        let gap = theme::CHAPTER_GAP / 2.0;
        let x0 = track.x + track.w * a + if a > 0.0 { gap } else { 0.0 };
        let x1 = track.x + track.w * b - if b < 1.0 { gap } else { 0.0 };
        if x1 <= x0 {
            continue;
        }
        let seg = Rect::new(x0, track.y, x1 - x0, track.h);
        c.push_clip(seg);
        c.fill_rrect(track, th / 2.0, theme::SLIDER_REST.faded(dim));
        if buffered_x > x0 {
            c.fill_rrect(Rect::new(track.x, track.y, buffered_x - track.x, track.h), th / 2.0, theme::SLIDER_BUFFERED.faded(dim));
        }
        if played_x > x0 {
            c.fill_rrect(Rect::new(track.x, track.y, played_x - track.x, track.h), th / 2.0, theme::SLIDER_PLAYED.faded(dim));
        }
        c.pop_clip();
    }
    if enabled {
        if let Some((a, b)) = s.loop_points {
            let ax = track.x + track.w * a;
            if let Some(b) = b {
                let width = track.w * (b - a);
                c.fill_rrect(Rect::new(ax, track.y, width.max(1.0), th), (width / 2.0).clamp(0.0, th / 2.0), theme::WARM);
            } else {
                c.fill_rrect(Rect::new(ax - 1.0, track.y - 4.0, 2.0, th + 8.0), 1.0, theme::WARM);
            }
        }
        let knob = if expanded { theme::KNOB_R } else { 3.5 };
        c.fill_circle(played_x, cy + 0.75, knob + 1.0, theme::Color::black(0.28));
        c.fill_circle(played_x, cy, knob, theme::SLIDER_PLAYED);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_track_shows_the_pending_marker_and_the_completed_range() {
        let mut bar = BottomBar::new();
        let mut view = BarView { duration: 100.0, has_media: true, ab_loop: AbLoop::Point(25.0), ..BarView::default() };
        let points = |b: &BottomBar| b.widget(WidgetId::Seek).unwrap().slider().unwrap().loop_points;
        assert!(bar.apply_view(&view));
        assert_eq!(points(&bar), Some((0.25, None)));
        view.ab_loop = AbLoop::Range(25.0, 75.0);
        assert!(bar.apply_view(&view));
        assert_eq!(points(&bar), Some((0.25, Some(0.75))));
        view.ab_loop = AbLoop::Off;
        assert!(bar.apply_view(&view));
        assert_eq!(points(&bar), None);
    }

    fn rect_of(l: &[(WidgetId, Rect)], id: WidgetId) -> Option<Rect> {
        l.iter().find(|(i, _)| *i == id).map(|(_, r)| *r)
    }

    #[test]
    fn audio_controls_fit_at_minimum_width() {
        let cover = theme::AUDIO_CLIENT_H as f32 - 2.0 * theme::AUDIO_PAD;
        let width = theme::AUDIO_MIN_W as f32 - cover - 3.0 * theme::AUDIO_PAD;
        let layout = compute_layout(width, BarMode::Audio);
        for (i, (id, r)) in layout.iter().enumerate() {
            assert!(r.x >= 0.0 && r.right() <= width && r.y >= 0.0 && r.bottom() <= theme::AUDIO_BAR_H);
            for (other, s) in &layout[..i] {
                assert!(r.right() <= s.x || s.right() <= r.x || r.bottom() <= s.y || s.bottom() <= r.y,
                    "{id:?} overlaps {other:?}");
            }
        }
    }

    #[test]
    fn layout_fits_and_does_not_overlap() {
        for width in [960.0f32, 800.0, 640.0, 560.0, 448.0] {
            let l = compute_layout(width, BarMode::Full);
            let mut prev_right = 0.0f32;
            let mut ordered: Vec<_> = l.iter().filter(|(id, _)| *id != WidgetId::Seek).collect();
            ordered.sort_by(|a, b| a.1.x.partial_cmp(&b.1.x).unwrap());
            for (id, r) in &ordered {
                assert!(r.x >= prev_right - 0.01, "{id:?} overlaps at width {width}");
                assert!(r.right() <= width + 0.01, "{id:?} exceeds the bar at width {width}");
                prev_right = r.right();
            }
            let seek = rect_of(&l, WidgetId::Seek).unwrap();
            assert!(seek.w >= 20.0 && seek.right() <= rect_of(&l, WidgetId::Total).unwrap().x);
        }
    }

    #[test]
    fn narrow_bar_sheds_elements_without_overlap() {
        for width in (theme::BAR_MIN_W as i32..=960).step_by(4) {
            let width = width as f32;
            let l = compute_layout(width, BarMode::Full);
            let mut ordered: Vec<_> = l.iter().collect();
            ordered.sort_by(|a, b| a.1.x.partial_cmp(&b.1.x).unwrap());
            let mut prev_right = 0.0f32;
            for (id, r) in &ordered {
                assert!(r.x >= prev_right - 0.01, "{id:?} overlaps at width {width}");
                assert!(r.right() <= width + 0.01, "{id:?} exceeds the bar at width {width}");
                prev_right = r.right();
            }
            assert!(rect_of(&l, WidgetId::Seek).unwrap().w >= 20.0);
            for id in [WidgetId::PlayPause, WidgetId::Subtitles, WidgetId::Fullscreen] {
                assert!(rect_of(&l, id).is_some(), "{id:?} dropped at width {width}");
            }
        }
    }

    #[test]
    fn the_cast_button_sits_left_of_subtitles_without_overlap_or_squeezing_the_seek_bar() {
        for width in (theme::BAR_MIN_W as i32..=960).step_by(4) {
            let width = width as f32;
            let l = compute_layout_with(width, BarMode::Full, true);
            let mut ordered: Vec<_> = l.iter().collect();
            ordered.sort_by(|a, b| a.1.x.partial_cmp(&b.1.x).unwrap());
            let mut prev_right = 0.0f32;
            for (id, r) in &ordered {
                assert!(r.x >= prev_right - 0.01, "{id:?} overlaps at width {width}");
                assert!(r.right() <= width + 0.01, "{id:?} exceeds the bar at width {width}");
                prev_right = r.right();
            }
            assert!(rect_of(&l, WidgetId::Seek).unwrap().w >= 20.0, "seek bar too short at width {width}");
            if let Some(cast) = rect_of(&l, WidgetId::Cast) {
                let subtitles = rect_of(&l, WidgetId::Subtitles).unwrap();
                assert!(cast.right() <= subtitles.x);
                assert_eq!(cast.y, subtitles.y);
            }
        }
        assert!(rect_of(&compute_layout_with(900.0, BarMode::Full, true), WidgetId::Cast).is_some());
        assert!(rect_of(&compute_layout_with(900.0, BarMode::Full, false), WidgetId::Cast).is_none());
        assert!(rect_of(&compute_layout_with(300.0, BarMode::Full, true), WidgetId::Cast).is_none(), "dropped when narrow");
        assert!(rect_of(&compute_layout_with(184.0, BarMode::Pip, true), WidgetId::Cast).is_none());
        assert!(rect_of(&compute_layout_with(500.0, BarMode::Audio, true), WidgetId::Cast).is_none());
    }

    #[test]
    fn the_cast_button_shows_only_with_a_tv_and_lights_up_while_casting() {
        let mut bar = BottomBar::new();
        bar.set_width(900.0);
        assert!(!bar.widget(WidgetId::Cast).unwrap().visible, "no TV known");
        let mut v = BarView { has_media: true, duration: 60.0, cast_available: true, ..BarView::default() };
        assert!(bar.apply_view(&v));
        assert!(bar.widget(WidgetId::Cast).unwrap().visible);
        assert!(!bar.widget(WidgetId::Cast).unwrap().active);
        assert!(bar.focus_order().contains(&WidgetId::Cast));
        v.casting = true;
        assert!(bar.apply_view(&v));
        assert!(bar.widget(WidgetId::Cast).unwrap().active);
        bar.set_width(840.0);
        assert!(bar.widget(WidgetId::Cast).unwrap().visible, "a resize keeps it");
        v.cast_available = false;
        v.casting = false;
        assert!(bar.apply_view(&v));
        assert!(!bar.widget(WidgetId::Cast).unwrap().visible);
        assert!(!bar.focus_order().contains(&WidgetId::Cast));
    }

    #[test]
    fn compact_bar_drops_the_volume_slider() {
        assert!(rect_of(&compute_layout(900.0, BarMode::Full), WidgetId::Volume).is_some());
        assert!(rect_of(&compute_layout(600.0, BarMode::Full), WidgetId::Volume).is_none());
        let mut bar = BottomBar::new();
        bar.set_width(600.0);
        assert!(!bar.widget(WidgetId::Volume).unwrap().visible);
        bar.set_width(900.0);
        assert!(bar.widget(WidgetId::Volume).unwrap().visible);
    }

    #[test]
    fn width_is_capped_and_margined() {
        assert_eq!(bar_width(2000.0, BarMode::Full), 960.0);
        assert_eq!(bar_width(500.0, BarMode::Full), 468.0);
        assert_eq!(bar_width(10.0, BarMode::Full), 0.0);
        assert_eq!(bar_width(400.0, BarMode::Pip), 240.0);
        assert_eq!(bar_width(200.0, BarMode::Pip), 184.0);
    }

    #[test]
    fn view_drives_widgets_and_reports_changes() {
        let mut bar = BottomBar::new();
        let mut v = BarView {
            has_media: true,
            position: 30.0,
            duration: 120.0,
            buffered: 60.0,
            paused: false,
            volume: 100.0,
            has_previous: false,
            has_next: true,
            chapters: vec![0.0, 60.0],
            ..BarView::default()
        };
        assert!(bar.apply_view(&v));
        assert!(!bar.apply_view(&v), "same view changes nothing");
        let seek = bar.widget(WidgetId::Seek).unwrap().slider().unwrap();
        assert_eq!((seek.value, seek.buffered), (0.25, 0.5));
        assert_eq!(seek.ticks, vec![0.0, 0.5]);
        assert!(!bar.widget(WidgetId::Previous).unwrap().enabled);
        assert!(bar.widget(WidgetId::Next).unwrap().enabled);
        assert!(matches!(bar.widget(WidgetId::PlayPause).unwrap().kind, Kind::IconButton { glyph: glyph::PAUSE, .. }));
        v.paused = true;
        v.show_remaining = true;
        assert!(bar.apply_view(&v));
        assert!(matches!(bar.widget(WidgetId::PlayPause).unwrap().kind, Kind::IconButton { glyph: glyph::PLAY, .. }));
        match &bar.widget(WidgetId::Total).unwrap().kind {
            Kind::Label { text, .. } => assert_eq!(text, "\u{2212}01:30"),
            k => panic!("unexpected {k:?}"),
        }
        v.muted = true;
        bar.apply_view(&v);
        assert!(matches!(bar.widget(WidgetId::Mute).unwrap().kind, Kind::IconButton { glyph: glyph::MUTE, .. }));
        assert_eq!(bar.widget(WidgetId::Volume).unwrap().slider().unwrap().value, 0.0);
    }

    #[test]
    fn picture_in_picture_bar_shows_three_controls() {
        let mut bar = BottomBar::new();
        bar.set_mode(BarMode::Pip);
        bar.set_width(184.0);
        let visible: Vec<_> = bar.widgets.iter().filter(|w| w.visible).map(|w| w.id).collect();
        assert_eq!(visible, vec![WidgetId::PlayPause, WidgetId::Restore, WidgetId::Close]);
        let layout = compute_layout(184.0, BarMode::Pip);
        for (id, r) in &layout {
            assert!(r.x >= 0.0 && r.right() <= 184.0, "{id:?} fits");
        }
        bar.set_mode(BarMode::Full);
        bar.set_width(900.0);
        assert!(!bar.widget(WidgetId::Close).unwrap().visible);
    }

    #[test]
    fn no_duration_disables_seeking() {
        let mut bar = BottomBar::new();
        bar.apply_view(&BarView { has_media: true, duration: 0.0, ..BarView::default() });
        assert!(!bar.widget(WidgetId::Seek).unwrap().enabled);
        assert_eq!(bar.hit(300.0, 28.0), None);
    }
}
