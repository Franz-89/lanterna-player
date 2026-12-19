//! The side panel laid over the video: the settings, about, shortcuts or playlist panel, drawn in panel-local
//! coordinates (the origin is the panel's top-left corner) like windows/src/ui/settings_panel.rs and
//! about_panel.rs. The layer places the glass body and fades and slides it in.

use gtk::prelude::*;

use super::about::{AboutPanel, Part as AboutPart};
use super::layout::Rect;
use super::model::Icon;
use super::paint::{Align, Font, Painter};
use super::playlist::PlaylistPanel;
use super::settings::{self, Control, Part, Row, SettingsPanel, Stop};
use super::shortcuts::ShortcutsPanel;
use crate::strings;
use crate::theme::{self, Color};

/// What the panel slot shows.
pub enum Panel {
    Settings(SettingsPanel),
    About(AboutPanel),
    Shortcuts(ShortcutsPanel),
    Playlist(PlaylistPanel),
}

impl Panel {
    /// Brings the panel in line with a window `client_w` wide and a panel `height` tall.
    pub fn set_size(&mut self, client_w: f32, height: f32) {
        match self {
            Panel::Settings(p) => p.set_height(height),
            Panel::About(p) => p.set_height(height),
            Panel::Shortcuts(p) => p.set_size(ShortcutsPanel::width_for(client_w), height),
            Panel::Playlist(p) => p.set_size(PlaylistPanel::width_for(client_w), height),
        }
    }

    /// Width of the panel in a window `client_w` wide: the settings and about panels are fixed,
    /// the shortcuts panel is as wide as the window allows.
    pub fn width_for(&self, client_w: f32) -> f32 {
        match self {
            Panel::Shortcuts(_) => ShortcutsPanel::width_for(client_w),
            Panel::Playlist(_) => PlaylistPanel::width_for(client_w),
            _ => theme::SETTINGS_W,
        }
    }

    pub fn height(&self) -> f32 {
        match self {
            Panel::Settings(p) => p.height,
            Panel::About(p) => p.height,
            Panel::Shortcuts(p) => p.height,
            Panel::Playlist(p) => p.height,
        }
    }

    pub fn draw(&self, p: &Painter) {
        match self {
            Panel::Settings(s) => draw_settings(p, s),
            Panel::About(a) => draw_about(p, a),
            Panel::Shortcuts(s) => s.draw(p),
            Panel::Playlist(l) => l.draw(p),
        }
    }
}

fn highlight(hot: bool, pressed: bool) -> Option<Color> {
    if pressed {
        Some(theme::PRESSED_BG)
    } else if hot {
        Some(theme::HOVER_BG)
    } else {
        None
    }
}

/// What the frame shared by both panels shows.
struct Frame<'a> {
    title: &'a str,
    close_bg: Option<Color>,
    close_focused: bool,
    height: f32,
    max_scroll: f32,
    scroll: f32,
}

/// Title, close button, separator and clipped scroll area shared by both panels.
fn frame(p: &Painter, f: Frame, content: impl FnOnce()) {
    let Frame {
        title,
        close_bg,
        close_focused,
        height,
        max_scroll,
        scroll,
    } = f;
    let w = theme::SETTINGS_W;
    let x = theme::SETTINGS_PAD;
    let head = theme::SETTINGS_HEADER_H;
    let inner = w - 2.0 * x;
    p.text(
        title,
        Rect::new(x, 18.0, inner - 44.0, 36.0),
        Align::Left,
        Font::TITLE,
        theme::TEXT,
    );
    let close = Rect::new(w - x - 36.0, 18.0, 36.0, 36.0);
    p.fill_rrect(close, close.h / 2.0, close_bg.unwrap_or(theme::BUTTON_BG));
    p.stroke_rrect(close, close.h / 2.0, p.hairline, theme::BUTTON_BORDER);
    let (cx, cy) = close.center();
    p.icon(Icon::Close, cx, cy, theme::CHEVRON_SIZE, theme::ICON);
    if close_focused {
        p.focus(close, close.h / 2.0);
    }
    p.fill_rrect(
        Rect::new(x, head - 10.0, inner, p.hairline),
        0.0,
        theme::BUTTON_BORDER,
    );

    let viewport = (height - head - 8.0).max(0.0);
    p.push_clip(Rect::new(0.0, head, w, viewport));
    content();
    p.pop();
    if max_scroll > 0.0 {
        let h = viewport * viewport / (viewport + max_scroll);
        let y = head + (viewport - h) * scroll / max_scroll;
        p.fill_rrect(Rect::new(w - 9.0, y, 3.0, h), 1.5, theme::SLIDER_BUFFERED);
    }
}

// ---------------------------------------------------------------------------------------- settings

pub fn draw_settings(p: &Painter, s: &SettingsPanel) {
    let close_bg = highlight(s.hot == Some(Part::Close), s.pressed == Some(Part::Close));
    let f = Frame {
        title: strings::settings_title(),
        close_bg,
        close_focused: s.focus_visible && s.focus == Stop::Close,
        height: s.height,
        max_scroll: s.max_scroll(),
        scroll: s.scroll,
    };
    frame(p, f, || {
        for (i, row) in s.rows.iter().enumerate() {
            let top = s.row_top(i) - s.scroll;
            if let Some(heading) = row.id.heading() {
                let h = row.id.heading_height();
                p.text(
                    strings::text(heading),
                    Rect::new(
                        theme::SETTINGS_PAD,
                        top - h,
                        SettingsPanel::inner_w(),
                        h - 4.0,
                    ),
                    Align::Left,
                    Font::BODY,
                    theme::WARM,
                );
            }
            if top < s.height && top + row.height() > theme::SETTINGS_HEADER_H {
                draw_row(p, s, i, row);
            }
        }
        let foot_top = s.row_top(s.rows.len()) - s.scroll;
        p.text_wrapped(
            strings::settings_footnote(),
            Rect::new(
                theme::SETTINGS_PAD,
                foot_top + 4.0,
                SettingsPanel::inner_w(),
                s.footnote_h,
            ),
            Font::NOTE,
            theme::TEXT_DIM,
        );
    });
}

fn draw_row(p: &Painter, s: &SettingsPanel, i: usize, row: &Row) {
    let hl = |part: Part| highlight(s.hot == Some(part), s.pressed == Some(part));
    let r = s.control_rect(i);
    let top = s.row_top(i) - s.scroll;
    let focused = s.focus_visible && s.focus == Stop::Row(i);
    let radius = theme::CONTROL_RADIUS;
    if !matches!(row.control, Control::Switch { .. }) {
        p.text(
            row.label,
            Rect::new(r.x, top, r.w, 21.0),
            Align::Left,
            Font::BODY,
            theme::TEXT,
        );
        p.fill_rrect(r, radius, theme::BUTTON_BG);
        p.stroke_rrect(r, radius, p.hairline, theme::BUTTON_BORDER);
        p.stroke_rrect(r.inflate(-1.0, -1.0), radius - 1.0, 1.0, Color::black(0.15));
        if focused {
            p.focus(r, radius);
        }
    }
    match &row.control {
        Control::Switch { on } => {
            if let Some(bg) = hl(Part::Toggle(i)) {
                p.fill_rrect(r.inflate(8.0, 0.0), radius, bg.faded(0.55));
            }
            p.text(
                row.label,
                Rect::new(r.x, top + 8.0, r.w - 64.0, 22.0),
                Align::Left,
                Font::BODY,
                theme::TEXT,
            );
            if let Some(h) = row.hint {
                p.text(
                    h,
                    Rect::new(r.x, top + 29.0, r.w - 64.0, 20.0),
                    Align::Left,
                    Font::NOTE,
                    theme::TEXT_DIM,
                );
            }
            let pill = Rect::new(
                r.right() - theme::SWITCH_W,
                r.center().1 - theme::SWITCH_H / 2.0,
                theme::SWITCH_W,
                theme::SWITCH_H,
            );
            let rad = pill.h / 2.0;
            if *on {
                p.wash(
                    pill,
                    rad,
                    [theme::CREAM, theme::WARM, theme::WARM, theme::HONEY],
                );
            } else {
                p.fill_rrect(pill, rad, theme::SELECTED_BG);
            }
            p.rim(pill, rad);
            let kx = if *on {
                pill.right() - rad
            } else {
                pill.x + rad
            };
            let ky = pill.center().1;
            p.fill_circle(kx, ky + 1.0, rad - 2.0, Color::black(0.22));
            p.fill_circle(
                kx,
                ky,
                rad - 3.0,
                if *on { theme::INK } else { theme::TEXT },
            );
            if focused {
                p.focus(pill, rad);
            }
        }
        Control::Info { value } => {
            p.text(
                value,
                Rect::new(r.x + 14.0, r.y, r.w - 28.0, r.h),
                Align::Left,
                Font::BUTTON,
                theme::TEXT,
            );
        }
        Control::Action { value, button } => {
            let off = row.is_disabled(0);
            let b = SettingsPanel::action_button(r);
            p.text(
                value,
                Rect::new(r.x + 14.0, r.y, r.w - b.w - 14.0, r.h),
                Align::Left,
                Font::BUTTON,
                theme::TEXT,
            );
            let face = b.inflate(-4.0, -4.0);
            p.fill_rrect(
                face,
                radius - 4.0,
                if off { None } else { hl(Part::Next(i)) }.unwrap_or(theme::BUTTON_BG),
            );
            p.stroke_rrect(face, radius - 4.0, p.hairline, theme::BUTTON_BORDER);
            p.text(
                button,
                b,
                Align::Center,
                Font::BUTTON,
                if off {
                    theme::TEXT_DIM.faded(0.5)
                } else {
                    theme::TEXT
                },
            );
        }
        Control::Stepper { options, selected } => {
            let arrow = SettingsPanel::stepper_arrow_w();
            for (part, x, icon) in [
                (Part::Previous(i), r.x, Icon::ChevronLeft),
                (Part::Next(i), r.right() - arrow, Icon::ChevronRight),
            ] {
                let button = Rect::new(x, r.y, arrow, r.h);
                p.fill_rrect(
                    button.inflate(-4.0, -4.0),
                    radius - 4.0,
                    hl(part).unwrap_or(theme::BUTTON_BG),
                );
                let (cx, cy) = button.center();
                p.icon(icon, cx, cy, theme::CHEVRON_SIZE, theme::ICON);
            }
            let value = options.get(*selected).map_or("", String::as_str);
            p.text(
                value,
                Rect::new(r.x + arrow, r.y, r.w - 2.0 * arrow, r.h),
                Align::Center,
                Font::BUTTON,
                theme::TEXT,
            );
        }
        Control::Segmented { options, selected } => {
            let w = r.w / options.len().max(1) as f32;
            for (j, label) in options.iter().enumerate() {
                let seg = Rect::new(r.x + w * j as f32, r.y, w, r.h);
                let face = seg.inflate(-3.0, -3.0);
                if j == *selected {
                    p.fill_rrect(
                        Rect {
                            y: face.y + 1.5,
                            ..face
                        },
                        radius - 3.0,
                        Color::black(0.30),
                    );
                    p.fill_rrect(face, radius - 3.0, theme::SELECTED_BG);
                    p.wash(face, radius - 3.0, theme::GLASS_LIGHT);
                    p.rim(face, radius - 3.0);
                }
                let off = row.is_disabled(j);
                if let Some(bg) = hl(Part::Segment(i, j)).filter(|_| !off) {
                    p.fill_rrect(face, radius - 3.0, bg);
                }
                p.text(
                    label,
                    seg,
                    Align::Center,
                    Font::BUTTON,
                    if off {
                        theme::TEXT_DIM.faded(0.45)
                    } else if j == *selected {
                        theme::TEXT
                    } else {
                        theme::TEXT_DIM
                    },
                );
            }
        }
    }
    if let Some(detail) = &row.detail {
        p.text_wrapped(
            detail,
            Rect::new(
                r.x + 2.0,
                r.bottom() + settings::DETAIL_GAP - 2.0,
                r.w - 4.0,
                row.detail_height() - settings::DETAIL_GAP,
            ),
            Font::NOTE,
            theme::TEXT_DIM,
        );
    }
}

// ------------------------------------------------------------------------------------------ about

/// Scale of the lantern picture on the about panel.
const LANTERN_K: f32 = 0.62;

pub fn draw_about(p: &Painter, a: &AboutPanel) {
    let close_bg = highlight(
        a.hot == Some(AboutPart::Close),
        a.pressed == Some(AboutPart::Close),
    );
    let f = Frame {
        title: strings::menu_about(),
        close_bg,
        close_focused: a.focus_visible && a.focus == AboutPart::Close,
        height: a.height,
        max_scroll: a.max_scroll(),
        scroll: a.scroll,
    };
    frame(p, f, || {
        let x = theme::SETTINGS_PAD;
        let iw = AboutPanel::inner_w();
        let sy = a.scroll;
        let l = a.layout();

        // The lantern of the empty state, scaled down, centred on the panel.
        let k = LANTERN_K;
        p.snap.save();
        p.translate(
            theme::SETTINGS_W / 2.0 - theme::LANTERN_SIZE / 2.0 * k,
            84.0 - sy - theme::LANTERN_TOP * k,
        );
        p.snap.scale(k, k);
        p.lantern(Rect::new(
            0.0,
            0.0,
            theme::LANTERN_SIZE,
            theme::LANTERN_SIZE,
        ));
        p.snap.restore();

        p.text(
            strings::app_name(),
            Rect::new(x, 140.0 - sy, iw, 44.0),
            Align::Center,
            Font::EMPTY_NAME,
            theme::TEXT,
        );
        p.text(
            &format!("{} {}", strings::about_version(), a.version),
            a.version_rect(),
            Align::Center,
            Font::EMPTY_HINT,
            theme::TEXT_DIM,
        );
        p.text(
            strings::about_tagline(),
            Rect::new(x, 212.0 - sy, iw, 24.0),
            Align::Center,
            Font::EMPTY_HINT,
            theme::TEXT,
        );

        let radius = theme::CONTROL_RADIUS;
        for (part, label) in [
            (AboutPart::Licences, strings::about_open_licenses()),
            (AboutPart::Notices, strings::about_open_notices()),
        ] {
            let Some(r) = a.part_rect(part) else { continue };
            p.fill_rrect(
                r,
                radius,
                highlight(a.hot == Some(part), a.pressed == Some(part)).unwrap_or(theme::BUTTON_BG),
            );
            p.stroke_rrect(r, radius, p.hairline, theme::BUTTON_BORDER);
            p.stroke_rrect(r.inflate(-1.0, -1.0), radius - 1.0, 1.0, Color::black(0.15));
            p.text(label, r, Align::Center, Font::BUTTON, theme::TEXT);
            if a.focus_visible && a.focus == part {
                p.focus(r, radius);
            }
        }

        p.fill_rrect(
            Rect::new(x, l.separator_y - sy, iw, p.hairline),
            0.0,
            theme::BUTTON_BORDER,
        );
        p.text(
            strings::about_components(),
            Rect::new(x, l.heading_y - sy, iw, 22.0),
            Align::Left,
            Font::BODY,
            theme::TEXT,
        );

        if a.components.is_empty() {
            p.text(
                strings::about_no_licenses(),
                a.item_rect(0),
                Align::Left,
                Font::NOTE,
                theme::TEXT_DIM,
            );
            return;
        }
        for (i, comp) in a.components.iter().enumerate() {
            let r = a.item_rect(i);
            if !a.is_visible(r) {
                continue;
            }
            p.text(
                &comp.name,
                Rect::new(r.x, r.y + 3.0, r.w, 20.0),
                Align::Left,
                Font::BODY,
                theme::TEXT,
            );
            p.text(
                &comp.detail(),
                Rect::new(r.x, r.y + 22.0, r.w, 18.0),
                Align::Left,
                Font::NOTE,
                theme::TEXT_DIM,
            );
        }
    });
}
