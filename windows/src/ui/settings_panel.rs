//! The settings panel: model, layout, hit testing, keyboard handling and drawing of the overlay
//! on the right edge of the window. It knows nothing about windows or the player: the application
//! feeds it the current values and applies the [`Change`]s it reports.

use lanterna_core::{Settings, SubtitleMode};

use super::gfx::{Align, Canvas};
use super::widgets::glyph;
use crate::strings;
use crate::theme;
use crate::util::Rect;

/// The settings the panel edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowId {
    AudioLanguage,
    SubtitleLanguage,
    SubtitleMode,
    RememberPosition,
    HardwareDecoding,
    SeekStep,
    VolumeStep,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// Previous/next arrows around the current value (long lists).
    Stepper { options: Vec<String>, selected: usize },
    /// All choices side by side (short lists).
    Segmented { options: Vec<String>, selected: usize },
    Switch { on: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: RowId,
    pub label: &'static str,
    pub hint: Option<&'static str>,
    pub control: Control,
}

impl Row {
    pub fn option_count(&self) -> usize {
        match &self.control {
            Control::Stepper { options, .. } | Control::Segmented { options, .. } => options.len(),
            Control::Switch { .. } => 2,
        }
    }

    pub fn selected(&self) -> usize {
        match &self.control {
            Control::Stepper { selected, .. } | Control::Segmented { selected, .. } => *selected,
            Control::Switch { on } => usize::from(*on),
        }
    }

    pub fn selected_label(&self) -> String {
        match &self.control {
            Control::Stepper { options, selected } | Control::Segmented { options, selected } => options.get(*selected).cloned().unwrap_or_default(),
            Control::Switch { on } => if *on { "S\u{ec}" } else { "No" }.to_string(),
        }
    }

    fn height(&self) -> f32 {
        if matches!(self.control, Control::Switch { .. }) { theme::SETTINGS_SWITCH_ROW_H } else { theme::SETTINGS_ROW_H }
    }
}

/// A clickable part of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Close,
    /// Choice `.1` of the segmented row `.0`.
    Segment(usize, usize),
    Previous(usize),
    Next(usize),
    Toggle(usize),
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

/// Keys the panel reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKey {
    Left,
    Right,
    Up,
    Down,
    Tab { backwards: bool },
    Activate,
}

// ---------------------------------------------------------------------------- value tables

/// Languages offered for the audio and subtitle preferences (ISO 639-1 code, Italian name).
pub const LANGUAGES: [(&str, &str); 10] = [
    ("it", "Italiano"),
    ("en", "Inglese"),
    ("fr", "Francese"),
    ("de", "Tedesco"),
    ("es", "Spagnolo"),
    ("pt", "Portoghese"),
    ("ja", "Giapponese"),
    ("ko", "Coreano"),
    ("zh", "Cinese"),
    ("ru", "Russo"),
];
pub const SEEK_STEPS: [u32; 2] = [5, 10];
pub const VOLUME_STEPS: [u32; 3] = [2, 5, 10];
const MODES: [SubtitleMode; 3] = [SubtitleMode::Auto, SubtitleMode::Always, SubtitleMode::Off];

/// Choices of a language row (the languages, then "Nessuna") and the one matching `current`
/// (the first preferred language). An unknown current language is listed first.
pub fn language_options(current: Option<&str>) -> (Vec<String>, usize) {
    let mut options: Vec<String> = LANGUAGES.iter().map(|(_, n)| (*n).to_string()).collect();
    options.push(strings::NO_LANGUAGE.to_string());
    let Some(code) = current.map(str::to_ascii_lowercase).filter(|c| !c.is_empty()) else {
        return (options, LANGUAGES.len());
    };
    if let Some(i) = LANGUAGES.iter().position(|(c, _)| *c == code) {
        return (options, i);
    }
    options.insert(0, strings::language_name(&code).map_or_else(|| code.to_uppercase(), str::to_string));
    (options, 0)
}

/// Preferred-language list after choosing option `index` of a row built by [`language_options`]
/// for `list`: the choice goes first, the other entries stay as fall-backs.
pub fn language_choice(list: &[String], index: usize) -> Vec<String> {
    let first = list.first().map(String::as_str);
    let unknown_first = first.is_some_and(|c| !LANGUAGES.iter().any(|(l, _)| *l == c));
    let offset = usize::from(unknown_first);
    let mut out: Vec<String> = Vec::new();
    if index >= offset && index - offset < LANGUAGES.len() {
        out.push(LANGUAGES[index - offset].0.to_string());
    } else if index < offset {
        out.extend(first.map(str::to_string));
    }
    for l in list {
        if !out.contains(l) && out.len() < 3 && index != offset + LANGUAGES.len() {
            out.push(l.clone());
        }
    }
    out
}

/// The rows for the current settings.
pub fn rows_for(s: &Settings) -> Vec<Row> {
    let (audio, audio_i) = language_options(s.audio_languages.first().map(String::as_str));
    let (subs, subs_i) = language_options(s.subtitle_languages.first().map(String::as_str));
    let segmented = |options: Vec<String>, selected: usize| Control::Segmented { options, selected };
    vec![
        Row { id: RowId::AudioLanguage, label: strings::SETTING_AUDIO_LANGUAGE, hint: None, control: Control::Stepper { options: audio, selected: audio_i } },
        Row { id: RowId::SubtitleLanguage, label: strings::SETTING_SUBTITLE_LANGUAGE, hint: None, control: Control::Stepper { options: subs, selected: subs_i } },
        Row {
            id: RowId::SubtitleMode,
            label: strings::SETTING_SUBTITLE_MODE,
            hint: None,
            control: segmented(
                vec![strings::MODE_AUTO.into(), strings::MODE_ALWAYS.into(), strings::MODE_NEVER.into()],
                MODES.iter().position(|m| *m == s.subtitle_mode).unwrap_or(0),
            ),
        },
        Row { id: RowId::RememberPosition, label: strings::SETTING_REMEMBER, hint: Some(strings::SETTING_REMEMBER_HINT), control: Control::Switch { on: s.remember_position } },
        Row { id: RowId::HardwareDecoding, label: strings::SETTING_HWDEC, hint: Some(strings::SETTING_HWDEC_HINT), control: Control::Switch { on: s.hardware_decoding } },
        Row {
            id: RowId::SeekStep,
            label: strings::SETTING_SEEK_STEP,
            hint: None,
            control: segmented(
                SEEK_STEPS.iter().map(|v| format!("{v} s")).collect(),
                SEEK_STEPS.iter().position(|v| *v == s.seek_step_secs).unwrap_or(0),
            ),
        },
        Row {
            id: RowId::VolumeStep,
            label: strings::SETTING_VOLUME_STEP,
            hint: None,
            control: segmented(
                VOLUME_STEPS.iter().map(|v| format!("{v} %")).collect(),
                VOLUME_STEPS.iter().position(|v| *v == s.volume_step).unwrap_or(1),
            ),
        },
    ]
}

/// Writes a change into the settings. Returns false when nothing changed.
pub fn apply_change(s: &mut Settings, c: Change) -> bool {
    let before = s.clone();
    match c.row {
        RowId::AudioLanguage => s.audio_languages = language_choice(&s.audio_languages, c.index),
        RowId::SubtitleLanguage => s.subtitle_languages = language_choice(&s.subtitle_languages, c.index),
        RowId::SubtitleMode => s.subtitle_mode = MODES.get(c.index).copied().unwrap_or_default(),
        RowId::RememberPosition => s.remember_position = c.index == 1,
        RowId::HardwareDecoding => s.hardware_decoding = c.index == 1,
        RowId::SeekStep => s.seek_step_secs = SEEK_STEPS.get(c.index).copied().unwrap_or(5),
        RowId::VolumeStep => s.volume_step = VOLUME_STEPS.get(c.index).copied().unwrap_or(5),
    }
    *s != before
}

// ---------------------------------------------------------------------------- the panel

pub struct SettingsPanel {
    pub rows: Vec<Row>,
    /// Scroll offset of the rows in dip.
    pub scroll: f32,
    /// Height of the visible panel in dip (the client height).
    pub height: f32,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    pub focus: Stop,
    /// The focus ring only shows once the keyboard has been used.
    pub focus_visible: bool,
}

impl SettingsPanel {
    pub fn new(rows: Vec<Row>, height: f32) -> SettingsPanel {
        SettingsPanel { rows, scroll: 0.0, height, hot: None, pressed: None, focus: Stop::Row(0), focus_visible: false }
    }

    fn row_top(&self, i: usize) -> f32 {
        theme::SETTINGS_HEADER_H + self.rows[..i].iter().map(Row::height).sum::<f32>()
    }

    /// Total height of the rows and the footnote, in dip.
    pub fn content_height(&self) -> f32 {
        self.row_top(self.rows.len()) + 64.0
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

    fn inner_w() -> f32 {
        theme::SETTINGS_W - 2.0 * theme::SETTINGS_PAD
    }

    pub fn close_rect() -> Rect {
        Rect::new(theme::SETTINGS_W - theme::SETTINGS_PAD - 36.0, 16.0, 36.0, 36.0)
    }

    /// Rectangle of the control of row `i` (scrolled), panel-local dip.
    pub fn control_rect(&self, i: usize) -> Rect {
        let top = self.row_top(i) - self.scroll;
        match self.rows[i].control {
            Control::Switch { .. } => Rect::new(theme::SETTINGS_PAD, top, Self::inner_w(), theme::SETTINGS_SWITCH_ROW_H - 6.0),
            _ => Rect::new(theme::SETTINGS_PAD, top + 22.0, Self::inner_w(), theme::SETTINGS_CONTROL_H),
        }
    }

    fn stepper_arrow_w() -> f32 {
        36.0
    }

    /// Every clickable part with its rectangle, scrolled; the close button is fixed.
    pub fn parts(&self) -> Vec<(Part, Rect)> {
        let mut out = vec![(Part::Close, Self::close_rect())];
        for (i, row) in self.rows.iter().enumerate() {
            let r = self.control_rect(i);
            match &row.control {
                Control::Switch { .. } => out.push((Part::Toggle(i), r)),
                Control::Stepper { .. } => {
                    out.push((Part::Previous(i), Rect::new(r.x, r.y, Self::stepper_arrow_w(), r.h)));
                    out.push((Part::Next(i), Rect::new(r.x + Self::stepper_arrow_w(), r.y, r.w - Self::stepper_arrow_w(), r.h)));
                }
                Control::Segmented { options, .. } => {
                    let w = r.w / options.len().max(1) as f32;
                    for j in 0..options.len() {
                        out.push((Part::Segment(i, j), Rect::new(r.x + w * j as f32, r.y, w, r.h)));
                    }
                }
            }
        }
        out
    }

    /// The part under a panel-local point. Rows scrolled under the header are not clickable there.
    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        let parts = self.parts();
        parts.iter().find(|(p, r)| r.contains(x, y) && (*p == Part::Close || y >= theme::SETTINGS_HEADER_H)).map(|(p, _)| *p)
    }

    pub fn stops(&self) -> Vec<Stop> {
        std::iter::once(Stop::Close).chain((0..self.rows.len()).map(Stop::Row)).collect()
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
        let index = index.min(row.option_count() - 1);
        if index == row.selected() {
            return Outcome::None;
        }
        match &mut row.control {
            Control::Stepper { selected, .. } | Control::Segmented { selected, .. } => *selected = index,
            Control::Switch { on } => *on = index == 1,
        }
        Outcome::Changed(Change { row: row.id, index })
    }

    fn step(&mut self, i: usize, delta: i32, wrap: bool) -> Outcome {
        let n = self.rows[i].option_count() as i32;
        let at = self.rows[i].selected() as i32;
        let next = if wrap { (at + delta).rem_euclid(n) } else { (at + delta).clamp(0, n - 1) };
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

    // ------------------------------------------------------------------ drawing

    pub fn draw(&self, c: &Canvas) {
        let w = theme::SETTINGS_W;
        c.fill_rrect(Rect::new(0.0, 0.0, w, self.height), 0.0, theme::SETTINGS_BG);
        c.fill_rrect(Rect::new(0.0, 0.0, c.hairline(), self.height), 0.0, theme::BAR_BORDER);

        // Rows scroll underneath the header.
        c.push_clip(Rect::new(0.0, theme::SETTINGS_HEADER_H, w, (self.height - theme::SETTINGS_HEADER_H).max(0.0)));
        for (i, row) in self.rows.iter().enumerate() {
            self.draw_row(c, i, row);
        }
        let foot_top = self.row_top(self.rows.len()) - self.scroll;
        c.text(strings::SETTINGS_FOOTNOTE, Rect::new(theme::SETTINGS_PAD, foot_top + 8.0, Self::inner_w(), 40.0), &c.fonts.note_wrap, theme::TEXT_DIM);
        c.pop_clip();

        // Header on top of the scrolled rows.
        c.fill_rrect(Rect::new(c.hairline(), 0.0, w, theme::SETTINGS_HEADER_H), 0.0, theme::SETTINGS_BG);
        c.text(strings::SETTINGS_TITLE, Rect::new(theme::SETTINGS_PAD, 16.0, 220.0, 36.0), &c.fonts.title, theme::TEXT);
        let close = Self::close_rect();
        if self.pressed == Some(Part::Close) {
            c.fill_rrect(close, 8.0, theme::PRESSED_BG);
        } else if self.hot == Some(Part::Close) {
            c.fill_rrect(close, 8.0, theme::HOVER_BG);
        }
        c.icon(glyph::CLOSE, close, theme::ICON_SIZE, theme::ICON);
        if self.focus_visible && self.focus == Stop::Close {
            c.stroke_rrect(close.inflate(1.0, 1.0), 9.0, 2.0, theme::FOCUS_RING);
        }
    }

    fn highlight(&self, part: Part) -> Option<crate::theme::Color> {
        if self.pressed == Some(part) {
            Some(theme::PRESSED_BG)
        } else if self.hot == Some(part) {
            Some(theme::HOVER_BG)
        } else {
            None
        }
    }

    fn draw_row(&self, c: &Canvas, i: usize, row: &Row) {
        let r = self.control_rect(i);
        let top = self.row_top(i) - self.scroll;
        let focused = self.focus_visible && self.focus == Stop::Row(i);
        match &row.control {
            Control::Switch { on } => {
                c.text(row.label, Rect::new(r.x, top + 6.0, r.w - 64.0, 22.0), &c.fonts.body, theme::TEXT);
                if let Some(h) = row.hint {
                    c.text(h, Rect::new(r.x, top + 28.0, r.w - 64.0, 20.0), &c.fonts.note, theme::TEXT_DIM);
                }
                if let Some(bg) = self.highlight(Part::Toggle(i)) {
                    c.fill_rrect(r.inflate(8.0, 0.0), 8.0, bg.faded(0.5));
                }
                let pill = Rect::new(r.right() - theme::SWITCH_W, top + (r.h - theme::SWITCH_H) / 2.0, theme::SWITCH_W, theme::SWITCH_H);
                c.fill_rrect(pill, pill.h / 2.0, if *on { theme::WARM } else { theme::SLIDER_BUFFERED });
                let knob = pill.h - 6.0;
                let kx = if *on { pill.right() - 3.0 - knob } else { pill.x + 3.0 };
                c.fill_rrect(Rect::new(kx, pill.y + 3.0, knob, knob), knob / 2.0, if *on { theme::Color::black(0.85) } else { theme::Color::white(0.95) });
                if focused {
                    c.stroke_rrect(r.inflate(8.0, 0.0), 10.0, 2.0, theme::FOCUS_RING);
                }
            }
            Control::Stepper { options, selected } => {
                c.text(row.label, Rect::new(r.x, top + 2.0, r.w, 18.0), &c.fonts.note, theme::TEXT_DIM);
                c.fill_rrect(r, 8.0, theme::BUTTON_BG);
                c.stroke_rrect(r, 8.0, c.hairline(), theme::BUTTON_BORDER);
                let left = Rect::new(r.x, r.y, Self::stepper_arrow_w(), r.h);
                let right = Rect::new(r.right() - Self::stepper_arrow_w(), r.y, Self::stepper_arrow_w(), r.h);
                if let Some(bg) = self.highlight(Part::Previous(i)) {
                    c.fill_rrect(left, 8.0, bg);
                }
                if let Some(bg) = self.highlight(Part::Next(i)) {
                    c.fill_rrect(right, 8.0, bg);
                }
                c.icon(glyph::CHEVRON_LEFT, left, 12.0, theme::ICON);
                c.icon(glyph::CHEVRON_RIGHT, right, 12.0, theme::ICON);
                let value = options.get(*selected).map_or("", String::as_str);
                c.label(value, Rect::new(r.x + 36.0, r.y, r.w - 72.0, r.h), Align::Center, theme::TEXT);
                if focused {
                    c.stroke_rrect(r.inflate(2.0, 2.0), 10.0, 2.0, theme::FOCUS_RING);
                }
            }
            Control::Segmented { options, selected } => {
                c.text(row.label, Rect::new(r.x, top + 2.0, r.w, 18.0), &c.fonts.note, theme::TEXT_DIM);
                c.fill_rrect(r, 8.0, theme::BUTTON_BG);
                c.stroke_rrect(r, 8.0, c.hairline(), theme::BUTTON_BORDER);
                let w = r.w / options.len().max(1) as f32;
                for (j, label) in options.iter().enumerate() {
                    let seg = Rect::new(r.x + w * j as f32, r.y, w, r.h);
                    if j == *selected {
                        c.fill_rrect(seg.inflate(-3.0, -3.0), 6.0, theme::SELECTED_BG);
                    } else if let Some(bg) = self.highlight(Part::Segment(i, j)) {
                        c.fill_rrect(seg.inflate(-3.0, -3.0), 6.0, bg);
                    }
                    c.label(label, seg, Align::Center, if j == *selected { theme::TEXT } else { theme::TEXT_DIM });
                }
                if focused {
                    c.stroke_rrect(r.inflate(2.0, 2.0), 10.0, 2.0, theme::FOCUS_RING);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> SettingsPanel {
        let s = Settings { audio_languages: vec!["it".into()], subtitle_languages: vec!["it".into()], ..Settings::default() };
        SettingsPanel::new(rows_for(&s), 700.0)
    }

    #[test]
    fn rows_reflect_the_settings() {
        let s = Settings {
            audio_languages: vec!["fr".into(), "en".into()],
            subtitle_languages: vec![],
            subtitle_mode: SubtitleMode::Always,
            remember_position: false,
            hardware_decoding: true,
            seek_step_secs: 10,
            volume_step: 2,
            ..Settings::default()
        };
        let rows = rows_for(&s);
        assert_eq!(rows[0].selected_label(), "Francese");
        assert_eq!(rows[1].selected_label(), strings::NO_LANGUAGE);
        assert_eq!(rows[2].selected(), 1);
        assert_eq!(rows[3].selected(), 0);
        assert_eq!(rows[4].selected(), 1);
        assert_eq!(rows[5].selected_label(), "10 s");
        assert_eq!(rows[6].selected_label(), "2 %");
    }

    #[test]
    fn unknown_language_is_kept_and_listed_first() {
        let (options, i) = language_options(Some("sv"));
        assert_eq!((i, options[0].as_str()), (0, "Svedese"));
        let list = vec!["sv".to_string(), "en".to_string()];
        assert_eq!(language_choice(&list, 0), vec!["sv", "en"]);
        assert_eq!(language_choice(&list, 1), vec!["it", "sv", "en"]);
    }

    #[test]
    fn language_choice_goes_first_and_keeps_fallbacks() {
        let list = vec!["it".to_string(), "en".to_string()];
        assert_eq!(language_choice(&list, 1), vec!["en", "it"]);
        assert_eq!(language_choice(&list, 0), vec!["it", "en"]);
        assert_eq!(language_choice(&list, LANGUAGES.len()), Vec::<String>::new(), "Nessuna clears the list");
    }

    #[test]
    fn changes_are_written_to_the_settings() {
        let mut s = Settings::default();
        assert!(apply_change(&mut s, Change { row: RowId::SeekStep, index: 1 }));
        assert_eq!(s.seek_step_secs, 10);
        assert!(apply_change(&mut s, Change { row: RowId::VolumeStep, index: 2 }));
        assert_eq!(s.volume_step, 10);
        assert!(apply_change(&mut s, Change { row: RowId::SubtitleMode, index: 2 }));
        assert_eq!(s.subtitle_mode, SubtitleMode::Off);
        assert!(apply_change(&mut s, Change { row: RowId::HardwareDecoding, index: 0 }));
        assert!(!s.hardware_decoding);
        assert!(!apply_change(&mut s, Change { row: RowId::HardwareDecoding, index: 0 }), "no change, no save");
        assert!(apply_change(&mut s, Change { row: RowId::AudioLanguage, index: 3 }));
        assert_eq!(s.audio_languages[0], "de");
    }

    #[test]
    fn keyboard_moves_focus_and_changes_values() {
        let mut p = panel();
        assert_eq!(p.focus, Stop::Row(0));
        assert_eq!(p.key(PanelKey::Down), Outcome::None);
        assert_eq!(p.focus, Stop::Row(1));
        p.key(PanelKey::Tab { backwards: true });
        p.key(PanelKey::Tab { backwards: true });
        assert_eq!(p.focus, Stop::Close, "Shift+Tab wraps through the close button");
        p.key(PanelKey::Tab { backwards: true });
        assert_eq!(p.focus, Stop::Row(6), "and then to the last row");
        assert_eq!(p.key(PanelKey::Left), Outcome::Changed(Change { row: RowId::VolumeStep, index: 0 }));
        assert_eq!(p.key(PanelKey::Left), Outcome::None, "segmented rows do not wrap");
        p.focus = Stop::Row(3);
        assert_eq!(p.key(PanelKey::Activate), Outcome::Changed(Change { row: RowId::RememberPosition, index: 0 }));
        assert_eq!(p.key(PanelKey::Right), Outcome::Changed(Change { row: RowId::RememberPosition, index: 1 }));
        p.focus = Stop::Close;
        assert_eq!(p.key(PanelKey::Activate), Outcome::Close);
        assert!(p.focus_visible);
    }

    #[test]
    fn steppers_wrap_and_mouse_hides_the_focus_ring() {
        let mut p = panel();
        p.focus_visible = true;
        let last = p.rows[0].option_count() - 1;
        assert_eq!(p.click(Part::Previous(0)), Outcome::Changed(Change { row: RowId::AudioLanguage, index: last }));
        assert!(!p.focus_visible);
        assert_eq!(p.click(Part::Next(0)), Outcome::Changed(Change { row: RowId::AudioLanguage, index: 0 }));
        assert_eq!(p.click(Part::Segment(2, 2)), Outcome::Changed(Change { row: RowId::SubtitleMode, index: 2 }));
        assert_eq!(p.click(Part::Segment(2, 2)), Outcome::None);
        assert_eq!(p.click(Part::Close), Outcome::Close);
    }

    #[test]
    fn hit_testing_follows_the_scroll_and_ignores_rows_under_the_header() {
        let mut p = SettingsPanel::new(rows_for(&Settings::default()), 300.0);
        let parts = p.parts();
        let seg = parts.iter().find(|(part, _)| *part == Part::Segment(2, 1)).map(|(_, r)| *r).unwrap();
        let (cx, cy) = seg.center();
        assert_eq!(p.hit(cx, cy), Some(Part::Segment(2, 1)));
        assert!(p.max_scroll() > 100.0, "300 dip cannot hold all rows");
        p.scroll_by(200.0);
        assert_eq!(p.hit(cx, cy), None, "the row moved up under the header");
        let close = SettingsPanel::close_rect();
        assert_eq!(p.hit(close.x + 4.0, close.y + 4.0), Some(Part::Close));
        p.scroll_by(-1000.0);
        assert_eq!(p.scroll, 0.0);
    }

    #[test]
    fn focusing_a_hidden_row_scrolls_it_into_view() {
        let mut p = SettingsPanel::new(rows_for(&Settings::default()), 300.0);
        for _ in 0..6 {
            p.key(PanelKey::Down);
        }
        let Stop::Row(i) = p.focus else { panic!("a row has the focus") };
        let r = p.control_rect(i);
        assert!(r.y >= theme::SETTINGS_HEADER_H && r.bottom() <= 300.0, "focused row {r:?} is visible");
    }
}
