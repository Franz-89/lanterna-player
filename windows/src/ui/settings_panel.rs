//! The settings panel: model, layout, hit testing, keyboard handling and drawing of the overlay
//! on the right edge of the window. It knows nothing about windows or the player: the application
//! feeds it the current values and applies the [`Change`]s it reports.

use lanterna_core::{Settings, SubtitleMode};
use lanterna_core::cast::Quality;
use lanterna_core::speech::{ModelChoice, TranslationEngine};
use lanterna_core::settings::WindowSize;

use super::gfx::{Align, Canvas, Result};
use super::widgets::glyph;
use crate::strings::{self, Key};
use crate::theme;
use lanterna_kit::controls::{draw_control_frame, draw_stepper, draw_switch};
pub use lanterna_kit::strings::UI_LANGUAGES;
use crate::util::Rect;

/// The settings the panel edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowId {
    // UI Automation IDs stay stable when the display order changes.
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
    TranslationEngine = 17,
    TranslationService = 18,
    UpdateCheck = 19,
    TranslateAuto = 20,
}

impl RowId {
    fn heading(self) -> Option<Key> {
        match self {
            Self::RememberPosition => Some(Key::MenuPlayback),
            Self::AudioLanguage => Some(Key::MenuAudio),
            Self::SubtitleLanguage => Some(Key::MenuSubtitles),
            Self::UiLanguage => Some(Key::ShortcutsWindow),
            _ => None,
        }
    }

    fn heading_height(self) -> f32 {
        if self.heading().is_some() { 30.0 } else { 0.0 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// Previous/next arrows around the current value (long lists).
    Stepper { options: Vec<String>, selected: usize },
    /// All choices side by side (short lists).
    Segmented { options: Vec<String>, selected: usize },
    Switch { on: bool },
    /// A value with a button next to it that does something instead of choosing.
    Action { value: String, button: &'static str },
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
            Control::Switch { .. } | Control::Action { .. } => 2,
        }
    }

    pub fn selected(&self) -> usize {
        match &self.control {
            Control::Stepper { selected, .. } | Control::Segmented { selected, .. } => *selected,
            Control::Switch { on } => usize::from(*on),
            Control::Action { .. } => 0,
        }
    }

    pub fn selected_label(&self) -> String {
        match &self.control {
            Control::Stepper { options, selected } | Control::Segmented { options, selected } => options.get(*selected).cloned().unwrap_or_default(),
            Control::Switch { on } => strings::text(if *on { Key::SettingYes } else { Key::SettingNo }).to_string(),
            Control::Action { value, .. } => value.clone(),
        }
    }

    fn height(&self) -> f32 {
        if matches!(self.control, Control::Switch { .. }) {
            theme::SETTINGS_SWITCH_ROW_H
        } else {
            theme::SETTINGS_ROW_H + self.hint_height()
        }
    }

    fn hint_height(&self) -> f32 {
        if self.hint.is_some() { 18.0 } else { 0.0 }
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

fn ui_language_index(setting: Option<&str>) -> usize {
    setting
        .and_then(strings::match_language)
        .and_then(|lang| UI_LANGUAGES.iter().position(|(choice, _)| *choice == lang))
        .map_or(0, |index| index + 1)
}

/// Languages offered for the audio and subtitle preferences, with their ISO 639-1 codes.
pub const LANGUAGES: [(&str, Key); 10] = [
    ("it", Key::LangIt),
    ("en", Key::LangEn),
    ("fr", Key::LangFr),
    ("de", Key::LangDe),
    ("es", Key::LangEs),
    ("pt", Key::LangPt),
    ("ja", Key::LangJa),
    ("ko", Key::LangKo),
    ("zh", Key::LangZh),
    ("ru", Key::LangRu),
];
pub const SEEK_STEPS: [u32; 2] = [5, 10];
pub const VOLUME_STEPS: [u32; 3] = [2, 5, 10];
const MODES: [SubtitleMode; 3] = [SubtitleMode::Auto, SubtitleMode::Always, SubtitleMode::Off];
type WindowSizeLabel = fn() -> &'static str;
const WINDOW_SIZES: [(WindowSize, WindowSizeLabel); 4] = [
    (WindowSize::Half, strings::window_size_half),
    (WindowSize::Original, strings::window_size_original),
    (WindowSize::Double, strings::window_size_double),
    (WindowSize::Custom, strings::window_size_custom),
];

/// The choices of the model for generated subtitles, in display order.
pub const TRANSLATION_ENGINES: [(TranslationEngine, Key); 2] = [
    (TranslationEngine::Local, Key::TranslationEngineLocal),
    (TranslationEngine::Online, Key::TranslationEngineOnline),
];

pub const SPEECH_MODELS: [(ModelChoice, Key); 3] = [
    (ModelChoice::Auto, Key::SpeechModelAuto),
    (ModelChoice::Accurate, Key::SpeechModelAccurate),
    (ModelChoice::Fast, Key::SpeechModelFast),
];

const CAST_QUALITIES: [(Quality, Key); 4] = [
    (Quality::Auto, Key::CastQualityAuto),
    (Quality::P1080, Key::CastQuality1080),
    (Quality::P720, Key::CastQuality720),
    (Quality::P2160, Key::CastQuality2160),
];

/// Choices of a language row (the languages, then the option for no preference) and the one matching `current`
/// (the first preferred language). An unknown current language is listed first.
pub fn language_options(current: Option<&str>) -> (Vec<String>, usize) {
    let mut options: Vec<String> = LANGUAGES.iter().map(|(_, key)| strings::text(*key).to_string()).collect();
    options.push(strings::no_language().to_string());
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

/// Where the manual "check for updates now" stands. In memory only.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateCheckStatus {
    #[default]
    Idle,
    Running,
    /// The running version is the latest.
    Latest,
    /// A newer version (the text) is downloaded and installs when the player closes.
    Ready(String),
    Failed,
}

impl UpdateCheckStatus {
    fn text(&self) -> String {
        let running = env!("CARGO_PKG_VERSION");
        match self {
            Self::Idle => strings::text_with(Key::UpdateCheckIdle, &[("version", running)]),
            Self::Running => strings::text(Key::UpdateCheckRunning).to_string(),
            Self::Latest => strings::text_with(Key::UpdateCheckLatest, &[("version", running)]),
            Self::Ready(version) => strings::text_with(Key::UpdateCheckReady, &[("version", version)]),
            Self::Failed => strings::text(Key::UpdateCheckFailed).to_string(),
        }
    }
}

/// The rows for the current settings, with no speech models on the disk and no update check made.
pub fn rows_for(s: &Settings, auto_update: bool) -> Vec<Row> {
    rows_with(s, auto_update, 0, &UpdateCheckStatus::Idle)
}

/// The rows for the current settings; `speech_bytes` is what the speech models use on the disk.
pub fn rows_with(s: &Settings, auto_update: bool, speech_bytes: u64, update_check: &UpdateCheckStatus) -> Vec<Row> {
    let languages = std::iter::once(strings::text(Key::SettingUiLanguageAuto))
        .chain(UI_LANGUAGES.iter().map(|(_, name)| *name))
        .map(str::to_string)
        .collect();
    let (audio, audio_i) = language_options(s.audio_languages.first().map(String::as_str));
    let (subs, subs_i) = language_options(s.subtitle_languages.first().map(String::as_str));
    let segmented = |options: Vec<String>, selected: usize| Control::Segmented { options, selected };
    vec![
        Row { id: RowId::RememberPosition, label: strings::setting_remember(), hint: Some(strings::setting_remember_hint()), control: Control::Switch { on: s.remember_position } },
        Row { id: RowId::RememberRecent, label: strings::text(Key::RememberRecent), hint: Some(strings::text(Key::RememberRecentHint)), control: Control::Switch { on: s.remember_recent } },
        Row { id: RowId::HardwareDecoding, label: strings::setting_hwdec(), hint: Some(strings::setting_hwdec_hint()), control: Control::Switch { on: s.hardware_decoding } },
        Row {
            id: RowId::SeekStep,
            label: strings::setting_seek_step(),
            hint: None,
            control: segmented(
                SEEK_STEPS.into_iter().map(strings::seek_step).collect(),
                SEEK_STEPS.iter().position(|v| *v == s.seek_step_secs).unwrap_or(0),
            ),
        },
        Row {
            id: RowId::CastQuality,
            label: strings::text(Key::SettingCastQuality),
            hint: Some(strings::text(Key::SettingCastQualityHint)),
            control: segmented(
                CAST_QUALITIES.iter().map(|(_, key)| strings::text(*key).to_string()).collect(),
                CAST_QUALITIES.iter().position(|(q, _)| *q == s.cast_quality).unwrap_or(0),
            ),
        },
        Row { id: RowId::AudioLanguage, label: strings::setting_audio_language(), hint: None, control: Control::Stepper { options: audio, selected: audio_i } },
        Row { id: RowId::ClearerDialogue, label: strings::text(Key::ClearerDialogue), hint: None, control: Control::Switch { on: s.clearer_dialogue } },
        Row {
            id: RowId::VolumeStep,
            label: strings::setting_volume_step(),
            hint: None,
            control: segmented(
                VOLUME_STEPS.into_iter().map(strings::volume_step).collect(),
                VOLUME_STEPS.iter().position(|v| *v == s.volume_step).unwrap_or(1),
            ),
        },
        Row { id: RowId::SubtitleLanguage, label: strings::setting_subtitle_language(), hint: None, control: Control::Stepper { options: subs, selected: subs_i } },
        Row {
            id: RowId::SubtitleMode,
            label: strings::setting_subtitle_mode(),
            hint: None,
            control: segmented(
                vec![strings::mode_auto().into(), strings::mode_always().into(), strings::mode_never().into()],
                MODES.iter().position(|m| *m == s.subtitle_mode).unwrap_or(0),
            ),
        },
        Row {
            id: RowId::SubtitleSize,
            label: strings::text(Key::SubtitleSize),
            hint: None,
            control: Control::Stepper {
                options: crate::menu::SUBTITLE_SIZES.iter().map(|(_, key)| strings::text(*key).into()).collect(),
                selected: crate::menu::SUBTITLE_SIZES.iter().position(|(size, _)| *size == s.subtitle_scale).unwrap_or(1),
            },
        },
        Row { id: RowId::SubtitleBackground, label: strings::text(Key::SubtitleBackground), hint: None, control: Control::Switch { on: s.subtitle_background } },
        Row {
            id: RowId::SpeechModel,
            label: strings::text(Key::SettingSpeechModel),
            hint: Some(strings::text(Key::SettingSpeechModelHint)),
            control: segmented(
                SPEECH_MODELS.iter().map(|(_, key)| strings::text(*key).to_string()).collect(),
                SPEECH_MODELS.iter().position(|(choice, _)| *choice == s.speech_model).unwrap_or(0),
            ),
        },
        Row {
            id: RowId::TranslationEngine,
            label: strings::text(Key::SettingTranslationEngine),
            hint: Some(strings::text(Key::SettingTranslationEngineHint)),
            control: segmented(
                TRANSLATION_ENGINES.iter().map(|(_, key)| strings::text(*key).to_string()).collect(),
                TRANSLATION_ENGINES.iter().position(|(engine, _)| *engine == s.translation_engine).unwrap_or(0),
            ),
        },
        Row {
            id: RowId::TranslationService,
            label: strings::text(Key::SettingTranslationService),
            hint: None,
            control: Control::Action { value: crate::translation_dialog::service_summary(s), button: strings::text(Key::TranslationServiceSetup) },
        },
        Row {
            id: RowId::TranslateAuto,
            label: strings::text(Key::SettingTranslateAuto),
            hint: Some(strings::text(Key::SettingTranslateAutoHint)),
            control: Control::Switch { on: s.translate_auto },
        },
        Row {
            id: RowId::SpeechSpace,
            label: strings::text(Key::SettingSpeechSpace),
            hint: None,
            control: Control::Action {
                value: strings::text_with(Key::SpeechSpaceValue, &[("size", &crate::speech::logic::megabytes(speech_bytes).to_string())]),
                button: strings::text(Key::SpeechSpaceDelete),
            },
        },
        Row {
            id: RowId::UiLanguage,
            label: strings::text(Key::SettingUiLanguage),
            hint: None,
            control: Control::Stepper { options: languages, selected: ui_language_index(s.ui_language.as_deref()) },
        },
        Row {
            id: RowId::WindowSize,
            label: strings::setting_window_size(),
            hint: Some(strings::setting_window_size_hint()),
            control: Control::Stepper {
                options: WINDOW_SIZES.iter().map(|(_, label)| label().into()).collect(),
                selected: WINDOW_SIZES.iter().position(|(size, _)| *size == s.window_size).unwrap_or(1),
            },
        },
        Row {
            id: RowId::AutoUpdate,
            label: strings::setting_auto_update(),
            hint: Some(strings::setting_auto_update_hint()),
            control: Control::Switch { on: auto_update },
        },
        Row {
            id: RowId::UpdateCheck,
            label: strings::text(Key::SettingUpdateCheck),
            hint: None,
            control: Control::Action { value: update_check.text(), button: strings::text(Key::UpdateCheckNow) },
        },
    ]
}

/// Writes a change into the settings. Returns false when nothing changed.
pub fn apply_change(s: &mut Settings, c: Change) -> bool {
    let before = s.clone();
    match c.row {
        RowId::UiLanguage => match c.index.checked_sub(1) {
            None => s.ui_language = None,
            Some(index) if let Some((lang, _)) = UI_LANGUAGES.get(index) => s.ui_language = Some(lang.code().to_string()),
            _ => return false,
        },
        RowId::AudioLanguage => s.audio_languages = language_choice(&s.audio_languages, c.index),
        RowId::SubtitleLanguage => s.subtitle_languages = language_choice(&s.subtitle_languages, c.index),
        RowId::SubtitleMode => s.subtitle_mode = MODES.get(c.index).copied().unwrap_or_default(),
        RowId::RememberPosition => s.remember_position = c.index == 1,
        RowId::HardwareDecoding => s.hardware_decoding = c.index == 1,
        RowId::WindowSize => s.window_size = WINDOW_SIZES.get(c.index).map(|(size, _)| *size).unwrap_or_default(),
        RowId::SeekStep => s.seek_step_secs = SEEK_STEPS.get(c.index).copied().unwrap_or(5),
        RowId::VolumeStep => s.volume_step = VOLUME_STEPS.get(c.index).copied().unwrap_or(5),
        RowId::AutoUpdate => s.auto_update = Some(c.index == 1),
        RowId::CastQuality => s.cast_quality = CAST_QUALITIES.get(c.index).map(|(q, _)| *q).unwrap_or_default(),
        RowId::SubtitleSize => s.subtitle_scale = crate::menu::SUBTITLE_SIZES.get(c.index).map(|(size, _)| *size).unwrap_or_default(),
        RowId::SubtitleBackground => s.subtitle_background = c.index == 1,
        RowId::RememberRecent => s.remember_recent = c.index == 1,
        RowId::ClearerDialogue => s.clearer_dialogue = c.index == 1,
        RowId::SpeechModel => s.speech_model = SPEECH_MODELS.get(c.index).map(|(choice, _)| *choice).unwrap_or_default(),
        RowId::TranslationEngine => s.translation_engine = TRANSLATION_ENGINES.get(c.index).map(|(engine, _)| *engine).unwrap_or_default(),
        RowId::TranslateAuto => s.translate_auto = c.index == 1,
        // Buttons, not settings: the application deletes the models, opens the dialog of the service and checks for updates.
        RowId::SpeechSpace | RowId::TranslationService | RowId::UpdateCheck => {}
    }
    *s != before
}

// ---------------------------------------------------------------------------- the panel

pub struct SettingsPanel {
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
        SettingsPanel { rows, scroll: 0.0, height, hot: None, pressed: None, focus: Stop::Row(0), focus_visible: false }
    }

    fn row_top(&self, i: usize) -> f32 {
        theme::SETTINGS_HEADER_H + self.rows[..i].iter().map(|r| r.height() + r.id.heading_height()).sum::<f32>()
            + self.rows.get(i).map_or(0.0, |row| row.id.heading_height())
    }

    /// Total height of the rows and the footnote, in dip.
    pub fn content_height(&self) -> f32 {
        self.row_top(self.rows.len()) + 52.0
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
        Rect::new(theme::SETTINGS_W - theme::SETTINGS_PAD - 36.0, 18.0, 36.0, 36.0)
    }

    /// Rectangle of the control of row `i` (scrolled), panel-local dip.
    pub fn control_rect(&self, i: usize) -> Rect {
        let top = self.row_top(i) - self.scroll;
        let row = &self.rows[i];
        match row.control {
            Control::Switch { .. } => Rect::new(theme::SETTINGS_PAD, top, Self::inner_w(), theme::SETTINGS_SWITCH_ROW_H - 6.0),
            _ => Rect::new(theme::SETTINGS_PAD, top + 25.0 + row.hint_height(), Self::inner_w(), theme::SETTINGS_CONTROL_H),
        }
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
                Control::Action { .. } => out.push((Part::Next(i), Self::action_button(r))),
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
        let in_rows = y >= theme::SETTINGS_HEADER_H && y < self.height - 8.0;
        parts.iter().find(|(p, r)| r.contains(x, y) && (*p == Part::Close || in_rows)).map(|(p, _)| *p)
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
        if matches!(row.control, Control::Action { .. }) {
            return Outcome::Changed(Change { row: row.id, index: 1 });
        }
        let index = index.min(row.option_count() - 1);
        if index == row.selected() {
            return Outcome::None;
        }
        match &mut row.control {
            Control::Stepper { selected, .. } | Control::Segmented { selected, .. } => *selected = index,
            Control::Switch { on } => *on = index == 1,
            Control::Action { .. } => {}
        }
        Outcome::Changed(Change { row: row.id, index })
    }

    fn step(&mut self, i: usize, delta: i32, wrap: bool) -> Outcome {
        if matches!(self.rows[i].control, Control::Action { .. }) {
            // Arrow keys only move through the rows; the button is pressed with Enter or Space.
            return if delta > 0 && wrap { self.choose(i, 1) } else { Outcome::None };
        }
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

    pub fn draw(&self, c: &Canvas) -> Result<()> {
        let w = theme::SETTINGS_W;
        let x = theme::SETTINGS_PAD;
        let head = theme::SETTINGS_HEADER_H;
        c.text(strings::settings_title(), Rect::new(x, 18.0, 220.0, 36.0), &c.fonts.title, theme::TEXT);
        let close = Self::close_rect();
        c.fill_rrect(close, close.h / 2.0, self.highlight(Part::Close).unwrap_or(theme::BUTTON_BG));
        c.stroke_rrect(close, close.h / 2.0, c.hairline(), theme::BUTTON_BORDER);
        c.icon(glyph::CLOSE, close, theme::CHEVRON_SIZE, theme::ICON);
        if self.focus_visible && self.focus == Stop::Close {
            c.focus(close, close.h / 2.0);
        }
        c.fill_rrect(Rect::new(x, head - 10.0, Self::inner_w(), c.hairline()), 0.0, theme::BUTTON_BORDER);

        // Always balance the clip, including on a failed brush allocation.
        let viewport = (self.height - head - 8.0).max(0.0);
        c.push_clip(Rect::new(0.0, head, w, viewport));
        let result = self.draw_rows(c);
        c.pop_clip();
        if self.max_scroll() > 0.0 {
            let h = viewport * viewport / (viewport + self.max_scroll());
            let y = head + (viewport - h) * self.scroll / self.max_scroll();
            c.fill_rrect(Rect::new(w - 9.0, y, 3.0, h), 1.5, theme::SLIDER_BUFFERED);
        }
        result
    }

    fn draw_rows(&self, c: &Canvas) -> Result<()> {
        for (i, row) in self.rows.iter().enumerate() {
            let top = self.row_top(i) - self.scroll;
            if let Some(heading) = row.id.heading() {
                let h = row.id.heading_height();
                c.text(strings::text(heading), Rect::new(theme::SETTINGS_PAD, top - h, Self::inner_w(), h - 4.0),
                    &c.fonts.body, theme::WARM);
            }
            if top < self.height && top + row.height() > theme::SETTINGS_HEADER_H {
                self.draw_row(c, i, row)?;
            }
        }
        let foot_top = self.row_top(self.rows.len()) - self.scroll;
        c.text(strings::settings_footnote(), Rect::new(theme::SETTINGS_PAD, foot_top + 4.0, Self::inner_w(), 40.0), &c.fonts.note_wrap, theme::TEXT_DIM);
        Ok(())
    }

    fn highlight(&self, part: Part) -> Option<theme::Color> {
        if self.pressed == Some(part) {
            Some(theme::PRESSED_BG)
        } else if self.hot == Some(part) {
            Some(theme::HOVER_BG)
        } else {
            None
        }
    }

    fn draw_row(&self, c: &Canvas, i: usize, row: &Row) -> Result<()> {
        let r = self.control_rect(i);
        let top = self.row_top(i) - self.scroll;
        let focused = self.focus_visible && self.focus == Stop::Row(i);
        let radius = theme::CONTROL_RADIUS;
        if !matches!(row.control, Control::Switch { .. }) {
            c.text(row.label, Rect::new(r.x, top, r.w, 21.0), &c.fonts.body, theme::TEXT);
            if let Some(hint) = row.hint {
                c.text(hint, Rect::new(r.x, top + 21.0, r.w, row.hint_height()), &c.fonts.note, theme::TEXT_DIM);
            }
            draw_control_frame(c, r, focused);
        }
        match &row.control {
            Control::Switch { on } => {
                if let Some(bg) = self.highlight(Part::Toggle(i)) {
                    c.fill_rrect(r.inflate(8.0, 0.0), radius, bg.faded(0.55));
                }
                let label = Rect::new(r.x, top + 8.0, r.w - 64.0, 22.0);
                c.text(row.label, label, &c.fonts.body, theme::TEXT);
                if let Some(h) = row.hint {
                    c.text(h, Rect::new(r.x, label.bottom() + 4.0, r.w, row.hint_height()), &c.fonts.note, theme::TEXT_DIM);
                }
                let cy = if row.hint.is_some() { label.center().1 } else { r.center().1 };
                let pill = Rect::new(r.right() - theme::SWITCH_W, cy - theme::SWITCH_H / 2.0, theme::SWITCH_W, theme::SWITCH_H);
                draw_switch(c, pill, *on, focused)?;
            }
            Control::Stepper { options, selected } => {
                let value = options.get(*selected).map_or("", String::as_str);
                draw_stepper(c, r, value, [
                    self.highlight(Part::Previous(i)), self.highlight(Part::Next(i)),
                ]);
            }
            Control::Action { value, button } => {
                let b = Self::action_button(r);
                c.label(value, Rect::new(r.x + 14.0, r.y, r.w - b.w - 14.0, r.h), Align::Left, theme::TEXT);
                let face = b.inflate(-4.0, -4.0);
                c.fill_rrect(face, radius - 4.0, self.highlight(Part::Next(i)).unwrap_or(theme::BUTTON_BG));
                c.stroke_rrect(face, radius - 4.0, c.hairline(), theme::BUTTON_BORDER);
                c.label(button, b, Align::Center, theme::TEXT);
            }
            Control::Segmented { options, selected } => {
                let w = r.w / options.len().max(1) as f32;
                for (j, label) in options.iter().enumerate() {
                    let seg = Rect::new(r.x + w * j as f32, r.y, w, r.h);
                    let face = seg.inflate(-3.0, -3.0);
                    if j == *selected {
                        c.fill_rrect(Rect { y: face.y + 1.5, ..face }, radius - 3.0, theme::Color::black(0.30));
                        c.fill_rrect(face, radius - 3.0, theme::SELECTED_BG);
                        c.wash(face, radius - 3.0, theme::GLASS_LIGHT)?;
                        c.rim(face, radius - 3.0)?;
                    }
                    if let Some(bg) = self.highlight(Part::Segment(i, j)) {
                        c.fill_rrect(face, radius - 3.0, bg);
                    }
                    c.label(label, seg, Align::Center, if j == *selected { theme::TEXT } else { theme::TEXT_DIM });
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::strings::Lang;
    use super::*;

    fn panel() -> SettingsPanel {
        let s = Settings { audio_languages: vec!["it".into()], subtitle_languages: vec!["it".into()], ..Settings::default() };
        SettingsPanel::new(rows_for(&s, s.auto_update.unwrap_or(true)), 700.0)
    }

    fn row_index(rows: &[Row], id: RowId) -> usize {
        rows.iter().position(|row| row.id == id).unwrap()
    }

    fn row_for(rows: &[Row], id: RowId) -> &Row {
        &rows[row_index(rows, id)]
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
            auto_update: Some(false),
            ..Settings::default()
        };
        let rows = rows_for(&s, false);
        let row = |id| row_for(&rows, id);
        assert_eq!(row(RowId::AudioLanguage).selected_label(), "Francese");
        assert_eq!(row(RowId::SubtitleLanguage).selected_label(), strings::no_language());
        assert_eq!(row(RowId::SubtitleMode).selected(), 1);
        assert_eq!(row(RowId::RememberPosition).selected(), 0);
        assert_eq!(row(RowId::HardwareDecoding).selected(), 1);
        assert_eq!(row(RowId::WindowSize).label, strings::setting_window_size());
        assert_eq!(row(RowId::WindowSize).hint, Some(strings::setting_window_size_hint()));
        assert_eq!(row(RowId::WindowSize).selected_label(), strings::window_size_original());
        assert_eq!(row(RowId::SeekStep).selected_label(), "10 s");
        assert_eq!(row(RowId::VolumeStep).selected_label(), "2 %");
        assert_eq!(row(RowId::AutoUpdate).selected(), 0);
        assert_eq!(row(RowId::AutoUpdate).label, strings::setting_auto_update());
        assert_eq!(row(RowId::TranslateAuto).selected(), 0);
        assert_eq!(row(RowId::TranslateAuto).label, strings::text(Key::SettingTranslateAuto));
        assert_eq!(row(RowId::TranslateAuto).hint, Some(strings::text(Key::SettingTranslateAutoHint)));
    }

    #[test]
    fn automatic_translation_switch_follows_the_service_and_maps_both_values() {
        let mut settings = Settings::default();
        let rows = rows_for(&settings, true);
        let i = row_index(&rows, RowId::TranslateAuto);
        assert_eq!(i, row_index(&rows, RowId::TranslationService) + 1);
        assert_eq!(rows[i].control, Control::Switch { on: false });
        let mut panel = SettingsPanel::new(rows, 700.0);
        for on in [true, false] {
            let change = Change { row: RowId::TranslateAuto, index: usize::from(on) };
            assert_eq!(panel.click(Part::Toggle(i)), Outcome::Changed(change));
            assert!(apply_change(&mut settings, change));
            assert_eq!(settings.translate_auto, on);
            assert_eq!(rows_for(&settings, true)[i].control, Control::Switch { on });
        }
    }

    #[test]
    fn update_check_row_follows_auto_update_and_shows_the_status() {
        let s = Settings::default();
        let rows = rows_for(&s, true);
        assert_eq!(row_index(&rows, RowId::UpdateCheck), row_index(&rows, RowId::AutoUpdate) + 1);
        let version = env!("CARGO_PKG_VERSION");
        let cases = [
            (UpdateCheckStatus::Idle, strings::text_with(Key::UpdateCheckIdle, &[("version", version)])),
            (UpdateCheckStatus::Running, strings::text(Key::UpdateCheckRunning).to_string()),
            (UpdateCheckStatus::Latest, strings::text_with(Key::UpdateCheckLatest, &[("version", version)])),
            (UpdateCheckStatus::Ready("9.9.9".into()), strings::text_with(Key::UpdateCheckReady, &[("version", "9.9.9")])),
            (UpdateCheckStatus::Failed, strings::text(Key::UpdateCheckFailed).to_string()),
        ];
        for (status, expected) in cases {
            let rows = rows_with(&s, true, 0, &status);
            let row = row_for(&rows, RowId::UpdateCheck);
            assert_eq!(row.label, strings::text(Key::SettingUpdateCheck));
            assert_eq!(row.control, Control::Action { value: expected, button: strings::text(Key::UpdateCheckNow) });
        }
    }

    #[test]
    fn activating_the_update_check_row_reports_a_change_that_edits_nothing() {
        let rows = rows_for(&Settings::default(), true);
        let index = row_index(&rows, RowId::UpdateCheck);
        let mut p = SettingsPanel::new(rows, 700.0);
        assert_eq!(p.click(Part::Next(index)), Outcome::Changed(Change { row: RowId::UpdateCheck, index: 1 }));
        let mut settings = Settings::default();
        assert!(!apply_change(&mut settings, Change { row: RowId::UpdateCheck, index: 1 }));
    }

    #[test]
    fn ui_language_has_automatic_and_ten_endonyms() {
        let rows = rows_for(&Settings::default(), true);
        let row = row_for(&rows, RowId::UiLanguage);
        assert_eq!(row.id, RowId::UiLanguage);
        assert_eq!(row.label, "Lingua");
        let Control::Stepper { options, selected } = &row.control else { panic!("expected language stepper") };
        assert_eq!(*selected, 0);
        assert_eq!(options, &[
            "Automatica", "Italiano", "English", "Español", "Français", "Deutsch",
            "Português (Brasil)", "Русский", "简体中文", "日本語", "한국어",
        ]);
    }

    #[test]
    fn ui_language_choices_round_trip_as_canonical_setting_codes() {
        let mut settings = Settings::default();
        for (index, code) in ["it", "en", "es", "fr", "de", "pt-BR", "ru", "zh-Hans", "ja", "ko"].into_iter().enumerate() {
            let index = index + 1;
            assert!(apply_change(&mut settings, Change { row: RowId::UiLanguage, index }));
            assert_eq!(settings.ui_language.as_deref(), Some(code));
            assert_eq!(row_for(&rows_for(&settings, true), RowId::UiLanguage).selected(), index);
        }
        assert!(apply_change(&mut settings, Change { row: RowId::UiLanguage, index: 0 }));
        assert_eq!(settings.ui_language, None);
        assert_eq!(row_for(&rows_for(&settings, true), RowId::UiLanguage).selected(), 0);
        assert_eq!(ui_language_index(Some("pt_BR")), 6);
        assert_eq!(ui_language_index(Some("zh-TW")), 0);
    }

    #[test]
    fn automatic_selection_uses_startup_fallbacks() {
        let mut settings = Settings { ui_language: Some("de".into()), ..Settings::default() };
        assert!(apply_change(&mut settings, Change { row: RowId::UiLanguage, index: 0 }));
        for (installer, system, expected) in [
            (Some("ja"), vec!["fr-FR".into()], Lang::Ja),
            (Some("unsupported"), vec!["zh-TW".into(), "fr-FR".into()], Lang::Fr),
            (None, vec![], Lang::En),
        ] {
            let choice = strings::choose_language(settings.ui_language.as_deref(), installer, &system);
            assert_eq!(choice, strings::choose_language(None, installer, &system));
            assert_eq!(choice.0, expected);
        }
    }

    #[test]
    fn rows_relocalize_with_the_same_selected_preferences() {
        let settings = Settings {
            audio_languages: vec!["fr".into()],
            subtitle_languages: vec!["ja".into()],
            ..Settings::default()
        };
        let italian = rows_for(&settings, true);
        strings::set_language(Lang::De);
        let german = rows_for(&settings, true);
        let row = |id| row_for(&german, id);
        assert_eq!(row(RowId::UiLanguage).label, "Sprache");
        assert_eq!(row(RowId::UiLanguage).selected_label(), "Automatisch");
        assert_eq!(row(RowId::AudioLanguage).label, "Bevorzugte Audiosprache");
        assert_eq!(row(RowId::AudioLanguage).selected_label(), "Französisch");
        assert_eq!(row(RowId::SubtitleLanguage).selected_label(), "Japanisch");
        assert_eq!(row(RowId::HardwareDecoding).hint, Some(strings::text_in(Lang::De, Key::SettingHwdecHint)));
        assert_eq!(
            german.iter().map(Row::selected).collect::<Vec<_>>(),
            italian.iter().map(Row::selected).collect::<Vec<_>>(),
        );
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
    fn the_cast_quality_row_writes_and_reads_the_settings() {
        let mut s = Settings::default();
        let row = |s: &Settings| rows_for(s, true).into_iter().find(|r| r.id == RowId::CastQuality).unwrap();
        assert_eq!(row(&s).selected_label(), "Auto");
        assert_eq!(row(&s).option_count(), 4);
        for (index, (quality, label)) in [(1, (Quality::P1080, "1080p")), (2, (Quality::P720, "720p")), (3, (Quality::P2160, "4K"))] {
            assert!(apply_change(&mut s, Change { row: RowId::CastQuality, index }));
            assert_eq!(s.cast_quality, quality);
            assert_eq!(row(&s).selected_label(), label);
        }
        assert!(!apply_change(&mut s, Change { row: RowId::CastQuality, index: 3 }), "no change, no save");
        assert!(apply_change(&mut s, Change { row: RowId::CastQuality, index: 0 }));
        assert_eq!(s.cast_quality, Quality::Auto);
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
        assert!(apply_change(&mut s, Change { row: RowId::AutoUpdate, index: 0 }));
        assert_eq!(s.auto_update, Some(false));
        assert!(!apply_change(&mut s, Change { row: RowId::AutoUpdate, index: 0 }));
        assert!(apply_change(&mut s, Change { row: RowId::AutoUpdate, index: 1 }));
        assert_eq!(s.auto_update, Some(true));
    }

    #[test]
    fn window_size_choices_update_the_settings_and_the_stepper() {
        let mut s = Settings::default();
        for (index, (size, label)) in WINDOW_SIZES.into_iter().enumerate() {
            let change = Change { row: RowId::WindowSize, index };
            assert!(apply_change(&mut s, change));
            assert_eq!(s.window_size, size);
            assert_eq!(row_for(&rows_for(&s, true), RowId::WindowSize).selected_label(), label());
            assert!(!apply_change(&mut s, change));
        }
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
        assert_eq!(p.focus, Stop::Row(p.rows.len() - 1), "and then to the last row");
        assert_eq!(p.key(PanelKey::Activate), Outcome::Changed(Change { row: RowId::UpdateCheck, index: 1 }));
        p.key(PanelKey::Up);
        assert_eq!(p.key(PanelKey::Activate), Outcome::Changed(Change { row: RowId::AutoUpdate, index: 0 }));
        p.key(PanelKey::Up);
        assert_eq!(p.focus, Stop::Row(row_index(&p.rows, RowId::WindowSize)));
        assert_eq!(p.key(PanelKey::Left), Outcome::Changed(Change { row: RowId::WindowSize, index: 0 }));
        assert_eq!(p.key(PanelKey::Left), Outcome::Changed(Change { row: RowId::WindowSize, index: 3 }));
        p.focus = Stop::Row(row_index(&p.rows, RowId::VolumeStep));
        assert_eq!(p.key(PanelKey::Left), Outcome::Changed(Change { row: RowId::VolumeStep, index: 0 }));
        assert_eq!(p.key(PanelKey::Left), Outcome::None, "segmented rows do not wrap");
        p.focus = Stop::Row(row_index(&p.rows, RowId::RememberPosition));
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
        let language = row_index(&p.rows, RowId::UiLanguage);
        let subtitle = row_index(&p.rows, RowId::SubtitleMode);
        let last = p.rows[language].option_count() - 1;
        assert_eq!(p.click(Part::Previous(language)), Outcome::Changed(Change { row: RowId::UiLanguage, index: last }));
        assert!(!p.focus_visible);
        assert_eq!(p.click(Part::Next(language)), Outcome::Changed(Change { row: RowId::UiLanguage, index: 0 }));
        assert_eq!(p.click(Part::Segment(subtitle, 2)), Outcome::Changed(Change { row: RowId::SubtitleMode, index: 2 }));
        assert_eq!(p.click(Part::Segment(subtitle, 2)), Outcome::None);
        assert_eq!(p.click(Part::Close), Outcome::Close);
    }

    #[test]
    fn hit_testing_follows_the_scroll_and_ignores_rows_under_the_header() {
        let mut p = SettingsPanel::new(rows_for(&Settings::default(), true), 400.0);
        let part = Part::Segment(row_index(&p.rows, RowId::SeekStep), 1);
        let parts = p.parts();
        let seg = parts.iter().find(|(candidate, _)| *candidate == part).map(|(_, r)| *r).unwrap();
        let (cx, cy) = seg.center();
        assert_eq!(p.hit(cx, cy), Some(part));
        assert!(p.max_scroll() > 100.0, "400 dip cannot hold all rows");
        p.scroll_by(30.0);
        assert_eq!(p.hit(cx, cy - p.scroll), Some(part));
        assert_eq!(p.hit(cx, cy), None, "the previous centre is now between controls");
        p.scroll_by(cy - p.scroll - theme::SETTINGS_HEADER_H + 4.0);
        assert_eq!(p.hit(cx, cy - p.scroll), None, "the header obscures the scrolled segment");
        let close = SettingsPanel::close_rect();
        assert_eq!(p.hit(close.x + 4.0, close.y + 4.0), Some(Part::Close));
        p.scroll_by(-1000.0);
        assert_eq!(p.scroll, 0.0);
    }

    #[test]
    fn new_global_options_round_trip_in_titled_groups() {
        let mut s = Settings::default();
        for (row, index) in [(RowId::SubtitleSize, 3), (RowId::SubtitleBackground, 1), (RowId::RememberRecent, 0), (RowId::ClearerDialogue, 1)] {
            assert!(apply_change(&mut s, Change { row, index }));
            assert_eq!(row_for(&rows_for(&s, true), row).selected(), index);
        }
        assert_eq!(s.subtitle_scale, lanterna_core::SubtitleSize::ExtraLarge);
        assert!(s.subtitle_background && s.clearer_dialogue && !s.remember_recent);
        let rows = rows_for(&s, true);
        assert_eq!(rows.iter().filter_map(|row| row.id.heading()).collect::<Vec<_>>(),
            [Key::MenuPlayback, Key::MenuAudio, Key::MenuSubtitles, Key::ShortcutsWindow]);
    }

    #[test]
    fn focusing_a_hidden_row_scrolls_it_into_view() {
        let mut p = SettingsPanel::new(rows_for(&Settings::default(), true), 300.0);
        for _ in 0..p.rows.len() - 1 {
            p.key(PanelKey::Down);
            let Stop::Row(i) = p.focus else { panic!("a row has the focus") };
            let r = p.control_rect(i);
            assert!(r.y >= theme::SETTINGS_HEADER_H && r.bottom() <= 300.0, "focused row {r:?} is visible");
        }
    }
}
