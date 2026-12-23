//! Painting the panel of the photo editor from the parts of its model.

use gtk::gsk;
use gtk::prelude::*;
use lanterna_core::panels::photo_edit::{Channel, EditIcon, Graph, PartId, PartKind, PartView};

use super::geometry::{TIP_H, TIP_PAD, tip_rect};
use super::{EditUi, icons};
use crate::controls::layout::Rect;
use crate::draw::paint::{Align, Font, Painter, rgba};
use crate::panels::panel::{draw_scrollbar, highlight};
use crate::theme::{self, Color};

const SEGMENT_RADIUS: f32 = 10.0;
/// Height of the name in a tab, under its icon.
const TAB_NAME_H: f32 = 20.0;
const TRACK_H: f32 = 4.0;
/// Height of the name and the value of a slider.
const NAME_H: f32 = 22.0;
/// Room kept between the name of a slider and its value.
const VALUE_GAP: f32 = 10.0;
const POINT_R: f32 = 5.0;

pub fn draw_edit(p: &Painter, edit: &EditUi) {
    let panel = &edit.panel;
    let parts = panel.parts();
    let ring = panel.focus_visible;
    let w = theme::SETTINGS_W;
    let side = theme::SETTINGS_PAD;
    divider(p, theme::SETTINGS_HEADER_H - 10.0, w, side);
    let viewport = panel.viewport();
    let (scrolled, fixed): (Vec<_>, Vec<_>) = parts
        .iter()
        .filter(|part| part.visible().is_some())
        .partition(|part| part.clip == viewport);
    for part in fixed {
        draw_part(p, part, ring);
    }
    p.push_clip(viewport);
    for part in scrolled {
        draw_part(p, part, ring);
    }
    p.pop();
    draw_scrollbar(
        p,
        w - 9.0,
        viewport.y,
        viewport.h,
        panel.scroll(),
        panel.max_scroll(),
        24.0,
    );
    if let Some(y) = panel.footer_top() {
        divider(p, y, w, side);
    }
    let tip = edit
        .tip
        .or_else(|| ring.then(|| panel.focus()))
        .and_then(|id| parts.iter().find(|part| part.id == id));
    if let Some(part) = tip
        && let Some(visible) = part.visible()
        && !shows_its_name(p, part)
    {
        draw_tip(p, &part.name, visible);
    }
}

fn divider(p: &Painter, y: f32, w: f32, side: f32) {
    p.fill_rrect(
        Rect::new(side, y, w - 2.0 * side, p.hairline),
        0.0,
        theme::BUTTON_BORDER,
    );
}

/// The part whose name may need a tip: the others always show theirs whole, or are not named by it.
pub fn may_need_tip(part: &PartView) -> bool {
    matches!(
        part.kind,
        PartKind::Tab { .. }
            | PartKind::Segment { .. }
            | PartKind::Button { .. }
            | PartKind::Toggle { .. }
    )
}

fn shows_its_name(p: &Painter, part: &PartView) -> bool {
    let fits = |room: f32| p.measure(&part.name, Font::NOTE) <= room;
    match part.kind {
        PartKind::Button { icon: Some(_), .. } | PartKind::Toggle { icon: Some(_), .. } => false,
        PartKind::Tab { .. } => fits(part.rect.w),
        PartKind::Segment { .. } => fits(part.rect.w - 8.0),
        PartKind::Button { .. } | PartKind::Toggle { .. } => fits(part.rect.w - 16.0),
        _ => true,
    }
}

fn draw_part(p: &Painter, part: &PartView, ring: bool) {
    let r = part.rect;
    let focused = part.focused && ring;
    let hot = interaction(part.hovered, part.pressed).filter(|_| part.enabled);
    match &part.kind {
        PartKind::Title => p.text(&part.name, r, Align::Left, Font::TITLE, theme::TEXT),
        PartKind::Close => draw_close(p, r, hot, focused),
        PartKind::Label => {
            let color = if part.id == PartId::Saving {
                theme::TEXT
            } else {
                theme::WARM
            };
            p.text(&part.name, r, Align::Left, Font::BODY, color);
        }
        PartKind::Note => {
            let color = if part.id == PartId::Message {
                theme::NOTICE_WARNING
            } else {
                theme::TEXT_DIM
            };
            p.text_wrapped(&part.name, r, Font::NOTE, color);
        }
        PartKind::Tab { selected, icon } => {
            draw_tab(p, part, *selected, *icon, hot);
            if focused {
                p.focus(r.inflate(-3.0, -3.0), theme::CONTROL_RADIUS - 3.0);
            }
        }
        PartKind::Segment { selected } => {
            if !selected {
                p.fill_rrect(r, SEGMENT_RADIUS, theme::BUTTON_BG);
            }
            choice_face(p, r, SEGMENT_RADIUS, *selected, hot);
            draw_name(p, part, r.inflate(-4.0, 0.0), text_color(part, *selected));
            if focused {
                p.focus(r, SEGMENT_RADIUS);
            }
        }
        PartKind::Button { primary, icon } => {
            if *primary && part.enabled {
                draw_primary(p, part, focused);
            } else {
                draw_button(p, part, false, *icon, hot, focused);
            }
        }
        PartKind::Toggle { on, icon } => draw_button(p, part, *on, *icon, hot, focused),
        PartKind::Slider {
            fraction,
            origin,
            track,
            ..
        } => draw_slider(p, part, *fraction, *origin, *track, focused),
        PartKind::Graph(graph) => draw_graph(p, part, graph, focused),
    }
}

/// The fill of a hovered or pressed part; `None` at rest.
fn interaction(hovered: bool, pressed: bool) -> Option<Color> {
    highlight(hovered.then_some(()), pressed.then_some(()), ())
}

/// The raised face of the chosen one of several choices, or the highlight of another one.
fn choice_face(p: &Painter, face: Rect, radius: f32, selected: bool, highlight: Option<Color>) {
    if selected {
        p.fill_rrect(
            Rect {
                y: face.y + 1.5,
                ..face
            },
            radius,
            Color::black(0.30),
        );
        p.fill_rrect(face, radius, theme::SELECTED_BG);
        p.wash(face, radius, theme::GLASS_LIGHT);
        p.rim(face, radius);
    }
    if let Some(bg) = highlight {
        p.fill_rrect(face, radius, bg);
    }
}

fn draw_close(p: &Painter, r: Rect, hot: Option<Color>, focused: bool) {
    p.fill_rrect(r, r.h / 2.0, hot.unwrap_or(theme::BUTTON_BG));
    p.stroke_rrect(r, r.h / 2.0, p.hairline, theme::BUTTON_BORDER);
    let (cx, cy) = r.center();
    p.icon(
        crate::draw::icons::Icon::Close,
        cx,
        cy,
        theme::PANEL_ICON_SIZE,
        theme::ICON,
    );
    if focused {
        p.focus(r, r.h / 2.0);
    }
}

fn text_color(part: &PartView, strong: bool) -> Color {
    if !part.enabled {
        theme::ICON_DISABLED
    } else if strong {
        theme::TEXT
    } else {
        theme::TEXT_DIM
    }
}

/// The name in the middle of `r`: in the font of the buttons where it fits, else in the small one, which is cut
/// with an ellipsis.
fn draw_name(p: &Painter, part: &PartView, r: Rect, color: Color) {
    let font = if p.measure(&part.name, Font::BUTTON) <= r.w {
        Font::BUTTON
    } else {
        Font::NOTE
    };
    p.text(&part.name, r, Align::Center, font, color);
}

fn draw_tab(p: &Painter, part: &PartView, selected: bool, icon: EditIcon, hot: Option<Color>) {
    let r = part.rect;
    let face = r.inflate(-1.0, 0.0);
    choice_face(p, face, theme::CONTROL_RADIUS - 3.0, selected, hot);
    let color = text_color(part, selected);
    let above = Rect::new(r.x, r.y + 4.0, r.w, r.h - TAB_NAME_H - 6.0);
    let (cx, cy) = above.center();
    p.icon(icons::symbol(icon), cx, cy, theme::PANEL_ICON_SIZE, color);
    let name = Rect::new(r.x, r.bottom() - TAB_NAME_H - 3.0, r.w, TAB_NAME_H);
    p.text(&part.name, name, Align::Center, Font::NOTE, color);
}

/// The primary action: the honey face, its label in ink and the pill-shaped focus ring.
fn draw_primary(p: &Painter, part: &PartView, focused: bool) {
    let r = part.rect;
    let face = if part.pressed {
        r.inflate(-2.0, -1.0)
    } else {
        r
    };
    p.face(face);
    if part.hovered && !part.pressed {
        p.fill_rrect(face, face.h / 2.0, Color::white(0.12));
    }
    draw_name(p, part, r.inflate(-8.0, 0.0), theme::INK);
    if focused {
        p.focus(r, r.h / 2.0);
    }
}

/// A plain button, or one that stays down while `on`.
fn draw_button(
    p: &Painter,
    part: &PartView,
    on: bool,
    icon: Option<EditIcon>,
    hot: Option<Color>,
    focused: bool,
) {
    let r = part.rect;
    let radius = theme::CONTROL_RADIUS.min(r.h / 2.0);
    if on {
        choice_face(p, r, radius, true, hot);
    } else {
        let face = if part.enabled {
            theme::BUTTON_BG
        } else {
            theme::BUTTON_BG.faded(0.5)
        };
        p.fill_rrect(r, radius, hot.unwrap_or(face));
        p.stroke_rrect(r, radius, p.hairline, theme::BUTTON_BORDER);
    }
    let color = text_color(part, true);
    match icon {
        Some(icon) => {
            let (cx, cy) = r.center();
            p.icon(icons::symbol(icon), cx, cy, theme::PANEL_ICON_SIZE, color);
        }
        None => draw_name(p, part, r.inflate(-8.0, 0.0), color),
    }
    if focused {
        p.focus(r, radius);
    }
}

fn draw_slider(
    p: &Painter,
    part: &PartView,
    fraction: f32,
    origin: f32,
    track: Rect,
    focused: bool,
) {
    let r = part.rect;
    let faded = |color: Color| {
        if part.enabled {
            color
        } else {
            color.faded(0.4)
        }
    };
    // The value keeps its room: a long name is cut before it.
    let value_w = p.measure(&part.value, Font::BODY).ceil() + 1.0;
    let row = Rect::new(track.x, r.y, track.w, (track.y - r.y).min(NAME_H));
    p.text(
        &part.name,
        Rect {
            w: (row.w - value_w - VALUE_GAP).max(0.0),
            ..row
        },
        Align::Left,
        Font::BODY,
        faded(theme::TEXT),
    );
    let value = Rect {
        x: row.right() - value_w,
        w: value_w,
        ..row
    };
    p.text(
        &part.value,
        value,
        Align::Right,
        Font::BODY,
        faded(theme::TEXT_DIM),
    );
    let cy = track.y;
    let bar = |from: f32, to: f32| {
        let (a, b) = (from.min(to), from.max(to));
        Rect::new(
            track.x + track.w * a,
            cy - TRACK_H / 2.0,
            track.w * (b - a),
            TRACK_H,
        )
    };
    p.fill_rrect(bar(0.0, 1.0), TRACK_H / 2.0, faded(theme::SLIDER_REST));
    if origin > 0.0 && origin < 1.0 {
        // Where nothing changes.
        let x = track.x + track.w * origin;
        p.fill_rrect(
            Rect::new(x - 1.0, cy - 6.0, 2.0, 12.0),
            1.0,
            faded(theme::SLIDER_BUFFERED),
        );
    }
    p.fill_rrect(
        bar(origin, fraction),
        TRACK_H / 2.0,
        faded(theme::SLIDER_PLAYED),
    );
    let knob = if part.hovered || part.pressed {
        theme::BAR_KNOB_HOVER_R
    } else {
        theme::BAR_KNOB_REST_R
    };
    let x = track.x + track.w * fraction;
    p.fill_circle(x, cy + 0.75, knob + 1.0, Color::black(0.28));
    p.fill_circle(
        x,
        cy,
        knob,
        if part.enabled {
            theme::TEXT
        } else {
            Color::rgba(0.5, 0.5, 0.53, 1.0)
        },
    );
    if focused {
        p.focus(r.inflate(2.0, -1.0), SEGMENT_RADIUS);
    }
}

/// The colour a curve has.
pub const fn channel_color(channel: Channel) -> Color {
    match channel {
        Channel::All => theme::TEXT,
        Channel::Red => theme::CHANNEL_RED,
        Channel::Green => theme::CHANNEL_GREEN,
        Channel::Blue => theme::CHANNEL_BLUE,
    }
}

/// A closed shape through `points`, filled.
fn fill_polygon(p: &Painter, points: &[(f32, f32)], color: Color) {
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    let path = gsk::PathBuilder::new();
    path.move_to(first.0, first.1);
    for point in rest {
        path.line_to(point.0, point.1);
    }
    path.close();
    p.snap
        .append_fill(&path.to_path(), gsk::FillRule::Winding, &rgba(color));
}

/// An open line through `points`, `width` thick.
fn polyline(p: &Painter, points: &[(f32, f32)], width: f32, color: Color) {
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    let path = gsk::PathBuilder::new();
    path.move_to(first.0, first.1);
    for point in rest {
        path.line_to(point.0, point.1);
    }
    let stroke = gsk::Stroke::new(width);
    stroke.set_line_join(gsk::LineJoin::Round);
    stroke.set_line_cap(gsk::LineCap::Round);
    p.snap.append_stroke(&path.to_path(), &stroke, &rgba(color));
}

fn draw_graph(p: &Painter, part: &PartView, graph: &Graph, focused: bool) {
    let plot = graph.plot;
    let at = |(x, y): (f32, f32)| (plot.x + plot.w * x, plot.bottom() - plot.h * y);
    let channel = graph
        .curves
        .last()
        .map_or(Channel::All, |curve| curve.channel);
    p.fill_rrect(part.rect, SEGMENT_RADIUS, Color::black(0.28));
    p.stroke_rrect(part.rect, SEGMENT_RADIUS, p.hairline, theme::BUTTON_BORDER);
    if graph.histogram.len() > 1 {
        let last = (graph.histogram.len() - 1) as f32;
        let mut hill = vec![at((0.0, 0.0))];
        hill.extend(
            graph
                .histogram
                .iter()
                .enumerate()
                .map(|(i, h)| at((i as f32 / last, *h))),
        );
        hill.push(at((1.0, 0.0)));
        fill_polygon(p, &hill, channel_color(channel).with_alpha(0.22));
    }
    let grid = Color::white(0.12);
    for i in 1..4 {
        let k = i as f32 / 4.0;
        crate::draw::paint::line(p, at((k, 0.0)), at((k, 1.0)), p.hairline, grid);
        crate::draw::paint::line(p, at((0.0, k)), at((1.0, k)), p.hairline, grid);
    }
    p.stroke_rrect(plot, 0.0, p.hairline, grid);
    crate::draw::paint::line(
        p,
        at((0.0, 0.0)),
        at((1.0, 1.0)),
        p.hairline,
        Color::white(0.22),
    );
    let last = graph.curves.len().saturating_sub(1);
    for (i, curve) in graph.curves.iter().enumerate() {
        let line: Vec<_> = curve.line.iter().map(|point| at(*point)).collect();
        let color = channel_color(curve.channel);
        if i == last {
            polyline(p, &line, 4.0, Color::black(0.35));
            polyline(p, &line, 2.0, color);
        } else {
            polyline(p, &line, 1.5, color.with_alpha(0.5));
        }
    }
    for (i, point) in graph.points.iter().enumerate() {
        let (x, y) = at(*point);
        let selected = graph.selected == Some(i);
        let radius = if selected { POINT_R + 1.5 } else { POINT_R };
        p.fill_circle(x, y, radius + 1.5, Color::black(0.6));
        p.fill_circle(
            x,
            y,
            radius,
            if selected {
                theme::WARM
            } else {
                channel_color(channel)
            },
        );
    }
    if focused {
        p.focus(part.rect, SEGMENT_RADIUS);
    }
}

/// The name of a part that does not show it, above the part or below it, inside the panel.
fn draw_tip(p: &Painter, name: &str, part: Rect) {
    let most = theme::SETTINGS_W - 2.0 * theme::SETTINGS_INSET;
    let w = (p.measure(name, Font::NOTE).ceil() + 2.0 * TIP_PAD).min(most);
    let r = tip_rect(part, w);
    p.fill_rrect(r.inflate(1.0, 1.0), TIP_H / 2.0 + 1.0, Color::black(0.5));
    p.fill_rrect(r, TIP_H / 2.0, theme::SETTINGS_BG.with_alpha(1.0));
    p.stroke_rrect(r, TIP_H / 2.0, p.hairline, theme::BUTTON_BORDER);
    p.text(
        name,
        r.inflate(-TIP_PAD + 2.0, 0.0),
        Align::Center,
        Font::NOTE,
        theme::TEXT,
    );
}
