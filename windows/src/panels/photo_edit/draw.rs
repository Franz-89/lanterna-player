//! Painting the panel of the photo editor from the parts of its model.

use lanterna_core::panels::photo_edit::{Channel, EditIcon, Graph, PartId, PartKind, PartView};
use lanterna_kit::controls::{draw_choice_face, draw_primary_button, interaction_highlight};

use super::{EditUi, icons};
use crate::draw::gfx::{Canvas, Result};
use crate::panels::overlay_draw::{draw_clipped, draw_close, draw_divider, draw_scrollbar};
use crate::platform::util::Rect;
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
const TIP_H: f32 = 28.0;
const TIP_PAD: f32 = 10.0;

pub(crate) fn draw(edit: &EditUi, c: &Canvas) -> Result<()> {
    let panel = &edit.panel;
    let parts = panel.parts();
    let ring = panel.focus_visible;
    draw_divider(c, theme::SETTINGS_HEADER_H - 10.0, theme::SETTINGS_W);
    let viewport = panel.viewport();
    let (scrolled, fixed): (Vec<_>, Vec<_>) = parts
        .iter()
        .filter(|p| p.visible().is_some())
        .partition(|p| p.clip == viewport);
    for part in fixed {
        draw_part(c, part, ring)?;
    }
    draw_clipped(c, viewport, || {
        scrolled
            .iter()
            .try_for_each(|part| draw_part(c, part, ring))
    })?;
    draw_scrollbar(
        c,
        viewport.y,
        viewport.h,
        theme::SETTINGS_W - 9.0,
        panel.scroll(),
        panel.max_scroll(),
        24.0,
    );
    if let Some(y) = panel.footer_top() {
        draw_divider(c, y, theme::SETTINGS_W);
    }
    let tip = edit
        .tip
        .or_else(|| ring.then(|| panel.focus()))
        .and_then(|id| parts.iter().find(|p| p.id == id));
    if let Some(part) = tip
        && let Some(visible) = part.visible()
        && !shows_its_name(c, part)
    {
        draw_tip(c, &part.name, visible);
    }
    Ok(())
}

/// The part whose name may need a tip: the others always show theirs whole, or are not named by it.
pub(super) fn may_need_tip(part: &PartView) -> bool {
    matches!(
        part.kind,
        PartKind::Tab { .. }
            | PartKind::Segment { .. }
            | PartKind::Button { .. }
            | PartKind::Toggle { .. }
    )
}

fn shows_its_name(c: &Canvas, part: &PartView) -> bool {
    let fits = |room: f32, small: bool| {
        let font = if small {
            &c.fonts.prompt_note
        } else {
            &c.fonts.button
        };
        c.fonts.measure(&part.name, font) <= room
    };
    match part.kind {
        PartKind::Button { icon: Some(_), .. } | PartKind::Toggle { icon: Some(_), .. } => false,
        PartKind::Tab { .. } => fits(part.rect.w, true),
        PartKind::Segment { .. } => fits(part.rect.w - 8.0, true),
        PartKind::Button { .. } | PartKind::Toggle { .. } => fits(part.rect.w - 16.0, true),
        _ => true,
    }
}

fn draw_part(c: &Canvas, part: &PartView, ring: bool) -> Result<()> {
    let r = part.rect;
    let focused = part.focused && ring;
    let hot = interaction_highlight(part.hovered, part.pressed).filter(|_| part.enabled);
    match &part.kind {
        PartKind::Title => c.text(&part.name, r, &c.fonts.title, theme::TEXT),
        PartKind::Close => draw_close(c, r, hot, focused),
        PartKind::Label => {
            let color = if part.id == PartId::Saving {
                theme::TEXT
            } else {
                theme::WARM
            };
            c.text(&part.name, r, &c.fonts.body_ellipsis, color);
        }
        PartKind::Note => {
            let color = if part.id == PartId::Message {
                theme::NOTICE_WARNING
            } else {
                theme::TEXT_DIM
            };
            c.text(&part.name, r, &c.fonts.note_wrap, color);
        }
        PartKind::Tab { selected, icon } => {
            draw_tab(c, part, *selected, *icon, hot)?;
            if focused {
                c.focus(r.inflate(-3.0, -3.0), theme::CONTROL_RADIUS - 3.0);
            }
        }
        PartKind::Segment { selected } => {
            if !selected {
                c.fill_rrect(r, SEGMENT_RADIUS, theme::BUTTON_BG);
            }
            draw_choice_face(c, r, SEGMENT_RADIUS, *selected, hot)?;
            draw_name(c, part, r.inflate(-4.0, 0.0), text_color(part, *selected));
            if focused {
                c.focus(r, SEGMENT_RADIUS);
            }
        }
        PartKind::Button { primary, icon } => {
            if *primary && part.enabled {
                draw_primary_button(c, r, "", part.hovered, part.pressed, focused)?;
                draw_name(c, part, r.inflate(-8.0, 0.0), theme::INK);
            } else {
                draw_button(c, part, false, *icon, hot, focused)?;
            }
        }
        PartKind::Toggle { on, icon } => draw_button(c, part, *on, *icon, hot, focused)?,
        PartKind::Slider {
            fraction,
            origin,
            track,
            ..
        } => draw_slider(c, part, *fraction, *origin, *track, focused),
        PartKind::Graph(graph) => draw_graph(c, part, graph, focused)?,
    }
    Ok(())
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
fn draw_name(c: &Canvas, part: &PartView, r: Rect, color: Color) {
    let font = if c.fonts.measure(&part.name, &c.fonts.button) <= r.w {
        &c.fonts.button
    } else {
        &c.fonts.prompt_note
    };
    c.text(&part.name, r, font, color);
}

fn draw_tab(
    c: &Canvas,
    part: &PartView,
    selected: bool,
    icon: EditIcon,
    hot: Option<Color>,
) -> Result<()> {
    let r = part.rect;
    let face = r.inflate(-1.0, 0.0);
    draw_choice_face(c, face, theme::CONTROL_RADIUS - 3.0, selected, hot)?;
    let color = text_color(part, selected);
    let above = Rect::new(r.x, r.y + 4.0, r.w, r.h - TAB_NAME_H - 6.0);
    icons::draw(c, icon, above, theme::PANEL_ICON_SIZE, color)?;
    let name = Rect::new(r.x, r.bottom() - TAB_NAME_H - 3.0, r.w, TAB_NAME_H);
    c.text(&part.name, name, &c.fonts.prompt_note, color);
    Ok(())
}

/// A plain button, or one that stays down while `on`.
fn draw_button(
    c: &Canvas,
    part: &PartView,
    on: bool,
    icon: Option<EditIcon>,
    hot: Option<Color>,
    focused: bool,
) -> Result<()> {
    let r = part.rect;
    let radius = theme::CONTROL_RADIUS.min(r.h / 2.0);
    if on {
        draw_choice_face(c, r, radius, true, hot)?;
    } else {
        let face = if part.enabled {
            theme::BUTTON_BG
        } else {
            theme::BUTTON_BG.faded(0.5)
        };
        c.fill_rrect(r, radius, hot.unwrap_or(face));
        c.stroke_rrect(r, radius, c.hairline(), theme::BUTTON_BORDER);
    }
    let color = text_color(part, true);
    match icon {
        Some(icon) => icons::draw(c, icon, r, theme::PANEL_ICON_SIZE, color)?,
        None => draw_name(c, part, r.inflate(-8.0, 0.0), color),
    }
    if focused {
        c.focus(r, radius);
    }
    Ok(())
}

fn draw_slider(
    c: &Canvas,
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
    let value_w = c.fonts.measure(&part.value, &c.fonts.body_right).ceil() + 1.0;
    let row = Rect::new(track.x, r.y, track.w, (track.y - r.y).min(NAME_H));
    c.text(
        &part.name,
        Rect {
            w: (row.w - value_w - VALUE_GAP).max(0.0),
            ..row
        },
        &c.fonts.body_ellipsis,
        faded(theme::TEXT),
    );
    let value = Rect {
        x: row.right() - value_w,
        w: value_w,
        ..row
    };
    c.text(
        &part.value,
        value,
        &c.fonts.body_right,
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
    c.fill_rrect(bar(0.0, 1.0), TRACK_H / 2.0, faded(theme::SLIDER_REST));
    if origin > 0.0 && origin < 1.0 {
        // Where nothing changes.
        let x = track.x + track.w * origin;
        c.fill_rrect(
            Rect::new(x - 1.0, cy - 6.0, 2.0, 12.0),
            1.0,
            faded(theme::SLIDER_BUFFERED),
        );
    }
    c.fill_rrect(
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
    c.fill_circle(x, cy + 0.75, knob + 1.0, Color::black(0.28));
    c.fill_circle(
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
        c.focus(r.inflate(2.0, -1.0), SEGMENT_RADIUS);
    }
}

const fn channel_color(channel: Channel) -> Color {
    match channel {
        Channel::All => theme::TEXT,
        Channel::Red => theme::CHANNEL_RED,
        Channel::Green => theme::CHANNEL_GREEN,
        Channel::Blue => theme::CHANNEL_BLUE,
    }
}

fn draw_graph(c: &Canvas, part: &PartView, graph: &Graph, focused: bool) -> Result<()> {
    let plot = graph.plot;
    let at = |(x, y): (f32, f32)| (plot.x + plot.w * x, plot.bottom() - plot.h * y);
    let channel = graph
        .curves
        .last()
        .map_or(Channel::All, |curve| curve.channel);
    c.fill_rrect(part.rect, SEGMENT_RADIUS, Color::black(0.28));
    c.stroke_rrect(
        part.rect,
        SEGMENT_RADIUS,
        c.hairline(),
        theme::BUTTON_BORDER,
    );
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
        c.fill_polygon(&hill, channel_color(channel).with_alpha(0.22))?;
    }
    let grid = Color::white(0.12);
    for i in 1..4 {
        let k = i as f32 / 4.0;
        c.line(at((k, 0.0)), at((k, 1.0)), c.hairline(), grid);
        c.line(at((0.0, k)), at((1.0, k)), c.hairline(), grid);
    }
    c.stroke_rrect(plot, 0.0, c.hairline(), grid);
    c.line(
        at((0.0, 0.0)),
        at((1.0, 1.0)),
        c.hairline(),
        Color::white(0.22),
    );
    let last = graph.curves.len().saturating_sub(1);
    for (i, curve) in graph.curves.iter().enumerate() {
        let line: Vec<_> = curve.line.iter().map(|p| at(*p)).collect();
        let color = channel_color(curve.channel);
        if i == last {
            c.polyline(&line, 4.0, Color::black(0.35))?;
            c.polyline(&line, 2.0, color)?;
        } else {
            c.polyline(&line, 1.5, color.with_alpha(0.5))?;
        }
    }
    for (i, point) in graph.points.iter().enumerate() {
        let (x, y) = at(*point);
        let selected = graph.selected == Some(i);
        let radius = if selected { POINT_R + 1.5 } else { POINT_R };
        c.fill_circle(x, y, radius + 1.5, Color::black(0.6));
        c.fill_circle(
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
        c.focus(part.rect, SEGMENT_RADIUS);
    }
    Ok(())
}

/// The name of a part that does not show it, above the part or below it, inside the panel.
fn draw_tip(c: &Canvas, name: &str, part: Rect) {
    let most = theme::SETTINGS_W - 2.0 * theme::SETTINGS_INSET;
    let w = (c.fonts.measure(name, &c.fonts.prompt_note).ceil() + 2.0 * TIP_PAD).min(most);
    let r = tip_rect(part, w);
    c.fill_rrect(r.inflate(1.0, 1.0), TIP_H / 2.0 + 1.0, Color::black(0.5));
    c.fill_rrect(r, TIP_H / 2.0, theme::SETTINGS_BG.with_alpha(1.0));
    c.stroke_rrect(r, TIP_H / 2.0, c.hairline(), theme::BUTTON_BORDER);
    c.text(
        name,
        r.inflate(-TIP_PAD + 2.0, 0.0),
        &c.fonts.prompt_note,
        theme::TEXT,
    );
}

pub(super) fn tip_rect(part: Rect, w: f32) -> Rect {
    let inset = theme::SETTINGS_INSET;
    let x = (part.center().0 - w / 2.0).clamp(inset, (theme::SETTINGS_W - inset - w).max(inset));
    let above = part.y - TIP_H - 6.0;
    let y = if above >= inset {
        above
    } else {
        part.bottom() + 6.0
    };
    Rect::new(x, y, w, TIP_H)
}
