//! The panel of rows: the settings, and the panels that show facts or buttons the same way (the statistics, the
//! information of a picture, the phone remote). It knows nothing of the player: the app feeds it the rows and applies
//! the [`Change`]s it reports.

use std::rc::Rc;

use super::{BOTTOM_GAP, PanelKey, Scroll, TextOf, WHEEL_STEP};
use super::{clamp_scroll, close_rect, in_viewport, inner_width, scroll_key_offset};
use super::{step_stop, viewport_height};
use crate::cast::http::remote::qr;
use crate::controls::Rect;
use crate::theme::{
    SETTINGS_CONTROL_H, SETTINGS_HEADER_H, SETTINGS_PAD, SETTINGS_ROW_H, SETTINGS_SWITCH_ROW_H,
    SETTINGS_W,
};

mod heights;
mod models;
mod rows;

pub(super) use heights::NoteHeights;
pub use heights::NoteSetting;
pub use models::{ModelFacts, ModelsView, ProcessorCheck, graphics_card, translation_detail};
pub use rows::{SettingsFacts, UpdateCheckStatus, Updates, apply_change, settings_rows};

/// Height of the picture of the QR code.
pub const QR_HEIGHT: f32 = 164.0;
/// Space above and below the footnote, and its least height (two lines).
const FOOTNOTE_GAP: f32 = 4.0;
const FOOTNOTE_H: f32 = 40.0;
/// Least height of a hint or a value.
const NOTE_MIN_H: f32 = 18.0;
/// Space under the last row.
const CONTENT_BOTTOM: f32 = 8.0;
/// Space of the title of a group of settings.
const HEADING_H: f32 = 30.0;

/// The rows the panel can list. An assistive client keeps the number of a row: it stays the same when the order on
/// screen changes, and the number of a row that is gone is not used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowId {
    AudioLanguage = 0,
    SubtitleLanguage = 1,
    SubtitleMode = 2,
    RememberPosition = 3,
    HardwareDecoding = 4,
    WindowSize = 5,
    SeekStep = 6,
    VolumeStep = 7,
    AutoUpdate = 8,
    UiLanguage = 9,
    CastQuality = 10,
    SubtitleSize = 11,
    SubtitleBackground = 12,
    RememberRecent = 13,
    ClearerDialogue = 14,
    SpeechModel = 15,
    SpeechSpace = 16,
    SaveSubtitles = 110,
    SlideshowInterval = 111,
    CastAutoSearch = 112,
    UpdateCheck = 19,
    TranslateAuto = 20,
    TranslationModel = 21,
    GraphicsCard = 22,
    ProcessorCheck = 23,
    AudioPassthrough = 24,
    StatisticsCopy = 25,
    StatisticsSource,
    StatisticsContainer,
    StatisticsVideoCodec,
    StatisticsAudioCodec,
    StatisticsResolution,
    StatisticsFps,
    StatisticsHdr,
    StatisticsDolbyVision,
    StatisticsBitrate,
    StatisticsHwdec,
    StatisticsDecoderDropped,
    StatisticsOutputDropped,
    StatisticsAvSync,
    StatisticsAudioOutput,
    ImageInfoName = 41,
    ImageInfoFormat,
    ImageInfoSize,
    ImageInfoFileSize,
    ImageInfoFrames,
    ImageInfoTaken,
    ImageInfoCamera,
    ImageInfoLens,
    ImageInfoExposure,
    ImageInfoFocal,
    ImageInfoLocation,
    ImageInfoTriangles,
    ImageInfoVertices,
    ImageInfoParts,
    ImageInfoTextures,
    ImageInfoMissingFiles,
    ImageInfoPoints,
    SkipIntro = 100,
    AutoNextEpisode = 101,
    RemoteQr = 102,
    RemoteStop,
    RemoteAddress,
    RemoteCode,
}

impl RowId {
    /// The name of the title of the group this row opens, if it is the first of one.
    pub fn heading(self) -> Option<&'static str> {
        match self {
            Self::RememberPosition => Some("menu_playback"),
            Self::AudioLanguage => Some("menu_audio"),
            Self::SubtitleLanguage => Some("menu_subtitles"),
            Self::UiLanguage => Some("shortcuts_window"),
            _ => None,
        }
    }

    /// Space the group title takes above the row.
    pub fn heading_height(self) -> f32 {
        if self.heading().is_some() {
            HEADING_H
        } else {
            0.0
        }
    }
}

/// What the panel shows: the rows decide the content, the kind the title and the footnote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    Settings,
    Statistics,
    ImageInfo,
    Remote,
}

impl PanelKind {
    /// The name of the title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Settings => "settings_title",
            Self::Statistics => "statistics_title",
            Self::ImageInfo => "image_info",
            Self::Remote => "remote_title",
        }
    }

    /// Whether the rows are followed by the settings footnote.
    pub fn has_footnote(self) -> bool {
        self == Self::Settings
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// Previous/next arrows around the current value (long lists).
    Stepper {
        options: Vec<String>,
        selected: usize,
    },
    /// All choices side by side (short lists).
    Segmented {
        options: Vec<String>,
        selected: usize,
        /// The choices that cannot be made now, by position; empty when all can.
        disabled: Vec<bool>,
        /// The saved choice when it differs from the one shown (a saved model the hardware cannot run shows as
        /// Automatic). Choosing the shown option then still counts as a change, so the user can replace the saved
        /// value.
        stored: Option<usize>,
    },
    Switch {
        on: bool,
    },
    /// A value with a button next to it that does something instead of choosing. A button that is not `enabled` is
    /// greyed and takes no click.
    Action {
        value: String,
        button: &'static str,
        enabled: bool,
    },
    /// A value that only informs: the keyboard skips the row.
    Info {
        value: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: RowId,
    pub label: &'static str,
    pub hint: Option<&'static str>,
    /// Text that depends on the moment (what the hardware allows, the connected phones), one or more lines. It takes
    /// the place of the hint.
    pub detail: Option<String>,
    pub control: Control,
}

impl Row {
    pub fn new(id: RowId, label: &'static str, control: Control) -> Row {
        Row {
            id,
            label,
            hint: None,
            detail: None,
            control,
        }
    }

    /// A read-only row: a label with its value under it.
    pub fn info(id: RowId, label: &'static str, value: String) -> Row {
        Row::new(id, label, Control::Info { value })
    }

    /// The detail when there is one, else the hint.
    pub fn hint_text(&self) -> Option<&str> {
        self.detail
            .as_deref()
            .or(self.hint)
            .filter(|t| !t.is_empty())
    }

    pub fn is_info(&self) -> bool {
        matches!(self.control, Control::Info { .. })
    }

    /// True when option `index` cannot be chosen now, or the button of an action row pressed.
    pub fn is_disabled(&self, index: usize) -> bool {
        match &self.control {
            Control::Segmented { disabled, .. } => disabled.get(index).copied().unwrap_or(false),
            Control::Action { enabled, .. } => !enabled,
            _ => false,
        }
    }

    pub fn option_count(&self) -> usize {
        match &self.control {
            Control::Stepper { options, .. } | Control::Segmented { options, .. } => options.len(),
            Control::Switch { .. } | Control::Action { .. } => 2,
            Control::Info { .. } => 0,
        }
    }

    pub fn selected(&self) -> usize {
        match &self.control {
            Control::Stepper { selected, .. } | Control::Segmented { selected, .. } => *selected,
            Control::Switch { on } => usize::from(*on),
            Control::Action { .. } | Control::Info { .. } => 0,
        }
    }

    /// The value of the row in words.
    pub fn selected_label(&self, text: crate::input::Texts) -> String {
        match &self.control {
            Control::Stepper { options, selected }
            | Control::Segmented {
                options, selected, ..
            } => options.get(*selected).cloned().unwrap_or_default(),
            Control::Switch { on } => super::text::yes_no(text, *on).to_owned(),
            Control::Action { value, .. } | Control::Info { value } => value.clone(),
        }
    }
}

/// A clickable part of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Close,
    /// Choice `.1` of the segmented row `.0`.
    Segment(usize, usize),
    Previous(usize),
    /// The next arrow of a stepper, or the button of an action row.
    Next(usize),
    Toggle(usize),
}

impl Part {
    /// The row of the part.
    fn row(self) -> Option<usize> {
        match self {
            Part::Close => None,
            Part::Segment(i, _) | Part::Previous(i) | Part::Next(i) | Part::Toggle(i) => Some(i),
        }
    }
}

/// A stop of the keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Close,
    Row(usize),
}

/// A value the user changed: `index` is the selected option (0 or 1 for switches).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub row: RowId,
    pub index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    None,
    Changed(Change),
    Close,
}

/// The height a text takes in the small font of the hints when it wraps to a width.
pub type NoteHeight = dyn Fn(&str, f32) -> f32;

/// What the app gives the panel to lay its texts out.
#[derive(Clone)]
pub struct PanelTexts {
    pub text: TextOf,
    pub note_height: Rc<NoteHeight>,
    /// The language and the scale the texts are measured in now.
    pub setting: Rc<dyn Fn() -> NoteSetting>,
}

/// Heights that depend on the texts of a row.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct RowSize {
    hint: f32,
    /// The value of an info row.
    value: f32,
    row: f32,
}

pub struct SettingsPanel {
    pub kind: PanelKind,
    /// The QR code the remote panel draws in its first row.
    pub remote_qr: Option<Box<qr::Matrix>>,
    texts: PanelTexts,
    heights: NoteHeights,
    rows: Vec<Row>,
    /// Measured when the rows come, so that a hit test or a repaint never needs the fonts.
    sizes: Vec<RowSize>,
    /// It depends on the language, so it is measured with the rows.
    footnote_h: f32,
    /// Scroll offset of the rows.
    pub scroll: f32,
    pub height: f32,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    pub focus: Stop,
    /// The focus ring only shows once the keyboard has been used.
    pub focus_visible: bool,
}

impl SettingsPanel {
    /// The keyboard starts on the first row that has a control, in the remote panel on the link: never on the button
    /// that turns the remote off.
    pub fn new(kind: PanelKind, rows: Vec<Row>, height: f32, texts: PanelTexts) -> SettingsPanel {
        let focus = rows
            .iter()
            .position(|r| match kind {
                PanelKind::Remote => r.id == RowId::RemoteAddress,
                _ => !r.is_info(),
            })
            .map_or(Stop::Close, Stop::Row);
        let mut panel = SettingsPanel {
            kind,
            remote_qr: None,
            texts,
            heights: NoteHeights::default(),
            rows: Vec::new(),
            sizes: Vec::new(),
            footnote_h: 0.0,
            scroll: 0.0,
            height,
            hot: None,
            pressed: None,
            focus,
            focus_visible: false,
        };
        panel.install(rows);
        panel
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    fn install(&mut self, rows: Vec<Row>) {
        // Never less than a line, and a little room before what follows.
        let (width, setting) = (inner_width(), (self.texts.setting)());
        let note_height = &self.texts.note_height;
        let heights = &mut self.heights;
        let mut measure = |text: &str| {
            let height = heights.get(text, width, setting, || note_height(text, width));
            (height + 2.0).max(NOTE_MIN_H)
        };
        self.sizes = rows
            .iter()
            .map(|row| {
                let hint = row.hint_text().map_or(0.0, &mut measure);
                let value = match &row.control {
                    _ if row.id == RowId::RemoteQr => QR_HEIGHT,
                    Control::Info { value } if !value.is_empty() => measure(value),
                    _ => 0.0,
                };
                let row = match &row.control {
                    Control::Switch { .. } if hint > 0.0 => {
                        SETTINGS_SWITCH_ROW_H.max(34.0 + hint + 12.0)
                    }
                    Control::Switch { .. } => SETTINGS_SWITCH_ROW_H,
                    Control::Info { .. } => 24.0 + value + hint + 14.0,
                    _ => SETTINGS_ROW_H + hint,
                };
                RowSize { hint, value, row }
            })
            .collect();
        self.footnote_h = if self.kind.has_footnote() {
            measure((self.texts.text)("settings_footnote")).max(FOOTNOTE_H)
        } else {
            0.0
        };
        self.rows = rows;
    }

    /// Replaces the rows after a change of the settings, the hardware, the language or a reading. The scroll stays and
    /// the keyboard focus stays on the same [`RowId`], or goes to the nearest stop when that row is gone.
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        // A hover or a held press stays on the same control when its row is still there, even if the rebuild moved
        // it; otherwise it is dropped.
        self.hot = self.hot.and_then(|part| self.remap_part(part, &rows));
        self.pressed = self.pressed.and_then(|part| self.remap_part(part, &rows));
        let focused = match self.focus {
            Stop::Close => None,
            Stop::Row(i) => Some((i, self.rows.get(i).map(|r| r.id))),
        };
        self.install(rows);
        if let Some((old, id)) = focused {
            self.focus = self
                .rows
                .iter()
                .enumerate()
                .filter(|(_, row)| !row.is_info())
                .min_by_key(|(i, row)| (Some(row.id) != id, i.abs_diff(old)))
                .map_or(Stop::Close, |(i, _)| Stop::Row(i));
        }
        self.scroll_by(0.0);
    }

    /// `part` of the current rows, named by the same row in `new_rows`; `None` when that row is gone or no longer has
    /// such a part.
    fn remap_part(&self, part: Part, new_rows: &[Row]) -> Option<Part> {
        let Some(old) = part.row() else {
            return Some(part);
        };
        let id = self.rows.get(old)?.id;
        let new = new_rows.iter().position(|r| r.id == id)?;
        let row = new_rows.get(new)?;
        match (part, &row.control) {
            (Part::Segment(_, j), Control::Segmented { options, .. }) => {
                (j < options.len() && !row.is_disabled(j)).then_some(Part::Segment(new, j))
            }
            (Part::Previous(_), Control::Stepper { .. }) => Some(Part::Previous(new)),
            (Part::Next(_), Control::Stepper { .. } | Control::Action { .. }) => {
                (!row.is_disabled(0)).then_some(Part::Next(new))
            }
            (Part::Toggle(_), Control::Switch { .. }) => Some(Part::Toggle(new)),
            _ => None,
        }
    }

    fn size(&self, i: usize) -> RowSize {
        self.sizes.get(i).copied().unwrap_or_default()
    }

    /// Height of row `i`, without the title of its group.
    pub fn row_height(&self, i: usize) -> f32 {
        self.size(i).row
    }

    /// Top of row `i` in the content, below the title of its group when it opens one.
    pub fn row_top(&self, i: usize) -> f32 {
        let above: f32 = self
            .rows
            .iter()
            .zip(&self.sizes)
            .take(i)
            .map(|(r, size)| size.row + r.id.heading_height())
            .sum();
        SETTINGS_HEADER_H + above + self.rows.get(i).map_or(0.0, |r| r.id.heading_height())
    }

    /// Total height of the rows and the footnote.
    pub fn content_height(&self) -> f32 {
        let gap = if self.kind.has_footnote() {
            FOOTNOTE_GAP + self.footnote_h + CONTENT_BOTTOM
        } else {
            FOOTNOTE_GAP + CONTENT_BOTTOM
        };
        self.row_top(self.rows.len()) + gap
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.height).max(0.0)
    }

    pub fn set_height(&mut self, height: f32) {
        self.height = height;
        self.scroll_by(0.0);
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll = clamp_scroll(self.scroll, delta, self.max_scroll());
    }

    /// Page Up, Page Down, Home and End: a page is the visible rows, a line one wheel notch.
    pub fn scroll_key(&mut self, key: Scroll) {
        let view = viewport_height(self.height);
        self.scroll = scroll_key_offset(self.scroll, key, view, self.max_scroll(), WHEEL_STEP);
    }

    pub fn close_rect() -> Rect {
        close_rect(SETTINGS_W)
    }

    /// Rectangle of the title of the group row `i` opens (scrolled).
    pub fn heading_rect(&self, i: usize) -> Rect {
        let top = self.row_top(i) - self.scroll;
        Rect::new(
            SETTINGS_PAD,
            top - HEADING_H,
            inner_width(),
            HEADING_H - 4.0,
        )
    }

    /// Rectangle of the control of row `i` (scrolled), or of the value of an info row.
    pub fn control_rect(&self, i: usize) -> Rect {
        let (top, size) = (self.row_top(i) - self.scroll, self.size(i));
        let (y, h) = match self.rows.get(i).map(|r| &r.control) {
            Some(Control::Switch { .. }) => (0.0, size.row - 6.0),
            Some(Control::Info { .. }) => (22.0, size.value),
            _ => (25.0 + size.hint, SETTINGS_CONTROL_H),
        };
        Rect::new(SETTINGS_PAD, top + y, inner_width(), h)
    }

    /// Rectangle of the label of row `i` (scrolled).
    pub fn label_rect(&self, i: usize) -> Rect {
        let top = self.row_top(i) - self.scroll;
        match self.rows.get(i).map(|r| &r.control) {
            Some(Control::Switch { .. }) => {
                Rect::new(SETTINGS_PAD, top + 8.0, inner_width() - 64.0, 22.0)
            }
            _ => Rect::new(SETTINGS_PAD, top, inner_width(), 21.0),
        }
    }

    /// Rectangle of the wrapped hint of row `i` (scrolled): under the label, in an info row under the value.
    pub fn hint_rect(&self, i: usize) -> Rect {
        let y = match self.rows.get(i).map(|r| &r.control) {
            Some(Control::Switch { .. }) => self.label_rect(i).bottom() + 4.0,
            Some(Control::Info { .. }) => self.control_rect(i).bottom() + 2.0,
            _ => self.label_rect(i).bottom(),
        };
        Rect::new(SETTINGS_PAD, y, inner_width(), self.size(i).hint)
    }

    /// The middle of the switch of row `i`: beside the label when a hint follows it, else in the middle of the row.
    pub fn switch_center(&self, i: usize) -> f32 {
        let r = if self.size(i).hint > 0.0 {
            self.label_rect(i)
        } else {
            self.control_rect(i)
        };
        r.center().1
    }

    /// Rectangle of the footnote (scrolled).
    pub fn footnote_rect(&self) -> Rect {
        let top = self.row_top(self.rows.len()) - self.scroll + FOOTNOTE_GAP;
        Rect::new(SETTINGS_PAD, top, inner_width(), self.footnote_h)
    }

    /// True when row `i` shows at least partly.
    pub fn is_row_visible(&self, i: usize) -> bool {
        let top = self.row_top(i) - self.scroll;
        top < self.height && top + self.row_height(i) > SETTINGS_HEADER_H
    }

    /// Rectangle of segment `j` of segmented row `i`, also of one that cannot be chosen.
    pub fn segment_rect(&self, i: usize, j: usize) -> Option<Rect> {
        let row = self.rows.get(i)?;
        let Control::Segmented { options, .. } = &row.control else {
            return None;
        };
        let r = self.control_rect(i);
        let w = r.w / options.len().max(1) as f32;
        (j < options.len()).then(|| Rect::new(r.x + w * j as f32, r.y, w, r.h))
    }

    /// The button of an action row: the right part of its control `r`.
    pub fn action_button(r: Rect) -> Rect {
        let w = (r.w * 0.38).min(150.0);
        Rect::new(r.right() - w, r.y, w, r.h)
    }

    /// Every part that takes a click with its rectangle, scrolled; the close button is fixed.
    pub fn parts(&self) -> Vec<(Part, Rect)> {
        let mut out = vec![(Part::Close, Self::close_rect())];
        for (i, row) in self.rows.iter().enumerate() {
            let r = self.control_rect(i);
            match &row.control {
                Control::Switch { .. } => out.push((Part::Toggle(i), r)),
                Control::Action { enabled, .. } if *enabled => {
                    out.push((Part::Next(i), Self::action_button(r)));
                }
                Control::Action { .. } | Control::Info { .. } => {}
                Control::Stepper { .. } => {
                    let arrow = SETTINGS_CONTROL_H;
                    out.push((Part::Previous(i), Rect::new(r.x, r.y, arrow, r.h)));
                    out.push((Part::Next(i), Rect::new(r.x + arrow, r.y, r.w - arrow, r.h)));
                }
                Control::Segmented { options, .. } => out.extend(
                    (0..options.len())
                        .filter(|&j| !row.is_disabled(j))
                        .filter_map(|j| Some((Part::Segment(i, j), self.segment_rect(i, j)?))),
                ),
            }
        }
        out
    }

    /// The part under a point. Rows scrolled under the header are not clickable there.
    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        let in_rows = in_viewport(y, self.height);
        self.parts()
            .into_iter()
            .find(|(p, r)| r.contains(x, y) && (*p == Part::Close || in_rows))
            .map(|(p, _)| p)
    }

    pub fn stops(&self) -> Vec<Stop> {
        let rows = self.rows.iter().enumerate();
        std::iter::once(Stop::Close)
            .chain(
                rows.filter(|(_, r)| !r.is_info())
                    .map(|(i, _)| Stop::Row(i)),
            )
            .collect()
    }

    fn scroll_to_focus(&mut self) {
        if let Stop::Row(i) = self.focus {
            let (top, bottom) = (self.row_top(i), self.row_top(i) + self.row_height(i));
            if top - self.scroll < SETTINGS_HEADER_H {
                self.scroll = top - SETTINGS_HEADER_H;
            } else if bottom - self.scroll > self.height - BOTTOM_GAP {
                self.scroll = bottom - self.height + BOTTOM_GAP;
            }
            self.scroll_by(0.0);
        }
    }

    fn move_focus(&mut self, delta: i32) {
        if let Some(stop) = step_stop(&self.stops(), self.focus, delta) {
            self.focus = stop;
        }
        self.focus_visible = true;
        self.scroll_to_focus();
    }

    /// Selects option `index` of row `i` (clamped), or presses its button; reports a change when the value differs.
    pub fn choose(&mut self, i: usize, index: usize) -> Outcome {
        let Some(row) = self.rows.get_mut(i) else {
            return Outcome::None;
        };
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
        let Some(last) = row.option_count().checked_sub(1) else {
            return Outcome::None;
        };
        let index = index.min(last);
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

    /// The next option in the direction of `delta` that can be chosen; round the ends only when `wrap`.
    fn step(&mut self, i: usize, delta: i32, wrap: bool) -> Outcome {
        let Some(row) = self.rows.get(i) else {
            return Outcome::None;
        };
        if matches!(row.control, Control::Action { .. }) {
            // Arrow keys only move through the rows; the button is pressed with Enter or Space.
            return if delta > 0 && wrap {
                self.choose(i, 1)
            } else {
                Outcome::None
            };
        }
        let n = row.option_count() as i32;
        let mut next = row.selected() as i32;
        for _ in 0..n {
            next += delta;
            if wrap {
                next = next.rem_euclid(n);
            } else if !(0..n).contains(&next) {
                break;
            }
            if !row.is_disabled(next as usize) {
                return self.choose(i, next as usize);
            }
        }
        Outcome::None
    }

    /// Activates a part with the pointer. A part that cannot be used now does nothing.
    pub fn click(&mut self, part: Part) -> Outcome {
        let Some(i) = part.row() else {
            self.focus_visible = false;
            return Outcome::Close;
        };
        let usable = self.rows.get(i).is_some_and(|row| match part {
            Part::Segment(_, j) => !row.is_disabled(j),
            _ => !row.is_info(),
        });
        if !usable {
            return Outcome::None;
        }
        self.focus_visible = false;
        self.focus = Stop::Row(i);
        match part {
            Part::Segment(_, j) => self.choose(i, j),
            Part::Previous(_) => self.step(i, -1, true),
            _ => self.step(i, 1, true),
        }
    }

    /// Handles a key: up, down and Tab walk through the rows, left and right change the value.
    pub fn key(&mut self, key: PanelKey) -> Outcome {
        match key {
            PanelKey::Tab { backwards: true } | PanelKey::Up => self.move_focus(-1),
            PanelKey::Tab { .. } | PanelKey::Down => self.move_focus(1),
            PanelKey::Left | PanelKey::Right => {
                self.focus_visible = true;
                if let Stop::Row(i) = self.focus {
                    let wrap = self
                        .rows
                        .get(i)
                        .is_some_and(|r| matches!(r.control, Control::Stepper { .. }));
                    return self.step(i, if key == PanelKey::Left { -1 } else { 1 }, wrap);
                }
            }
            PanelKey::Activate => {
                self.focus_visible = true;
                return match self.focus {
                    Stop::Close => Outcome::Close,
                    Stop::Row(i) => self.step(i, 1, true),
                };
            }
        }
        Outcome::None
    }
}

#[cfg(test)]
mod tests;
