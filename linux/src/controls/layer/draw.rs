//! The drawing of the layer: bar, panels, OSD, glyph and subtitles, from the model.

use super::*;

// ---------------------------------------------------------------------------------------------
// Drawing

pub(super) fn draw(p: &Painter, m: &Model, w: f32, h: f32) {
    // The bar, the tooltip and the centred feedback keep to the room left of the side panel.
    let cw = m.content_width(w);
    if !m.subtitle.is_empty() {
        draw_subtitle(p, m, cw, h);
    }
    if let Some(audio) = m.audio.as_ref().filter(|_| m.wanted) {
        // The open settings dim the cover like the rest of the window.
        p.snap.push_opacity(f64::from(1.0 - 0.58 * m.panel_t));
        draw_audio(p, audio, w, h);
        p.snap.pop();
    }
    if m.wanted && m.controls_t > 0.0 {
        let t = m.controls_t;
        let compact = m.audio_compact();
        p.snap.push_opacity(f64::from(t));
        if m.header_visible && !compact {
            p.wash(Rect::new(0.0, 0.0, w, theme::TOP_H), 0.0, theme::TOP_SHADE);
        }
        let r = m.bar_rect(w, h);
        let slide = (1.0 - layout::settle(t)) * theme::BAR_SLIDE;
        p.snap.save();
        p.translate(r.x, r.y + slide);
        let body = Rect::new(0.0, 0.0, r.w, r.h);
        let radius = if compact {
            theme::AUDIO_BAR_RADIUS
        } else {
            body.h / 2.0
        };
        p.glass(body, radius, theme::GLASS);
        for widget in m.bar.widgets.iter().filter(|w| w.visible) {
            draw_widget(p, widget);
        }
        p.snap.restore();
        if let Some(tip) = &m.tooltip {
            draw_tooltip(p, tip, r.y, cw);
        }
        if let Some(view) = m.orient {
            // The orientation sphere fades and slides with the controls, from the top.
            let c = orient_sphere::rect(cw, m.panel_top);
            p.snap.save();
            p.translate(0.0, -slide);
            p.glass(c, c.w / 2.0, theme::GLASS);
            orient_sphere::draw(p, c, view, m.orient_hot);
            p.snap.restore();
        }
        p.snap.pop();
    }
    if m.glyph_progress < 1.0 {
        draw_glyph(p, m, cw, h);
    }
    if !m.status.is_empty() {
        draw_status(p, m, cw, h);
    }
    if let (Some(work), Some(area)) = (&m.working, m.working_area(cw, h)) {
        draw_working(p, work, area);
    }
    if m.osd_alpha > 0.0 && !m.osd_text.is_empty() {
        draw_osd(p, m, cw, h);
    }
    if let Some(panel) = m.panel.as_ref().filter(|_| m.panel_t > 0.0) {
        draw_panel(
            p,
            panel,
            m.panel_t,
            layout::panel_rect(w, h, m.panel_top, m.panel_width(w)),
        );
    }
}

/// The cover of an audio file with its title and details: at the left of the bar in the compact
/// window, big and centred in full screen.
pub(super) fn draw_audio(p: &Painter, audio: &AudioView, w: f32, h: f32) {
    let g = audio.geometry(w, h);
    let (x, y) = audio.origin(&g);
    p.snap.save();
    p.translate(x, y);
    p.audio_cover(g.cover, audio.cover.as_ref());
    let align = if g.centered {
        Align::Center
    } else {
        Align::Left
    };
    p.text(&audio.title, g.title, align, Font::TITLE, theme::TEXT);
    if let Some(r) = g.details {
        p.text(&audio.details, r, align, Font::NOTE, theme::TEXT_DIM);
    }
    p.snap.restore();
}

/// The side panel: a glass body that slides in from the right while it fades.
pub(super) fn draw_panel(p: &Painter, panel: &Panel, t: f32, at: Rect) {
    let slide = (1.0 - layout::settle(t)) * theme::SETTINGS_SLIDE;
    p.snap.push_opacity(f64::from(t));
    p.glass(
        Rect::new(at.x + slide, at.y, at.w, at.h),
        theme::SETTINGS_RADIUS,
        theme::SETTINGS_BG,
    );
    p.snap.save();
    p.translate(at.x + slide, at.y);
    panel.draw(p);
    p.snap.restore();
    p.snap.pop();
}

pub(super) fn draw_widget(p: &Painter, w: &Widget) {
    let r = w.rect;
    let radius = r.h / 2.0;
    match &w.kind {
        Kind::Icon(icon) => {
            let is_play = w.id == WidgetId::PlayPause;
            if is_play {
                p.medallion(r, theme::MEDALLION);
            }
            draw_hover(p, w);
            if w.pressed && w.enabled {
                p.fill_rrect(r.inflate(-1.0, -1.0), radius - 1.0, theme::PRESSED_BG);
            }
            let color = if !w.enabled {
                theme::ICON_DISABLED
            } else if w.active {
                theme::WARM
            } else {
                theme::ICON
            };
            let size = if is_play {
                theme::PLAY_ICON_SIZE
            } else {
                theme::ICON_SIZE
            };
            // The visual centre of the triangular play glyph is left of its box centre.
            let (cx, cy) = r.center();
            let dx = if *icon == Icon::Play { 1.0 } else { 0.0 };
            p.icon(*icon, cx + dx, cy, size, color);
            if w.active {
                p.fill_circle(cx, cy + 13.0, 1.6, theme::WARM);
            }
        }
        Kind::Label {
            text,
            right_aligned,
        } => {
            draw_hover(p, w);
            let color = if w.enabled && *right_aligned {
                theme::TEXT
            } else {
                theme::TEXT_DIM
            };
            if w.pressed && w.clickable {
                p.fill_rrect(r, radius, theme::PRESSED_BG);
            }
            p.text(
                text,
                r,
                if *right_aligned {
                    Align::Right
                } else {
                    Align::Left
                },
                Font::BODY,
                color,
            );
        }
        Kind::Slider(s) => {
            let expanded = if w.pressed { 1.0 } else { w.hover_t };
            draw_slider(p, r, s, w.enabled, expanded);
            if w.focused {
                p.focus(r.inflate(5.0, 8.0), 10.0);
            }
            return;
        }
    }
    if w.focused {
        p.focus(r, radius);
    }
}

/// Faint pill behind a hovered button (fades with the hover amount).
pub(super) fn draw_hover(p: &Painter, w: &Widget) {
    if w.hover_t <= 0.0 || !w.enabled || shape_of(w.id) == Shape::Slider {
        return;
    }
    let r = w.rect;
    p.fill_rrect(r, r.h / 2.0, theme::HOVER_BG.faded(w.hover_t));
    p.stroke_rrect(
        r,
        r.h / 2.0,
        p.hairline,
        theme::BUTTON_BORDER.faded(w.hover_t),
    );
}

pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(super) fn draw_slider(p: &Painter, rect: Rect, s: &Slider, enabled: bool, expanded: f32) {
    let th = lerp(s.track_h, s.track_hover_h, expanded);
    let (_, cy) = rect.center();
    let track = Rect::new(rect.x, cy - th / 2.0, rect.w, th);
    let dim = if enabled { 1.0 } else { 0.5 };
    let played_x = track.x + track.w * s.value;
    let buffered_x = track.x + track.w * s.buffered;
    for (a, b) in layout::track_segments(&s.ticks) {
        let gap = theme::CHAPTER_GAP / 2.0;
        let x0 = track.x + track.w * a + if a > 0.0 { gap } else { 0.0 };
        let x1 = track.x + track.w * b - if b < 1.0 { gap } else { 0.0 };
        if x1 <= x0 {
            continue;
        }
        p.push_clip(Rect::new(x0, track.y, x1 - x0, track.h));
        p.fill_rrect(track, th / 2.0, theme::SLIDER_REST.faded(dim));
        if buffered_x > x0 {
            p.fill_rrect(
                Rect::new(track.x, track.y, buffered_x - track.x, track.h),
                th / 2.0,
                theme::SLIDER_BUFFERED.faded(dim),
            );
        }
        if played_x > x0 {
            p.fill_rrect(
                Rect::new(track.x, track.y, played_x - track.x, track.h),
                th / 2.0,
                theme::SLIDER_PLAYED.faded(dim),
            );
        }
        p.pop();
    }
    if enabled {
        if let Some((a, b)) = s.loop_points {
            let ax = track.x + track.w * a;
            match b {
                // The repeated stretch is the track itself in the warm colour.
                Some(b) => {
                    let width = track.w * (b - a);
                    p.fill_rrect(
                        Rect::new(ax, track.y, width.max(1.0), th),
                        (width / 2.0).clamp(0.0, th / 2.0),
                        theme::WARM,
                    );
                }
                // The first point alone is a tick across the track.
                None => p.fill_rrect(
                    Rect::new(ax - 1.0, track.y - 4.0, 2.0, th + 8.0),
                    1.0,
                    theme::WARM,
                ),
            }
        }
        let knob = lerp(3.5, theme::KNOB_R, expanded);
        p.fill_circle(played_x, cy + 0.75, knob + 1.0, Color::black(0.28));
        p.fill_circle(played_x, cy, knob, theme::SLIDER_PLAYED);
    }
}

pub(super) fn draw_tooltip(p: &Painter, tip: &Tooltip, bar_y: f32, w: f32) {
    let text_w = p.measure(&tip.text, Font::CAPTION);
    let g = layout::tooltip_geometry(tip.anchor_x, bar_y, w, text_w, tip.aspect, tip.with_thumb);
    p.glass(g.body, g.radius, theme::FLOATING_GLASS);
    if let Some(area) = g.image {
        let inner = (g.radius - theme::TOOLTIP_PAD)
            .min(area.w / 2.0)
            .min(area.h / 2.0);
        match &tip.thumb {
            Some(texture) => p.image(texture, area, inner),
            None => p.fill_rrect(area, inner, theme::THUMB_PLACEHOLDER),
        }
        p.stroke_rrect(area, inner, p.hairline, theme::BUTTON_BORDER);
    }
    p.text(
        &tip.text,
        g.caption,
        Align::Center,
        Font::CAPTION,
        theme::TEXT,
    );
}

pub(super) fn draw_glyph(p: &Painter, m: &Model, w: f32, h: f32) {
    let pr = m.glyph_progress;
    let (cx, cy) = (w / 2.0, h / 2.0);
    let k = 0.78 + 0.32 * layout::settle(pr);
    p.snap.push_opacity(f64::from(1.0 - pr * pr));
    p.snap.save();
    p.translate(cx, cy);
    p.snap.scale(k, k);
    let d = theme::GLYPH_DIAMETER;
    p.glass(Rect::new(-d / 2.0, -d / 2.0, d, d), d / 2.0, theme::GLASS);
    let (icon, dx) = if m.glyph_playing {
        (Icon::Pause, 0.0)
    } else {
        (Icon::Play, 1.5)
    };
    p.icon(icon, dx, 0.0, theme::GLYPH_ICON_SIZE, theme::TEXT);
    p.snap.restore();
    p.snap.pop();
}

/// The subtitle of a 360 video, above the bar like mpv's own: the bottom margin of the normal
/// subtitles when the controls are hidden, the bar's strip when they are shown.
pub(super) fn draw_subtitle(p: &Painter, m: &Model, w: f32, h: f32) {
    let size = (h / 22.0).clamp(16.0, 42.0);
    let font = Font {
        size,
        weight: gtk::pango::Weight::Normal,
    };
    let rest = h * 0.05;
    let strip = layout::bar_height(m.pip) + layout::bar_margin(m.pip) + theme::SUBTITLE_BAR_GAP;
    let bottom = h - (rest + (strip - rest).max(0.0) * m.controls_t);
    let line_h = (size * 1.3).round();
    let lines: Vec<&str> = m
        .subtitle
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    let width = w * 0.9;
    let shadow = Color::rgba(0.0, 0.0, 0.0, 0.9);
    for (i, line) in lines.iter().rev().enumerate() {
        let y = bottom - line_h * (i as f32 + 1.0);
        let at = |dx: f32, dy: f32| Rect::new((w - width) / 2.0 + dx, y + dy, width, line_h);
        for (dx, dy) in [(-1.5, 0.0), (1.5, 0.0), (0.0, -1.5), (0.0, 1.5)] {
            p.text(line, at(dx, dy), Align::Center, font, shadow);
        }
        p.text(line, at(0.0, 0.0), Align::Center, font, theme::TEXT);
    }
}

/// Where the message pill starts: below the header bar while that is on screen.
pub(super) fn osd_top(m: &Model, w: f32, h: f32) -> f32 {
    if m.empty {
        let rows = crate::empty_state::widget::visible_rows((w, h), m.recent_count);
        crate::empty_state::widget::osd_top(h, m.header_visible, rows)
    } else if m.pip {
        // The small window has no room to spare above the picture (like Windows).
        OSD_TOP_PIP
    } else if m.header_visible {
        lerp(theme::OSD_TOP, OSD_TOP_UNDER_HEADER, m.controls_t)
    } else {
        theme::OSD_TOP
    }
}

/// The casting status: a pill like the message one, centred over the video, and below the message
/// line where that is taken (the compact windows).
pub(super) fn draw_status(p: &Painter, m: &Model, w: f32, h: f32) {
    let text_w = p.measure(&m.status, Font::OSD);
    let width = layout::osd_width(text_w, w);
    let hgt = theme::OSD_PILL_H;
    // A notice that wrapped onto several lines is taller: stay below it.
    let extra = if m.osd_alpha > 0.0 && !m.osd_text.is_empty() {
        let width = notice::pill_width(p.measure(&m.osd_text, Font::OSD), m.osd_severity, w);
        let room = notice::text_width(width, m.osd_severity);
        let lines = if p.measure(&m.osd_text, Font::OSD).ceil() <= room {
            1
        } else {
            p.line_count(&m.osd_text, Font::OSD, room, notice::MAX_LINES)
        };
        notice::extra_height(lines)
    } else {
        0.0
    };
    let below_message = osd_top(m, w, h) + hgt + 8.0 + extra;
    let top = if m.pip || m.audio.is_some() {
        below_message
    } else {
        ((h - hgt) / 2.0).max(below_message)
    };
    let body = Rect::new((w - width) / 2.0, top, width, hgt);
    p.glass(body, hgt / 2.0, theme::FLOATING_GLASS);
    p.text(
        &m.status,
        Rect::new(
            body.x + theme::OSD_PAD_X,
            body.y,
            (width - 2.0 * theme::OSD_PAD_X).max(0.0),
            hgt,
        ),
        Align::Center,
        Font::OSD,
        theme::TEXT,
    );
}

/// The pill of the automatic translation: a turning arc and the text, centred in `area`.
pub(super) fn draw_working(p: &Painter, work: &Working, area: Rect) {
    let (pad, d) = (theme::WORKING_PAD_X, theme::WORKING_SPINNER);
    let text_w = p.measure(&work.text, Font::OSD);
    let text_x = pad + d + theme::WORKING_SPINNER_GAP;
    let width = (text_x + text_w.ceil() + pad + 4.0).min(area.w);
    let body = Rect::new(
        area.x + (area.w - width) / 2.0,
        area.y,
        width,
        theme::WORKING_H,
    );
    p.snap.push_opacity(f64::from(work.opacity()));
    p.glass(body, body.h / 2.0, theme::FLOATING_GLASS);
    p.text(
        &work.text,
        Rect::new(
            body.x + text_x,
            body.y,
            (width - text_x - pad).max(0.0),
            body.h,
        ),
        Align::Center,
        Font::OSD,
        theme::TEXT,
    );
    let angle = work
        .frame_at
        .duration_since(work.shown_at)
        .as_secs_f64()
        .fract() as f32
        * 360.0;
    let (cx, cy) = (body.x + pad + d / 2.0, body.y + body.h / 2.0);
    p.snap.save();
    p.translate(cx, cy);
    p.snap.rotate(angle);
    p.spinner_arc(d / 2.0 - 2.0, theme::TEXT);
    p.snap.restore();
    p.snap.pop();
}

pub(super) fn draw_osd(p: &Painter, m: &Model, w: f32, h: f32) {
    let text_w_full = p.measure(&m.osd_text, Font::OSD);
    let severity = m.osd_severity;
    let width = notice::pill_width(text_w_full, severity, w);
    let text_w = notice::text_width(width, severity);
    // A text wider than its room wraps (up to `MAX_LINES`) and the pill grows with it.
    let lines = if text_w_full.ceil() <= text_w {
        1
    } else {
        p.line_count(&m.osd_text, Font::OSD, text_w, notice::MAX_LINES)
    };
    let hgt = notice::pill_height(lines);
    let top = osd_top(m, w, h);
    let a = m.osd_alpha;
    let body = Rect::new(
        (w - width) / 2.0,
        top - 5.0 * (1.0 - layout::settle(a)),
        width,
        hgt,
    );
    p.snap.push_opacity(f64::from(a));
    p.glass(body, notice::pill_radius(), theme::FLOATING_GLASS);
    let lead = severity.icon_extent();
    let text_rect = Rect::new(body.x + theme::OSD_PAD_X + lead, body.y, text_w, hgt);
    if lines > 1 {
        p.text_block(
            &m.osd_text,
            text_rect,
            Align::Center,
            Font::OSD,
            theme::TEXT,
            lines,
        );
    } else {
        p.text(
            &m.osd_text,
            text_rect,
            Align::Center,
            Font::OSD,
            theme::TEXT,
        );
    }
    let icon = theme::OSD_ICON;
    notice::draw_icon(
        p,
        severity,
        Rect::new(
            body.x + theme::OSD_PAD_X,
            body.y + (hgt - icon) / 2.0,
            icon,
            icon,
        ),
    );
    p.snap.pop();
}
