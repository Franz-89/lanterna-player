//! The settings panel as a model: the cursor, the keyboard and the pointer.

use super::*;

// ---------------------------------------------------------------------------- the panel

/// Space above the footnote, its minimum height (one slot of two lines) and the space below it.
pub const FOOTNOTE_GAP: f32 = 4.0;
pub const FOOTNOTE_H: f32 = 40.0;
pub(super) const FOOTNOTE_BOTTOM: f32 = 8.0;

pub struct SettingsPanel {
    pub kind: PanelKind,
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
    /// Measured height of the wrapped footnote in dip; it depends on the language.
    pub footnote_h: f32,
    /// The QR code the remote panel draws in its first row.
    pub remote_qr: Option<Box<lanterna_core::cast::http::remote::qr::Matrix>>,
}

impl SettingsPanel {
    pub fn new(rows: Vec<Row>, height: f32) -> SettingsPanel {
        SettingsPanel {
            kind: PanelKind::Settings,
            rows,
            scroll: 0.0,
            height,
            hot: None,
            pressed: None,
            focus: Stop::Row(0),
            focus_visible: false,
            footnote_h: FOOTNOTE_H,
            remote_qr: None,
        }
    }

    /// The statistics panel: the same panel with read-only rows and no footnote.
    pub fn statistics(rows: Vec<Row>, height: f32) -> SettingsPanel {
        SettingsPanel {
            kind: PanelKind::Statistics,
            footnote_h: 0.0,
            ..SettingsPanel::new(rows, height)
        }
    }

    /// The information panel of a picture: read-only rows and no footnote. Its rows are all
    /// information, so the keyboard starts on the close button.
    pub fn image_info(rows: Vec<Row>, height: f32) -> SettingsPanel {
        SettingsPanel {
            kind: PanelKind::ImageInfo,
            footnote_h: 0.0,
            focus: Stop::Close,
            ..SettingsPanel::new(rows, height)
        }
    }

    /// The phone remote panel: read-only and action rows with the QR code, no footnote, opening
    /// on the pairing link row (never on the button that turns the remote off).
    pub fn remote(
        rows: Vec<Row>,
        height: f32,
        qr: Option<Box<lanterna_core::cast::http::remote::qr::Matrix>>,
    ) -> SettingsPanel {
        let focus = rows
            .iter()
            .position(|r| r.id == RowId::RemoteAddress)
            .map_or(Stop::Close, Stop::Row);
        SettingsPanel {
            kind: PanelKind::Remote,
            footnote_h: 0.0,
            remote_qr: qr,
            focus,
            ..SettingsPanel::new(rows, height)
        }
    }

    /// Replaces the rows of a read-only panel with new values, keeping the scroll position and
    /// a focus that still exists.
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        self.rows = rows;
        if !self.stops().contains(&self.focus) {
            self.focus = Stop::Close;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// Sets the measured height of the footnote and keeps the scroll position inside the new extent.
    pub fn set_footnote_height(&mut self, height: f32) {
        if !self.kind.has_footnote() {
            return;
        }
        self.footnote_h = height.max(FOOTNOTE_H);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// Rebuilds the rows from the settings after a change. A language row lists an unknown stored
    /// language first, so the position of a choice shifts when the stored list changes: the rows must
    /// follow, or the next choice would be read against the old list.
    pub fn refresh(&mut self, s: &Settings, speech_bytes: u64, models_view: &ModelsView) {
        self.rows = rows_with(s, speech_bytes, models_view);
        // Rows may have come or gone: the focus stays on a stop that exists.
        let stops = self.stops();
        if !stops.contains(&self.focus) {
            self.focus = Stop::Close;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// Top of row `i` in the content, below the title of its group when it opens one.
    pub(crate) fn row_top(&self, i: usize) -> f32 {
        theme::SETTINGS_HEADER_H
            + self.rows[..i]
                .iter()
                .map(|r| r.height() + r.id.heading_height())
                .sum::<f32>()
            + self.rows.get(i).map_or(0.0, |r| r.id.heading_height())
    }

    /// Total height of the rows and the footnote, in dip.
    pub fn content_height(&self) -> f32 {
        match self.kind {
            PanelKind::Settings => {
                self.row_top(self.rows.len()) + FOOTNOTE_GAP + self.footnote_h + FOOTNOTE_BOTTOM
            }
            PanelKind::Statistics | PanelKind::ImageInfo | PanelKind::Remote => {
                self.row_top(self.rows.len()) + FOOTNOTE_BOTTOM
            }
        }
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.height).max(0.0)
    }

    pub fn set_height(&mut self, height: f32) {
        self.height = height;
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll = (self.scroll + delta).clamp(0.0, self.max_scroll());
    }

    pub fn inner_w() -> f32 {
        theme::SETTINGS_W - 2.0 * theme::SETTINGS_PAD
    }

    pub fn close_rect() -> Rect {
        Rect::new(
            theme::SETTINGS_W - theme::SETTINGS_PAD - 36.0,
            18.0,
            36.0,
            36.0,
        )
    }

    /// Rectangle of the control of row `i` (scrolled), panel-local dip.
    pub fn control_rect(&self, i: usize) -> Rect {
        let top = self.row_top(i) - self.scroll;
        if self.rows[i].id == RowId::RemoteQr {
            return Rect::new(theme::SETTINGS_PAD, top + 25.0, Self::inner_w(), QR_HEIGHT);
        }
        match self.rows[i].control {
            Control::Switch { .. } => Rect::new(
                theme::SETTINGS_PAD,
                top,
                Self::inner_w(),
                theme::SETTINGS_SWITCH_ROW_H - 6.0,
            ),
            _ => Rect::new(
                theme::SETTINGS_PAD,
                top + 25.0,
                Self::inner_w(),
                theme::SETTINGS_CONTROL_H,
            ),
        }
    }

    pub fn stepper_arrow_w() -> f32 {
        theme::SETTINGS_CONTROL_H
    }

    /// The button of an action row: the right part of its control.
    pub fn action_button(r: Rect) -> Rect {
        let w = (r.w * 0.38).min(150.0);
        Rect::new(r.right() - w, r.y, w, r.h)
    }

    /// Every clickable part with its rectangle, scrolled; the close button is fixed.
    pub fn parts(&self) -> Vec<(Part, Rect)> {
        let mut out = vec![(Part::Close, Self::close_rect())];
        for (i, row) in self.rows.iter().enumerate() {
            let r = self.control_rect(i);
            match &row.control {
                Control::Switch { .. } => out.push((Part::Toggle(i), r)),
                Control::Info { .. } => {}
                Control::Action { .. } => out.push((Part::Next(i), Self::action_button(r))),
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
                        out.push((
                            Part::Segment(i, j),
                            Rect::new(r.x + w * j as f32, r.y, w, r.h),
                        ));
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
                (0..self.rows.len())
                    .filter(|i| !self.rows[*i].is_info())
                    .map(Stop::Row),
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
        let row = &mut self.rows[i];
        if row.is_info() {
            return Outcome::None;
        }
        if matches!(row.control, Control::Action { .. }) {
            return if row.is_disabled(0) {
                Outcome::None
            } else {
                Outcome::Changed(Change {
                    row: row.id,
                    index: 1,
                })
            };
        }
        let index = index.min(row.option_count() - 1);
        if index == row.selected() || row.is_disabled(index) {
            return Outcome::None;
        }
        match &mut row.control {
            Control::Stepper { selected, .. } | Control::Segmented { selected, .. } => {
                *selected = index
            }
            Control::Switch { on } => *on = index == 1,
            Control::Action { .. } | Control::Info { .. } => {}
        }
        Outcome::Changed(Change { row: row.id, index })
    }

    fn step(&mut self, i: usize, delta: i32, wrap: bool) -> Outcome {
        if matches!(self.rows[i].control, Control::Action { .. }) {
            // Arrow keys only move through the rows; the button is pressed with Enter or Space.
            return if delta > 0 && wrap {
                self.choose(i, 1)
            } else {
                Outcome::None
            };
        }
        let n = self.rows[i].option_count() as i32;
        let at = self.rows[i].selected() as i32;
        let mut next = at;
        // The arrows pass over options that cannot be chosen.
        for _ in 0..n {
            next = if wrap {
                (next + delta).rem_euclid(n)
            } else {
                (next + delta).clamp(0, n - 1)
            };
            if !self.rows[i].is_disabled(next as usize) {
                break;
            }
        }
        self.choose(i, next as usize)
    }

    /// Activates a part with the pointer.
    pub fn click(&mut self, part: Part) -> Outcome {
        self.focus_visible = false;
        match part {
            Part::Close => Outcome::Close,
            Part::Segment(i, j) => {
                self.focus = Stop::Row(i);
                self.choose(i, j)
            }
            Part::Previous(i) => {
                self.focus = Stop::Row(i);
                self.step(i, -1, true)
            }
            Part::Next(i) => {
                self.focus = Stop::Row(i);
                self.step(i, 1, true)
            }
            Part::Toggle(i) => {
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
}
