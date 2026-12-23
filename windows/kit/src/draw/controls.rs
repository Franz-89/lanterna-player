//! Shared drawing for the Lanterna empty state and settings controls.

use crate::draw::icons::Icon;
use crate::gfx::{Align, Canvas, Result};
use crate::theme::{self, Color};
use crate::util::Rect;

/// The fill of an interactive element: pressed wins over hovered, `None` when neither.
pub fn interaction_highlight(hot: bool, pressed: bool) -> Option<Color> {
    if pressed {
        Some(theme::PRESSED_BG)
    } else if hot {
        Some(theme::HOVER_BG)
    } else {
        None
    }
}

pub fn draw_lantern(c: &Canvas, cx: f32, cy: f32, s: f32) -> Result<()> {
    draw_lantern_with_glow(c, cx, cy, s, 1.0)
}

pub fn draw_lantern_with_glow(c: &Canvas, cx: f32, cy: f32, s: f32, glow: f32) -> Result<()> {
    let y = |v| cy + (v - 90.0) * s;
    let rect = |x, top, w, h| Rect::new(cx + x * s, y(top), w * s, h * s);
    let warm = theme::WARM;
    let honey = theme::HONEY;
    let cream = theme::CREAM;
    c.fill_glow(cx, y(111.0), 110.0 * s, theme::WARM_GLOW.faded(glow))?;
    c.fill_glow(cx, y(99.0), 50.0 * s, warm.with_alpha(0.26 * glow))?;

    // Bow, domed cap, amber lens and the hot core reflected in the glass.
    c.stroke_rrect(
        rect(-11.0, theme::LANTERN_TOP, 22.0, 26.0),
        11.0 * s,
        2.6 * s,
        warm,
    );
    let lens = rect(-21.0, 73.0, 42.0, 53.0);
    c.wash(
        lens,
        10.0 * s,
        [
            honey.faded(0.50),
            warm.faded(0.15),
            warm.faded(0.40),
            honey.faded(0.80),
        ],
    )?;
    c.stroke_rrect(lens, 10.0 * s, 2.0 * s, warm);
    c.fill_rrect(rect(-16.0, 82.0, 2.0, 23.0), s, cream.faded(0.60));
    c.fill_glow(cx, y(101.0), 31.0 * s, warm.faded(0.85 * glow))?;
    c.fill_rrect(rect(-5.5, 87.0, 11.0, 25.0), 5.5 * s, cream);
    c.fill_rrect(rect(-2.5, 92.0, 5.0, 18.0), 2.5 * s, theme::TEXT);
    for y in [67.0, theme::LANTERN_BASE - 9.0] {
        let cap = rect(-25.0, y, 50.0, 9.0);
        c.wash(cap, 4.5 * s, [cream, warm, warm, honey])?;
        c.rim(cap, 4.5 * s)?;
    }

    Ok(())
}

pub fn draw_honey_face(c: &Canvas, r: Rect, hot: bool, pressed: bool) -> Result<()> {
    let face = if pressed { r.inflate(-2.0, -1.0) } else { r };
    c.wash(
        face,
        face.h / 2.0,
        [theme::CREAM, theme::WARM, theme::WARM, theme::HONEY],
    )?;
    if hot && !pressed {
        c.fill_rrect(face, face.h / 2.0, Color::white(0.12));
    }
    c.rim(face, face.h / 2.0)
}

/// The primary action button: the honey face, its label in ink and the pill-shaped focus ring.
pub fn draw_primary_button(
    c: &Canvas,
    r: Rect,
    label: &str,
    hot: bool,
    pressed: bool,
    focused: bool,
) -> Result<()> {
    draw_honey_face(c, r, hot, pressed)?;
    c.text(label, r, &c.fonts.button, theme::INK);
    if focused {
        c.focus(r, r.h / 2.0);
    }
    Ok(())
}

pub fn draw_control_frame(c: &Canvas, r: Rect, focused: bool) {
    let radius = theme::CONTROL_RADIUS;
    c.fill_rrect(r, radius, theme::BUTTON_BG);
    c.stroke_rrect(r, radius, c.hairline(), theme::BUTTON_BORDER);
    c.stroke_rrect(r.inflate(-1.0, -1.0), radius - 1.0, 1.0, Color::black(0.15));
    if focused {
        c.focus(r, radius);
    }
}

/// The raised face of the chosen one of several choices, or the highlight of another one.
pub fn draw_choice_face(
    c: &Canvas,
    face: Rect,
    radius: f32,
    selected: bool,
    highlight: Option<Color>,
) -> Result<()> {
    if selected {
        c.fill_rrect(
            Rect {
                y: face.y + 1.5,
                ..face
            },
            radius,
            Color::black(0.30),
        );
        c.fill_rrect(face, radius, theme::SELECTED_BG);
        c.wash(face, radius, theme::GLASS_LIGHT)?;
        c.rim(face, radius)?;
    }
    if let Some(bg) = highlight {
        c.fill_rrect(face, radius, bg);
    }
    Ok(())
}

pub fn draw_switch(c: &Canvas, pill: Rect, on: bool, focused: bool) -> Result<()> {
    let rad = pill.h / 2.0;
    if on {
        c.wash(
            pill,
            rad,
            [theme::CREAM, theme::WARM, theme::WARM, theme::HONEY],
        )?;
    } else {
        c.fill_rrect(pill, rad, theme::SELECTED_BG);
    }
    c.rim(pill, rad)?;
    let kx = if on { pill.right() - rad } else { pill.x + rad };
    let ky = pill.center().1;
    c.fill_circle(kx, ky + 1.0, rad - 2.0, theme::Color::black(0.22));
    c.fill_circle(kx, ky, rad - 3.0, if on { theme::INK } else { theme::TEXT });
    if focused {
        c.focus(pill, rad);
    }
    Ok(())
}

pub fn draw_stepper(
    c: &Canvas,
    r: Rect,
    value: &str,
    highlights: [Option<Color>; 2],
) -> Result<()> {
    let arrow = theme::SETTINGS_CONTROL_H;
    for ((x, icon), highlight) in [
        (r.x, Icon::ChevronLeft),
        (r.right() - arrow, Icon::ChevronRight),
    ]
    .into_iter()
    .zip(highlights)
    {
        let button = Rect::new(x, r.y, arrow, r.h);
        c.fill_rrect(
            button.inflate(-4.0, -4.0),
            theme::CONTROL_RADIUS - 4.0,
            highlight.unwrap_or(theme::BUTTON_BG),
        );
        c.icon(icon, button, theme::PANEL_ICON_SIZE, theme::ICON)?;
    }
    c.label(value, r.inflate(-arrow, 0.0), Align::Center, theme::TEXT);
    Ok(())
}
