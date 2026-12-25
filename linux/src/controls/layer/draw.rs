//! The drawing of the layer: bar, panels, OSD, glyph and subtitles, from the model.

use super::*;

// ---------------------------------------------------------------------------------------------
// Drawing

pub(super) fn draw(p: &Painter, m: &Model, w: f32, h: f32) {
    // The crop frame lies on the picture, under everything else.
    if let Some(Panel::Edit(edit)) = &m.panel
        && !edit.closed
        && m.panel_t > 0.0
    {
        p.snap.push_opacity(f64::from(m.panel_t));
        crate::panels::photo_edit::crop::draw_crop(
            p,
            edit,
            (lanterna_core::panels::photo_edit::picture_width(w, 1.0), h),
        );
        p.snap.pop();
    }
    // The bar, the tooltip and the centred feedback keep to the room left of the side panel.
    let cw = m.content_width(w);
    draw_subtitle(p, m, cw, h);
    if let Some(audio) = m.audio.as_ref().filter(|_| m.wanted) {
        // The open settings dim the cover like the rest of the window; the gear panel does not.
        let dim = if matches!(m.panel, Some(Panel::Gear(_))) {
            0.0
        } else {
            m.panel_t
        };
        p.snap.push_opacity(f64::from(1.0 - 0.58 * dim));
        draw_audio(p, audio, w, h);
        if let Some(area) = m.transcript_area(w, h)
            && let Some(view) = &m.transcript
        {
            crate::transcript::draw(p, view, area);
        }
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
            if !matches!(widget.kind, Kind::Prompt(_)) {
                draw_widget(p, widget);
            }
        }
        p.snap.restore();
        if let Some(tip) = m.tooltip.as_ref().filter(|tip| tip.prompt.is_none()) {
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
    // The tooltip of the panel does not fade with the bar.
    if let Some(area) = m.transcript_area(w, h)
        && let Some(view) = &m.transcript
        && let Some(tip) = view.tooltip(area)
    {
        draw_tooltip(p, &tip.0, tip.1, cw);
    }
    if m.wanted {
        draw_prompts(p, m, w, h);
        // Over the buttons, and there while the bar is not, like the buttons themselves.
        if let Some(tip) = m.tooltip.as_ref().filter(|tip| tip.prompt.is_some()) {
            draw_tooltip(p, tip, m.tooltip_above_y(w, h, tip.prompt), cw);
        }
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
        draw_panel(p, panel, m.panel_t, m.panel_rect(w, h));
    }
}

/// The skip and next-episode buttons above the bar. They stay when the bar is hidden and follow its
/// slide when it comes and goes.
pub(super) fn draw_prompts(p: &Painter, m: &Model, w: f32, h: f32) {
    let r = m.bar_rect(w, h);
    let slide = (1.0 - layout::settle(m.controls_t)) * theme::BAR_SLIDE;
    let now = Instant::now();
    p.snap.save();
    p.translate(r.x, r.y + slide);
    for widget in m.bar.widgets.iter().filter(|w| w.visible) {
        if let Kind::Prompt(Some(prompt)) = &widget.kind {
            crate::series::prompts::draw(p, widget, prompt, now);
        }
    }
    p.snap.restore();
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
    // The gear panel only fades; the side panels slide in from the right.
    let gear = matches!(panel, Panel::Gear(_));
    let slide = if gear {
        0.0
    } else {
        (1.0 - layout::settle(t)) * theme::SETTINGS_SLIDE
    };
    let radius = if gear {
        theme::GEAR_RADIUS
    } else {
        theme::SETTINGS_RADIUS
    };
    p.snap.push_opacity(f64::from(t));
    p.glass(
        Rect::new(at.x + slide, at.y, at.w, at.h),
        radius,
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
        Kind::Icon { icon, size } => {
            draw_hover(p, w);
            if w.pressed && w.enabled {
                p.fill_rrect(r.inflate(-1.0, -1.0), radius - 1.0, theme::PRESSED_BG);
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
            // The gear turns a little while the settings are open.
            let angle = if w.id == WidgetId::Settings && w.active {
                30.0
            } else {
                0.0
            };
            let (cx, cy) = r.center();
            p.icon_rotated(*icon, cx, cy, *size, color, angle);
            // A line under the CC while the subtitles are on, under the slideshow icon while it runs,
            // under the information icon while its panel is open and under the motion icon while
            // the clip plays.
            if w.id.is_toggle() && w.active {
                p.fill_rrect(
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
        Kind::Label { text, .. } => {
            draw_hover(p, w);
            if w.pressed && w.clickable {
                p.fill_rrect(r, radius, theme::PRESSED_BG);
            }
            p.text(
                text,
                r,
                Align::Center,
                Font::TIME,
                if w.enabled {
                    theme::TEXT
                } else {
                    theme::TEXT_DIM
                },
            );
        }
        // The prompts are drawn on their own, outside the fade of the bar.
        Kind::Prompt(_) => return,
        Kind::Slider(s) => {
            let expanded = if w.pressed { 1.0 } else { w.hover_t };
            draw_slider(p, r, w.id, s, w.enabled, expanded);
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
    if w.hover_t <= 0.0 || !w.enabled || w.id.is_slider() {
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

pub(super) fn draw_slider(
    p: &Painter,
    rect: Rect,
    id: WidgetId,
    s: &Slider,
    enabled: bool,
    expanded: f32,
) {
    let th = lerp(s.track_h, s.track_hover_h, expanded);
    let (_, cy) = rect.center();
    let track = Rect::new(rect.x, cy - th / 2.0, rect.w, th);
    let dim = if enabled { 1.0 } else { 0.5 };
    // The volume has two parts, normal and boost, with a gap at 100 %; a TV's has only the first.
    let volume = (id == WidgetId::Volume).then(|| VolumeTrack::new(track.w, s.ticks.is_empty()));
    let knob_at = volume.map_or(s.value, |v| v.knob(f64::from(s.value) * v.limit()));
    let parts = volume.and_then(|v| v.parts);
    let played_x = track.x + track.w * knob_at;
    let buffered_x = track.x + track.w * s.buffered;
    for (a, b) in layout::track_segments(&s.ticks) {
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
        if x1 <= x0 {
            continue;
        }
        let played_color = if id == WidgetId::Volume && (a > 0.0 || parts.is_none()) {
            theme::WARM
        } else {
            theme::SLIDER_PLAYED
        };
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
                played_color.faded(dim),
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
        let (knob, knob_color) = if id == WidgetId::Seek {
            (
                lerp(theme::BAR_KNOB_REST_R, theme::BAR_KNOB_HOVER_R, expanded),
                theme::WARM,
            )
        } else {
            (theme::BAR_KNOB_REST_R, theme::SLIDER_PLAYED)
        };
        p.fill_circle(played_x, cy + 0.75, knob + 1.0, Color::black(0.28));
        p.fill_circle(played_x, cy, knob, knob_color);
        if let Some(notch) = volume.and_then(|v| v.notch(track, played_x, knob)) {
            p.fill_rrect(notch, 0.5, theme::GLASS);
        }
    }
}

pub(super) fn draw_tooltip(p: &Painter, tip: &Tooltip, bar_y: f32, w: f32) {
    let time_font = if tip.chapter.is_some() {
        Font::TIME
    } else {
        Font::BUTTON
    };
    let g = TooltipContent {
        anchor_x: tip.anchor_x,
        above_y: bar_y,
        free_w: w,
        text_w: p.measure(&tip.text, time_font),
        chapter_w: tip.chapter.as_ref().map(|c| p.measure(c, Font::BUTTON)),
        picture: tip.with_thumb.then_some(tip.aspect),
    }
    .layout();
    let at = |r: Rect| Rect::new(g.body.x + r.x, g.body.y + r.y, r.w, r.h);
    p.glass(g.body, g.radius, theme::FLOATING_GLASS);
    if let Some(area) = g.picture.map(at) {
        let inner = (g.radius - theme::TOOLTIP_PAD)
            .min(area.w / 2.0)
            .min(area.h / 2.0);
        match &tip.thumb {
            Some(texture) => p.image(texture, area, inner),
            None => p.fill_rrect(area, inner, theme::THUMB_PLACEHOLDER),
        }
        p.stroke_rrect(area, inner, p.hairline, theme::BUTTON_BORDER);
    }
    let text = at(g.text);
    match (&tip.chapter, g.chapter.map(at)) {
        (Some(chapter), Some(at)) => {
            p.text(chapter, at, Align::Center, Font::BUTTON, theme::TEXT);
            p.text(&tip.text, text, Align::Center, Font::TIME, theme::TEXT_DIM);
        }
        _ => p.text(&tip.text, text, Align::Center, Font::BUTTON, theme::TEXT),
    }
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
    let icon = if m.glyph_playing {
        Icon::Pause
    } else {
        Icon::PlayArrow
    };
    p.icon(icon, 0.0, 0.0, theme::GLYPH_ICON_SIZE, theme::TEXT);
    p.snap.restore();
    p.snap.pop();
}

/// The subtitle of a 360 video, above the bar like mpv's own: the bottom margin of the normal
/// subtitles when the controls are hidden, the bar's strip when they are shown.
pub(super) fn draw_subtitle(p: &Painter, m: &Model, w: f32, h: f32) {
    let strip = f64::from(layout::bar_strip(m.pip));
    let width = w * 0.9;
    let shadow = Color::rgba(0.0, 0.0, 0.0, 0.9);
    for line in m
        .subtitle
        .lines(f64::from(h), strip, f64::from(m.controls_t))
    {
        let font = Font {
            size: line.size as f32,
            weight: gtk::pango::Weight::Normal,
        };
        let (top, height) = (line.top as f32, line.height as f32);
        let at = |dx: f32, dy: f32| Rect::new((w - width) / 2.0 + dx, top + dy, width, height);
        for (dx, dy) in [(-1.5, 0.0), (1.5, 0.0), (0.0, -1.5), (0.0, 1.5)] {
            p.text(&line.text, at(dx, dy), Align::Center, font, shadow);
        }
        p.text(&line.text, at(0.0, 0.0), Align::Center, font, theme::TEXT);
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
    let width = notice::pill_width(text_w, Severity::Info, w);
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
    let compact = m.pip || m.audio.is_some();
    let top = notice::status_top(h, osd_top(m, w, h), extra, compact);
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
