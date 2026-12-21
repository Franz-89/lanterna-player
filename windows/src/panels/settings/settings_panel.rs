//! The settings panel: model, layout, hit testing, keyboard handling and drawing of the overlay
//! on the right edge of the window. It knows nothing about windows or the player: the application
//! feeds it the current values and applies the [`Change`]s it reports.

mod model;
mod models_view;
mod rows;
mod values;

pub use model::*;
pub use models_view::*;
pub use rows::*;
pub use values::*;

use crate::draw::gfx::{Align, Canvas, Result};
use crate::panels::overlay_draw::{
    OverlayHeader, close_rect, draw_clipped, draw_header, draw_scrollbar,
};
use crate::panels::scroll::{Scroll, clamp_scroll, scroll_key_offset};
use crate::panels::settings::settings_ui::WHEEL_STEP;
use crate::platform::util::Rect;
use crate::strings::{self, Key};
use crate::theme;
use lanterna_kit::controls::{draw_control_frame, draw_stepper, draw_switch};

pub struct SettingsPanel {
    pub(crate) title: Key,
    pub(crate) remote_qr: Option<Box<lanterna_core::cast::http::remote::qr::Matrix>>,
    pub rows: Vec<Row>,
    /// Scroll offset of the rows in dip.
    pub scroll: f32,
    /// Height inside the floating panel in dip.
    pub height: f32,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    pub focus: Stop,
    /// The focus ring only shows once the keyboard has been used.
    pub focus_visible: bool,
}

impl SettingsPanel {
    pub fn new(rows: Vec<Row>, height: f32) -> SettingsPanel {
        let focus = rows
            .iter()
            .position(|r| !matches!(r.control, Control::Info { .. }))
            .map_or(Stop::Close, Stop::Row);
        SettingsPanel {
            title: Key::SettingsTitle,
            remote_qr: None,
            rows,
            scroll: 0.0,
            height,
            hot: None,
            pressed: None,
            focus,
            focus_visible: false,
        }
    }

    /// Replaces the rows after a hardware, calibration, or language update, restoring keyboard
    /// focus to the same [`RowId`] (or the nearest valid stop if that row disappeared).
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        let prev_focus = match self.focus {
            Stop::Close => None,
            Stop::Row(i) => Some((i, self.rows.get(i).map(|r| r.id))),
        };
        // A hover or a held press stays on the same control when its row is still there, even if
        // the rebuild moved it; otherwise it is dropped.
        let (hot, pressed) = (self.hot, self.pressed);
        let hot = hot.and_then(|part| self.remap_part(part, &rows));
        let pressed = pressed.and_then(|part| self.remap_part(part, &rows));
        self.rows = rows;
        self.hot = hot;
        self.pressed = pressed;
        self.focus = match prev_focus {
            None => Stop::Close,
            Some((old_i, Some(id))) => {
                if let Some(new_i) = self
                    .rows
                    .iter()
                    .position(|r| r.id == id && !matches!(r.control, Control::Info { .. }))
                {
                    Stop::Row(new_i)
                } else {
                    self.stops()
                        .into_iter()
                        .filter_map(|s| match s {
                            Stop::Row(i) => Some(i),
                            Stop::Close => None,
                        })
                        .min_by_key(|&i| i.abs_diff(old_i))
                        .map_or(Stop::Close, Stop::Row)
                }
            }
            Some((old_i, None)) => self
                .stops()
                .into_iter()
                .filter_map(|s| match s {
                    Stop::Row(i) => Some(i),
                    Stop::Close => None,
                })
                .min_by_key(|&i| i.abs_diff(old_i))
                .map_or(Stop::Close, Stop::Row),
        };
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// `part` of the current rows, named by the same row in `new_rows`; `None` when that row is gone
    /// or no longer has such a part.
    fn remap_part(&self, part: Part, new_rows: &[Row]) -> Option<Part> {
        let old = match part {
            Part::Close => return Some(Part::Close),
            Part::Segment(i, _) | Part::Previous(i) | Part::Next(i) | Part::Toggle(i) => i,
        };
        let id = self.rows.get(old)?.id;
        let new = new_rows.iter().position(|r| r.id == id)?;
        let row = &new_rows[new];
        let mapped = match part {
            Part::Close => Part::Close,
            Part::Segment(_, j) => Part::Segment(new, j),
            Part::Previous(_) => Part::Previous(new),
            Part::Next(_) => Part::Next(new),
            Part::Toggle(_) => Part::Toggle(new),
        };
        let fits = match (mapped, &row.control) {
            (Part::Segment(_, j), Control::Segmented { options, .. }) => {
                j < options.len() && !row.is_disabled(j)
            }
            (Part::Previous(_), Control::Stepper { .. }) => true,
            (Part::Next(_), Control::Stepper { .. }) => true,
            (Part::Next(_), Control::Action { enabled, .. }) => *enabled,
            (Part::Toggle(_), Control::Switch { .. }) => true,
            _ => false,
        };
        fits.then_some(mapped)
    }

    pub fn row_top(&self, i: usize) -> f32 {
        theme::SETTINGS_HEADER_H
            + self.rows[..i]
                .iter()
                .map(|r| r.height() + r.id.heading_height())
                .sum::<f32>()
            + self.rows.get(i).map_or(0.0, |row| row.id.heading_height())
    }

    /// Total height of the rows and the footnote, in dip.
    pub fn content_height(&self) -> f32 {
        self.row_top(self.rows.len())
            + if self.title == Key::SettingsTitle {
                52.0
            } else {
                12.0
            }
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.height).max(0.0)
    }

    pub fn set_height(&mut self, height: f32) {
        self.height = height;
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// Page Up, Page Down, Home and End: a page is the visible rows, a line one wheel notch.
    pub fn scroll_key(&mut self, key: Scroll) {
        let view = (self.height - theme::SETTINGS_HEADER_H - 8.0).max(0.0);
        self.scroll = scroll_key_offset(self.scroll, key, view, self.max_scroll(), WHEEL_STEP);
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll = clamp_scroll(self.scroll, delta, self.max_scroll());
    }

    fn inner_w() -> f32 {
        theme::SETTINGS_W - 2.0 * theme::SETTINGS_PAD
    }

    pub fn close_rect() -> Rect {
        close_rect(theme::SETTINGS_W, false)
    }

    /// Rectangle of the control of row `i` (scrolled), panel-local dip.
    pub fn control_rect(&self, i: usize) -> Rect {
        let top = self.row_top(i) - self.scroll;
        let row = &self.rows[i];
        match row.control {
            Control::Switch { .. } => Rect::new(
                theme::SETTINGS_PAD,
                top,
                Self::inner_w(),
                row.height() - 6.0,
            ),
            Control::Info { .. } => Rect::new(
                theme::SETTINGS_PAD,
                top + 22.0,
                Self::inner_w(),
                row.info_value_height(),
            ),
            _ => Rect::new(
                theme::SETTINGS_PAD,
                top + 25.0 + row.hint_height(),
                Self::inner_w(),
                theme::SETTINGS_CONTROL_H,
            ),
        }
    }

    /// Panel-local rectangle of segment `j` of segmented row `i` (including disabled segments, for UIA).
    pub fn segment_rect(&self, i: usize, j: usize) -> Option<Rect> {
        let row = self.rows.get(i)?;
        let Control::Segmented { options, .. } = &row.control else {
            return None;
        };
        if j >= options.len() {
            return None;
        }
        let r = self.control_rect(i);
        let w = r.w / options.len().max(1) as f32;
        Some(Rect::new(r.x + w * j as f32, r.y, w, r.h))
    }

    /// The button of an action row: the right part of its control.
    fn action_button(r: Rect) -> Rect {
        let w = (r.w * 0.38).min(150.0);
        Rect::new(r.right() - w, r.y, w, r.h)
    }

    fn stepper_arrow_w() -> f32 {
        theme::SETTINGS_CONTROL_H
    }

    /// Every clickable part with its rectangle, scrolled; the close button is fixed.
    pub fn parts(&self) -> Vec<(Part, Rect)> {
        let mut out = vec![(Part::Close, Self::close_rect())];
        for (i, row) in self.rows.iter().enumerate() {
            let r = self.control_rect(i);
            match &row.control {
                Control::Switch { .. } => out.push((Part::Toggle(i), r)),
                Control::Action { enabled: true, .. } => {
                    out.push((Part::Next(i), Self::action_button(r)))
                }
                Control::Action { .. } => {}
                Control::Info { .. } => {}
                Control::Stepper { .. } => {
                    out.push((
                        Part::Previous(i),
                        Rect::new(r.x, r.y, Self::stepper_arrow_w(), r.h),
                    ));
                    out.push((
                        Part::Next(i),
                        Rect::new(
                            r.x + Self::stepper_arrow_w(),
                            r.y,
                            r.w - Self::stepper_arrow_w(),
                            r.h,
                        ),
                    ));
                }
                Control::Segmented { options, .. } => {
                    let w = r.w / options.len().max(1) as f32;
                    for j in 0..options.len() {
                        if !row.is_disabled(j) {
                            out.push((
                                Part::Segment(i, j),
                                Rect::new(r.x + w * j as f32, r.y, w, r.h),
                            ));
                        }
                    }
                }
            }
        }
        out
    }

    /// The part under a panel-local point. Rows scrolled under the header are not clickable there.
    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        let parts = self.parts();
        let in_rows = y >= theme::SETTINGS_HEADER_H && y < self.height - 8.0;
        parts
            .iter()
            .find(|(p, r)| r.contains(x, y) && (*p == Part::Close || in_rows))
            .map(|(p, _)| *p)
    }

    pub fn stops(&self) -> Vec<Stop> {
        std::iter::once(Stop::Close)
            .chain(
                self.rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| !matches!(r.control, Control::Info { .. }))
                    .map(|(i, _)| Stop::Row(i)),
            )
            .collect()
    }

    fn scroll_to_focus(&mut self) {
        if let Stop::Row(i) = self.focus {
            let (top, h) = (self.row_top(i), self.rows[i].height());
            let view_top = theme::SETTINGS_HEADER_H;
            if top - self.scroll < view_top {
                self.scroll = top - view_top;
            } else if top + h - self.scroll > self.height - 8.0 {
                self.scroll = top + h - self.height + 8.0;
            }
            self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        }
    }

    fn move_focus(&mut self, delta: i32) {
        let stops = self.stops();
        let at = stops.iter().position(|s| *s == self.focus).unwrap_or(0) as i32;
        let n = stops.len() as i32;
        self.focus = stops[(at + delta).rem_euclid(n) as usize];
        self.focus_visible = true;
        self.scroll_to_focus();
    }

    /// Selects option `index` of row `i` (clamped); reports a change when the value differs.
    pub fn choose(&mut self, i: usize, index: usize) -> Outcome {
        let Some(row) = self.rows.get_mut(i) else {
            return Outcome::None;
        };
        if matches!(row.control, Control::Info { .. }) {
            return Outcome::None;
        }
        if let Control::Action { enabled, .. } = row.control {
            return if enabled {
                Outcome::Changed(Change {
                    row: row.id,
                    index: 1,
                })
            } else {
                Outcome::None
            };
        }
        let count = row.option_count();
        if count == 0 {
            return Outcome::None;
        }
        let index = index.min(count - 1);
        // A saved value that differs from the one shown still counts as a change to the shown one.
        let saved_differs =
            matches!(row.control, Control::Segmented { stored: Some(s), .. } if s != index);
        if row.is_disabled(index) || (index == row.selected() && !saved_differs) {
            return Outcome::None;
        }
        match &mut row.control {
            Control::Segmented {
                selected, stored, ..
            } => {
                *selected = index;
                *stored = None;
            }
            Control::Stepper { selected, .. } => *selected = index,
            Control::Switch { on } => *on = index == 1,
            Control::Action { .. } | Control::Info { .. } => {}
        }
        Outcome::Changed(Change { row: row.id, index })
    }

    fn step(&mut self, i: usize, delta: i32, wrap: bool) -> Outcome {
        let Some(row) = self.rows.get(i) else {
            return Outcome::None;
        };
        if matches!(row.control, Control::Info { .. }) {
            return Outcome::None;
        }
        if matches!(row.control, Control::Action { .. }) {
            // Arrow keys only move through the rows; the button is pressed with Enter or Space.
            return if delta > 0 && wrap {
                self.choose(i, 1)
            } else {
                Outcome::None
            };
        }
        if matches!(row.control, Control::Segmented { .. }) {
            let n = row.option_count();
            if n == 0 || delta == 0 {
                return Outcome::None;
            }
            let dir = delta.signum();
            let mut cur = row.selected() as i32;
            for _ in 0..n {
                let next = if wrap {
                    (cur + dir).rem_euclid(n as i32)
                } else {
                    let cand = cur + dir;
                    if cand < 0 || cand >= n as i32 {
                        return Outcome::None;
                    }
                    cand
                };
                if !self.rows[i].is_disabled(next as usize) {
                    return self.choose(i, next as usize);
                }
                cur = next;
            }
            return Outcome::None;
        }
        let n = row.option_count() as i32;
        if n == 0 {
            return Outcome::None;
        }
        let at = row.selected() as i32;
        let next = if wrap {
            (at + delta).rem_euclid(n)
        } else {
            (at + delta).clamp(0, n - 1)
        };
        self.choose(i, next as usize)
    }

    /// Activates a part with the pointer.
    pub fn click(&mut self, part: Part) -> Outcome {
        match part {
            Part::Close => {
                self.focus_visible = false;
                Outcome::Close
            }
            Part::Segment(i, j) => {
                if self.rows.get(i).is_none_or(|r| r.is_disabled(j)) {
                    return Outcome::None;
                }
                self.focus_visible = false;
                self.focus = Stop::Row(i);
                self.choose(i, j)
            }
            Part::Previous(i) => {
                if self
                    .rows
                    .get(i)
                    .is_none_or(|r| matches!(r.control, Control::Info { .. }))
                {
                    return Outcome::None;
                }
                self.focus_visible = false;
                self.focus = Stop::Row(i);
                self.step(i, -1, true)
            }
            Part::Next(i) => {
                if self
                    .rows
                    .get(i)
                    .is_none_or(|r| matches!(r.control, Control::Info { .. }))
                {
                    return Outcome::None;
                }
                self.focus_visible = false;
                self.focus = Stop::Row(i);
                self.step(i, 1, true)
            }
            Part::Toggle(i) => {
                if self
                    .rows
                    .get(i)
                    .is_none_or(|r| matches!(r.control, Control::Info { .. }))
                {
                    return Outcome::None;
                }
                self.focus_visible = false;
                self.focus = Stop::Row(i);
                self.step(i, 1, true)
            }
        }
    }

    /// Handles a key; `None` when the key means nothing to the panel.
    pub fn key(&mut self, key: PanelKey) -> Outcome {
        match key {
            PanelKey::Tab { backwards } => {
                self.move_focus(if backwards { -1 } else { 1 });
                Outcome::None
            }
            PanelKey::Up | PanelKey::Down => {
                self.move_focus(if key == PanelKey::Up { -1 } else { 1 });
                Outcome::None
            }
            PanelKey::Left | PanelKey::Right => {
                self.focus_visible = true;
                let d = if key == PanelKey::Left { -1 } else { 1 };
                match self.focus {
                    Stop::Close => Outcome::None,
                    Stop::Row(i) => {
                        let wrap = matches!(self.rows[i].control, Control::Stepper { .. });
                        self.step(i, d, wrap)
                    }
                }
            }
            PanelKey::Activate => {
                self.focus_visible = true;
                match self.focus {
                    Stop::Close => Outcome::Close,
                    Stop::Row(i) => self.step(i, 1, true),
                }
            }
        }
    }

    // ------------------------------------------------------------------ drawing

    pub fn draw(&self, c: &Canvas) -> Result<()> {
        let w = theme::SETTINGS_W;
        let head = theme::SETTINGS_HEADER_H;
        draw_header(
            c,
            OverlayHeader {
                title: strings::text(self.title),
                title_w: 220.0,
                panel_w: w,
                clamp_close: false,
                close_fill: self.highlight(Part::Close),
                close_focused: self.focus_visible && self.focus == Stop::Close,
            },
        );

        // Always balance the clip, including on a failed brush allocation.
        let viewport = (self.height - head - 8.0).max(0.0);
        let result = draw_clipped(c, Rect::new(0.0, head, w, viewport), || self.draw_rows(c));
        draw_scrollbar(
            c,
            head,
            viewport,
            w - 9.0,
            self.scroll,
            self.max_scroll(),
            0.0,
        );
        result
    }

    fn draw_rows(&self, c: &Canvas) -> Result<()> {
        for (i, row) in self.rows.iter().enumerate() {
            let top = self.row_top(i) - self.scroll;
            if let Some(heading) = row.id.heading() {
                let h = row.id.heading_height();
                c.text(
                    strings::text(heading),
                    Rect::new(theme::SETTINGS_PAD, top - h, Self::inner_w(), h - 4.0),
                    &c.fonts.body,
                    theme::WARM,
                );
            }
            if top < self.height && top + row.height() > theme::SETTINGS_HEADER_H {
                self.draw_row(c, i, row)?;
            }
        }
        if self.title == Key::SettingsTitle {
            let foot_top = self.row_top(self.rows.len()) - self.scroll;
            c.text(
                strings::settings_footnote(),
                Rect::new(theme::SETTINGS_PAD, foot_top + 4.0, Self::inner_w(), 40.0),
                &c.fonts.note_wrap,
                theme::TEXT_DIM,
            );
        }
        Ok(())
    }

    fn highlight(&self, part: Part) -> Option<theme::Color> {
        lanterna_kit::controls::interaction_highlight(
            self.hot == Some(part),
            self.pressed == Some(part),
        )
    }

    fn draw_row(&self, c: &Canvas, i: usize, row: &Row) -> Result<()> {
        let r = self.control_rect(i);
        let top = self.row_top(i) - self.scroll;
        let focused = self.focus_visible && self.focus == Stop::Row(i);
        let radius = theme::CONTROL_RADIUS;
        if !matches!(row.control, Control::Switch { .. } | Control::Info { .. }) {
            c.text(
                row.label,
                Rect::new(r.x, top, r.w, 21.0),
                &c.fonts.body,
                theme::TEXT,
            );
            if let Some(hint) = row.hint_text() {
                c.text(
                    hint,
                    Rect::new(r.x, top + 21.0, r.w, row.hint_height()),
                    &c.fonts.note_wrap,
                    theme::TEXT_DIM,
                );
            }
            draw_control_frame(c, r, focused);
        }
        match &row.control {
            Control::Info { value } => {
                c.text(
                    row.label,
                    Rect::new(r.x, top, r.w, 21.0),
                    &c.fonts.body,
                    theme::TEXT,
                );
                c.text(value, r, &c.fonts.note_wrap, theme::TEXT_DIM);
                if row.id == RowId::RemoteQr
                    && let Some(matrix) = &self.remote_qr
                {
                    crate::phone_remote::panel::draw_qr(c, r, matrix);
                }
                if let Some(hint) = row.hint_text() {
                    c.text(
                        hint,
                        Rect::new(r.x, r.bottom() + 2.0, r.w, row.hint_height()),
                        &c.fonts.note_wrap,
                        theme::TEXT_DIM,
                    );
                }
            }
            Control::Switch { on } => {
                if let Some(bg) = self.highlight(Part::Toggle(i)) {
                    c.fill_rrect(r.inflate(8.0, 0.0), radius, bg.faded(0.55));
                }
                let label = Rect::new(r.x, top + 8.0, r.w - 64.0, 22.0);
                c.text(row.label, label, &c.fonts.body, theme::TEXT);
                if let Some(h) = row.hint_text() {
                    c.text(
                        h,
                        Rect::new(r.x, label.bottom() + 4.0, r.w, row.hint_height()),
                        &c.fonts.note_wrap,
                        theme::TEXT_DIM,
                    );
                }
                let cy = if row.hint_text().is_some() {
                    label.center().1
                } else {
                    r.center().1
                };
                let pill = Rect::new(
                    r.right() - theme::SWITCH_W,
                    cy - theme::SWITCH_H / 2.0,
                    theme::SWITCH_W,
                    theme::SWITCH_H,
                );
                draw_switch(c, pill, *on, focused)?;
            }
            Control::Stepper { options, selected } => {
                let value = options.get(*selected).map_or("", String::as_str);
                draw_stepper(
                    c,
                    r,
                    value,
                    [
                        self.highlight(Part::Previous(i)),
                        self.highlight(Part::Next(i)),
                    ],
                )?;
            }
            Control::Action {
                value,
                button,
                enabled,
            } => {
                let b = Self::action_button(r);
                c.label(
                    value,
                    Rect::new(r.x + 14.0, r.y, r.w - b.w - 14.0, r.h),
                    Align::Left,
                    theme::TEXT,
                );
                let face = b.inflate(-4.0, -4.0);
                c.fill_rrect(
                    face,
                    radius - 4.0,
                    self.highlight(Part::Next(i)).unwrap_or(theme::BUTTON_BG),
                );
                c.stroke_rrect(face, radius - 4.0, c.hairline(), theme::BUTTON_BORDER);
                c.label(
                    button,
                    b,
                    Align::Center,
                    if *enabled {
                        theme::TEXT
                    } else {
                        theme::ICON_DISABLED
                    },
                );
            }
            Control::Segmented {
                options, selected, ..
            } => {
                let w = r.w / options.len().max(1) as f32;
                for (j, label) in options.iter().enumerate() {
                    let seg = Rect::new(r.x + w * j as f32, r.y, w, r.h);
                    let face = seg.inflate(-3.0, -3.0);
                    let disabled = row.is_disabled(j);
                    let is_selected = !disabled && j == *selected;
                    if is_selected {
                        c.fill_rrect(
                            Rect {
                                y: face.y + 1.5,
                                ..face
                            },
                            radius - 3.0,
                            theme::Color::black(0.30),
                        );
                        c.fill_rrect(face, radius - 3.0, theme::SELECTED_BG);
                        c.wash(face, radius - 3.0, theme::GLASS_LIGHT)?;
                        c.rim(face, radius - 3.0)?;
                    }
                    if !disabled && let Some(bg) = self.highlight(Part::Segment(i, j)) {
                        c.fill_rrect(face, radius - 3.0, bg);
                    }
                    let color = if disabled {
                        theme::ICON_DISABLED
                    } else if is_selected {
                        theme::TEXT
                    } else {
                        theme::TEXT_DIM
                    };
                    c.label(label, seg, Align::Center, color);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
