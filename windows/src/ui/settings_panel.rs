//! The settings panel: model, layout, hit testing, keyboard handling and drawing of the overlay
//! on the right edge of the window. It knows nothing about windows or the player: the application
//! feeds it the current values and applies the [`Change`]s it reports.

use std::sync::Arc;

use lanterna_core::{Settings, SubtitleMode};
use lanterna_core::cast::Quality;
use lanterna_core::speech::{CpuCheck, ModelChoice, TranslationChoice, TranslationModel};
use lanterna_core::settings::WindowSize;

use super::gfx::{Align, Canvas, Result};
use super::widgets::glyph;
use crate::speech::gpu::{GIB, Hardware};
use crate::speech::logic::Gpu;
use crate::speech::models::{self, Capacity, CpuFacts, CpuReason, CpuState, Placement, Why};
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
    UpdateCheck = 19,
    TranslateAuto = 20,
    TranslationModel = 21,
    GraphicsCard = 22,
    ProcessorCheck = 23,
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
    Segmented { options: Vec<String>, selected: usize, disabled: Vec<bool> },
    Switch { on: bool },
    /// A value with a button next to it that does something instead of choosing. A button that is
    /// not `enabled` is greyed, takes no click and is reported not enabled to accessibility.
    Action { value: String, button: &'static str, enabled: bool },
    /// Read-only informative row without interactive controls.
    Info { value: String },
}

impl Control {
    /// True when segment `j` is disabled. Empty `disabled` means none; out-of-range indices are
    /// always `false`.
    pub fn is_disabled(&self, j: usize) -> bool {
        match self {
            Control::Segmented { disabled, .. } => disabled.get(j).copied().unwrap_or(false),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: RowId,
    pub label: &'static str,
    pub hint: Option<&'static str>,
    pub detail: Option<String>,
    pub control: Control,
}

impl Row {
    /// Dynamic detail when present, otherwise the static hint.
    pub fn hint_text(&self) -> Option<&str> {
        self.detail.as_deref().or(self.hint)
    }

    pub fn is_disabled(&self, j: usize) -> bool {
        self.control.is_disabled(j)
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

    pub fn selected_label(&self) -> String {
        match &self.control {
            Control::Stepper { options, selected } | Control::Segmented { options, selected, .. } => {
                options.get(*selected).cloned().unwrap_or_default()
            }
            Control::Switch { on } => strings::text(if *on { Key::SettingYes } else { Key::SettingNo }).to_string(),
            Control::Action { value, .. } | Control::Info { value } => value.clone(),
        }
    }

    fn info_value_height(&self) -> f32 {
        match &self.control {
            Control::Info { value } if !value.is_empty() => measure_note_height(value, SettingsPanel::inner_w()),
            _ => 0.0,
        }
    }

    pub fn height(&self) -> f32 {
        match &self.control {
            Control::Switch { .. } => {
                let hint_h = self.hint_height();
                if hint_h > 0.0 {
                    theme::SETTINGS_SWITCH_ROW_H.max(34.0 + hint_h + 12.0)
                } else {
                    theme::SETTINGS_SWITCH_ROW_H
                }
            }
            Control::Info { .. } => 24.0 + self.info_value_height() + self.hint_height() + 14.0,
            _ => theme::SETTINGS_ROW_H + self.hint_height(),
        }
    }

    pub fn hint_height(&self) -> f32 {
        match self.hint_text() {
            Some(text) if !text.is_empty() => measure_note_height(text, SettingsPanel::inner_w()),
            _ => 0.0,
        }
    }
}

/// Measures wrapped small-note height in dip using DirectWrite (matching [`Canvas`]'s `note_wrap`),
/// falling back to a conservative line estimate if DirectWrite is unavailable.
fn measure_note_height(text: &str, width: f32) -> f32 {
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(crate::strings::Lang, super::gfx::Fonts)>> =
            const { std::cell::RefCell::new(None) };
    }
    let lang = strings::language();
    let measured = CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if !slot.as_ref().is_some_and(|(cached, _)| *cached == lang) {
            *slot = super::gfx::Fonts::for_language(lang).ok().map(|f| (lang, f));
        }
        slot.as_ref()
            .and_then(|(_, fonts)| fonts.wrapped_height(text, &fonts.note_wrap, width).ok())
    });
    let h = measured.unwrap_or_else(|| {
        let chars_per_line = (width / 7.0).floor().max(1.0) as usize;
        let lines: usize = text
            .split('\n')
            .map(|line| line.chars().count().div_ceil(chars_per_line).max(1))
            .sum();
        lines as f32 * 16.0
    });
    (h + 2.0).max(18.0)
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
pub const SPEECH_MODELS: [(ModelChoice, Key); 3] = [
    (ModelChoice::Auto, Key::SpeechModelAuto),
    (ModelChoice::Accurate, Key::SpeechModelAccurate),
    (ModelChoice::Fast, Key::SpeechModelFast),
];

/// The choices of the local translation model, in display order.
pub const TRANSLATION_MODELS: [(TranslationChoice, Key); 3] = [
    (TranslationChoice::Auto, Key::TranslationModelAuto),
    (TranslationChoice::Light, Key::TranslationModelLight),
    (TranslationChoice::Accurate, Key::TranslationModelAccurate),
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

/// Hardware and processor-calibration snapshot shown by the Subtitles section.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelsView {
    pub hardware: Option<Arc<Hardware>>,
    pub cpu: CpuState,
    pub cpu_secs: Option<f64>,
    /// True when the CPU translation path applies (no discrete GPU >= 2 GiB, and processor
    /// requirements pass), even after a failed calibration so the user can re-run it.
    pub cpu_eligible: bool,
    /// True while a processor calibration is running.
    pub calibrating: bool,
}

impl ModelsView {
    pub fn unknown() -> ModelsView {
        ModelsView {
            hardware: None,
            cpu: CpuState::Untested,
            cpu_secs: None,
            cpu_eligible: false,
            calibrating: false,
        }
    }

    pub fn with_calibrating(self, calibrating: bool) -> ModelsView {
        ModelsView { calibrating, ..self }
    }

    pub fn from_hardware(
        hardware: Option<Arc<Hardware>>,
        ram_available: u64,
        saved: Option<&CpuCheck>,
    ) -> ModelsView {
        let Some(hw) = hardware else {
            return Self::unknown();
        };
        let facts = CpuFacts {
            logical: hw.cpu.logical,
            avx2: hw.cpu.avx2,
            ram_total: hw.cpu.ram_total,
            ram_available,
        };
        let req = models::cpu_requirements(&facts);
        let model_id = TranslationModel::Light.id();
        let cpu = models::cpu_state(req, saved, &hw.cpu.name, model_id);
        let cpu_secs = matches!(cpu, CpuState::Passed | CpuState::TooSlow)
            .then(|| saved.filter(|c| c.cpu == hw.cpu.name && c.model == model_id).map(|c| c.secs))
            .flatten();
        let has_translation_gpu = hw.gpu.kind == Gpu::Discrete && hw.gpu.vram >= models::LIGHT_MIN_VRAM;
        let cpu_eligible = !has_translation_gpu && req.is_ok();
        ModelsView {
            hardware: Some(hw),
            cpu,
            cpu_secs,
            cpu_eligible,
            calibrating: false,
        }
    }
}

fn format_gib_localized(gib: f32) -> String {
    let raw = if (gib - gib.round()).abs() < 0.05 {
        format!("{}", gib.round() as u32)
    } else {
        format!("{gib:.1}")
    };
    raw.replace('.', strings::text(Key::DecimalSeparator))
}

fn format_secs_localized(secs: f64) -> String {
    let rounded = (secs * 10.0).round() / 10.0;
    let raw = if (rounded - rounded.round()).abs() < 0.05 {
        format!("{}", rounded.round() as u64)
    } else {
        format!("{rounded:.1}")
    };
    raw.replace('.', strings::text(Key::DecimalSeparator))
}

fn why_reason_text(why: Why) -> String {
    match why {
        Why::NeedsGpu { gib_needed } => {
            let size = format_gib_localized(gib_needed);
            strings::text_with(Key::TranslationNeedsGpu, &[("size", &size)])
        }
        Why::Cpu(CpuReason::NoAvx2) => strings::text(Key::TranslationCpuNoAvx2).to_string(),
        Why::Cpu(CpuReason::FewProcessors) => strings::text(Key::TranslationCpuFewProcessors).to_string(),
        Why::Cpu(CpuReason::LittleRam) => strings::text(Key::TranslationCpuLittleRam).to_string(),
        Why::Cpu(CpuReason::LowFreeRam) => strings::text(Key::TranslationCpuLowFreeRam).to_string(),
        Why::TooSlow => strings::text(Key::TranslationTooSlowReason).to_string(),
    }
}

fn translation_model_detail(
    gpu: Gpu,
    vram: u64,
    light: std::result::Result<Placement, Why>,
    accurate: std::result::Result<Placement, Why>,
) -> String {
    if light.is_ok() && accurate.is_ok() {
        return if gpu == Gpu::Discrete && vram < models::AUTO_ACCURATE_VRAM {
            strings::text(Key::TranslationModelHint8gb).to_string()
        } else {
            strings::text(Key::TranslationModelHintGpu).to_string()
        };
    }
    let mut lines = Vec::new();
    match light {
        Ok(Placement::Gpu) => lines.push(strings::text(Key::TranslationModelHintLightGpu).to_string()),
        Ok(Placement::Cpu) => lines.push(strings::text(Key::TranslationModelHintCpu).to_string()),
        Err(why) => lines.push(strings::text_with(
            Key::TranslationModelHintDisabled,
            &[("model", strings::text(Key::TranslationModelLight)), ("reason", &why_reason_text(why))],
        )),
    }
    if let Err(why) = accurate {
        lines.push(strings::text_with(
            Key::TranslationModelHintDisabled,
            &[("model", strings::text(Key::TranslationModelAccurate)), ("reason", &why_reason_text(why))],
        ));
    }
    lines.join("\n")
}

/// The rows for the current settings, with no speech models on the disk, no update check made, and
/// unknown hardware (showing "Checking PC…").
#[cfg(test)]
pub fn rows_for(s: &Settings, auto_update: bool) -> Vec<Row> {
    rows_with(s, auto_update, 0, &UpdateCheckStatus::Idle, &ModelsView::unknown())
}

/// The rows for the current settings; `speech_bytes` is what the speech models use on the disk.
pub fn rows_with(
    s: &Settings,
    auto_update: bool,
    speech_bytes: u64,
    update_check: &UpdateCheckStatus,
    models: &ModelsView,
) -> Vec<Row> {
    let languages = std::iter::once(strings::text(Key::SettingUiLanguageAuto))
        .chain(UI_LANGUAGES.iter().map(|(_, name)| *name))
        .map(str::to_string)
        .collect();
    let (audio, audio_i) = language_options(s.audio_languages.first().map(String::as_str));
    let (subs, subs_i) = language_options(s.subtitle_languages.first().map(String::as_str));
    let segmented = |options: Vec<String>, selected: usize| Control::Segmented {
        options,
        selected,
        disabled: Vec::new(),
    };

    let (speech_selected, speech_disabled, speech_detail) = match &models.hardware {
        Some(hw) => {
            let accurate_ok = models::speech_accurate_fits(hw.gpu.kind, hw.gpu.vram);
            let effective = models::effective_speech_choice(s.speech_model, hw.gpu.kind, hw.gpu.vram);
            let sel = SPEECH_MODELS.iter().position(|(c, _)| *c == effective).unwrap_or(0);
            let detail = (!accurate_ok).then(|| strings::text(Key::SpeechAccurateNeedsGpu).to_string());
            (sel, vec![false, !accurate_ok, false], detail)
        }
        None => (
            SPEECH_MODELS.iter().position(|(c, _)| *c == s.speech_model).unwrap_or(0),
            Vec::new(),
            None,
        ),
    };

    let gpu_value = match &models.hardware {
        None => strings::text(Key::GraphicsCardReading).to_string(),
        Some(hw) if hw.gpu.kind == Gpu::Discrete && hw.gpu.vram > 0 && !hw.gpu.name.is_empty() => {
            let gb = ((hw.gpu.vram as f64) / (GIB as f64)).round().max(1.0) as u64;
            strings::text_with(Key::GraphicsCardValue, &[("name", &hw.gpu.name), ("size", &gb.to_string())])
        }
        Some(_) => strings::text(Key::GraphicsCardNone).to_string(),
    };

    let (tr_selected, tr_disabled, tr_detail) = match &models.hardware {
        None => (
            TRANSLATION_MODELS.iter().position(|(c, _)| *c == s.translation_choice).unwrap_or(0),
            Vec::new(),
            None,
        ),
        Some(hw) => {
            let cap = Capacity { gpu: hw.gpu.kind, vram: hw.gpu.vram, cpu: models.cpu };
            let light_avail = models::availability(TranslationModel::Light, &cap);
            let accurate_avail = models::availability(TranslationModel::Accurate, &cap);
            let effective = models::effective_choice(s.translation_choice, &cap);
            let sel = TRANSLATION_MODELS.iter().position(|(c, _)| *c == effective).unwrap_or(0);
            let disabled = vec![false, light_avail.is_err(), accurate_avail.is_err()];
            let detail = translation_model_detail(hw.gpu.kind, hw.gpu.vram, light_avail, accurate_avail);
            (sel, disabled, Some(detail))
        }
    };

    let mut rows = vec![
        Row { id: RowId::RememberPosition, label: strings::setting_remember(), hint: Some(strings::setting_remember_hint()), detail: None, control: Control::Switch { on: s.remember_position } },
        Row { id: RowId::RememberRecent, label: strings::text(Key::RememberRecent), hint: Some(strings::text(Key::RememberRecentHint)), detail: None, control: Control::Switch { on: s.remember_recent } },
        Row { id: RowId::HardwareDecoding, label: strings::setting_hwdec(), hint: Some(strings::setting_hwdec_hint()), detail: None, control: Control::Switch { on: s.hardware_decoding } },
        Row {
            id: RowId::SeekStep,
            label: strings::setting_seek_step(),
            hint: None,
            detail: None,
            control: segmented(
                SEEK_STEPS.into_iter().map(strings::seek_step).collect(),
                SEEK_STEPS.iter().position(|v| *v == s.seek_step_secs).unwrap_or(0),
            ),
        },
        Row {
            id: RowId::CastQuality,
            label: strings::text(Key::SettingCastQuality),
            hint: Some(strings::text(Key::SettingCastQualityHint)),
            detail: None,
            control: segmented(
                CAST_QUALITIES.iter().map(|(_, key)| strings::text(*key).to_string()).collect(),
                CAST_QUALITIES.iter().position(|(q, _)| *q == s.cast_quality).unwrap_or(0),
            ),
        },
        Row { id: RowId::AudioLanguage, label: strings::setting_audio_language(), hint: None, detail: None, control: Control::Stepper { options: audio, selected: audio_i } },
        Row { id: RowId::ClearerDialogue, label: strings::text(Key::ClearerDialogue), hint: None, detail: None, control: Control::Switch { on: s.clearer_dialogue } },
        Row {
            id: RowId::VolumeStep,
            label: strings::setting_volume_step(),
            hint: None,
            detail: None,
            control: segmented(
                VOLUME_STEPS.into_iter().map(strings::volume_step).collect(),
                VOLUME_STEPS.iter().position(|v| *v == s.volume_step).unwrap_or(1),
            ),
        },
        Row { id: RowId::SubtitleLanguage, label: strings::setting_subtitle_language(), hint: None, detail: None, control: Control::Stepper { options: subs, selected: subs_i } },
        Row {
            id: RowId::SubtitleMode,
            label: strings::setting_subtitle_mode(),
            hint: None,
            detail: None,
            control: segmented(
                vec![strings::mode_auto().into(), strings::mode_always().into(), strings::mode_never().into()],
                MODES.iter().position(|m| *m == s.subtitle_mode).unwrap_or(0),
            ),
        },
        Row {
            id: RowId::SubtitleSize,
            label: strings::text(Key::SubtitleSize),
            hint: None,
            detail: None,
            control: Control::Stepper {
                options: crate::menu::SUBTITLE_SIZES.iter().map(|(_, key)| strings::text(*key).into()).collect(),
                selected: crate::menu::SUBTITLE_SIZES.iter().position(|(size, _)| *size == s.subtitle_scale).unwrap_or(1),
            },
        },
        Row { id: RowId::SubtitleBackground, label: strings::text(Key::SubtitleBackground), hint: None, detail: None, control: Control::Switch { on: s.subtitle_background } },
        Row {
            id: RowId::SpeechModel,
            label: strings::text(Key::SettingSpeechModel),
            hint: Some(strings::text(Key::SettingSpeechModelHint)),
            detail: speech_detail,
            control: Control::Segmented {
                options: SPEECH_MODELS.iter().map(|(_, key)| strings::text(*key).to_string()).collect(),
                selected: speech_selected,
                disabled: speech_disabled,
            },
        },
        Row {
            id: RowId::GraphicsCard,
            label: strings::text(Key::SettingGraphicsCard),
            hint: None,
            detail: None,
            control: Control::Info { value: gpu_value },
        },
        Row {
            id: RowId::TranslationModel,
            label: strings::text(Key::SettingTranslationModel),
            hint: Some(strings::text(Key::TranslationModelHintGpu)),
            detail: tr_detail,
            control: Control::Segmented {
                options: TRANSLATION_MODELS.iter().map(|(_, key)| strings::text(*key).to_string()).collect(),
                selected: tr_selected,
                disabled: tr_disabled,
            },
        },
    ];

    if models.cpu_eligible {
        rows.push(Row {
            id: RowId::ProcessorCheck,
            label: strings::text(Key::SettingProcessorCheck),
            hint: None,
            detail: None,
            control: processor_check_control(models.cpu, models.cpu_secs, models.calibrating),
        });
    }

    rows.extend([
        Row {
            id: RowId::TranslateAuto,
            label: strings::text(Key::SettingTranslateAuto),
            hint: Some(strings::text(Key::SettingTranslateAutoHint)),
            detail: None,
            control: Control::Switch { on: s.translate_auto },
        },
        Row {
            id: RowId::SpeechSpace,
            label: strings::text(Key::SettingSpeechSpace),
            hint: None,
            detail: None,
            control: Control::Action {
                value: strings::text_with(Key::SpeechSpaceValue, &[("size", &crate::speech::logic::megabytes(speech_bytes).to_string())]),
                button: strings::text(Key::SpeechSpaceDelete),
                enabled: true,
            },
        },
        Row {
            id: RowId::UiLanguage,
            label: strings::text(Key::SettingUiLanguage),
            hint: None,
            detail: None,
            control: Control::Stepper { options: languages, selected: ui_language_index(s.ui_language.as_deref()) },
        },
        Row {
            id: RowId::WindowSize,
            label: strings::setting_window_size(),
            hint: Some(strings::setting_window_size_hint()),
            detail: None,
            control: Control::Stepper {
                options: WINDOW_SIZES.iter().map(|(_, label)| label().into()).collect(),
                selected: WINDOW_SIZES.iter().position(|(size, _)| *size == s.window_size).unwrap_or(1),
            },
        },
        Row {
            id: RowId::AutoUpdate,
            label: strings::setting_auto_update(),
            hint: Some(strings::setting_auto_update_hint()),
            detail: None,
            control: Control::Switch { on: auto_update },
        },
        Row {
            id: RowId::UpdateCheck,
            label: strings::text(Key::SettingUpdateCheck),
            hint: None,
            detail: None,
            control: Control::Action { value: update_check.text(), button: strings::text(Key::UpdateCheckNow), enabled: true },
        },
    ]);
    rows
}

/// The processor check: while it measures the row says so and its button is off; afterwards it
/// shows the result and the button runs the check again.
fn processor_check_control(cpu: CpuState, cpu_secs: Option<f64>, calibrating: bool) -> Control {
    let value = if calibrating {
        strings::text(Key::ProcessorCheckRunning).to_string()
    } else {
        match (cpu, cpu_secs) {
            (CpuState::Passed, Some(secs)) => strings::text_with(
                Key::ProcessorCheckValue,
                &[("secs", &format_secs_localized(secs)), ("result", strings::text(Key::ProcessorCheckOk))],
            ),
            (CpuState::TooSlow, Some(secs)) => strings::text_with(
                Key::ProcessorCheckValue,
                &[("secs", &format_secs_localized(secs)), ("result", strings::text(Key::ProcessorCheckSlow))],
            ),
            _ => strings::text(Key::ProcessorCheckNever).to_string(),
        }
    };
    Control::Action { value, button: strings::text(Key::ProcessorCheckRun), enabled: !calibrating }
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
        RowId::TranslationModel => {
            s.translation_choice = TRANSLATION_MODELS.get(c.index).map(|(choice, _)| *choice).unwrap_or_default()
        }
        RowId::TranslateAuto => s.translate_auto = c.index == 1,
        // Buttons and info rows, not settings: the application handles their actions directly.
        RowId::SpeechSpace | RowId::UpdateCheck | RowId::GraphicsCard | RowId::ProcessorCheck => {}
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
        let focus = rows
            .iter()
            .position(|r| !matches!(r.control, Control::Info { .. }))
            .map_or(Stop::Close, Stop::Row);
        SettingsPanel { rows, scroll: 0.0, height, hot: None, pressed: None, focus, focus_visible: false }
    }

    /// Replaces the rows after a hardware, calibration, or language update, restoring keyboard
    /// focus to the same [`RowId`] (or the nearest valid stop if that row disappeared).
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        let prev_focus = match self.focus {
            Stop::Close => None,
            Stop::Row(i) => Some((i, self.rows.get(i).map(|r| r.id))),
        };
        self.rows = rows;
        self.hot = None;
        self.pressed = None;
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

    pub fn row_top(&self, i: usize) -> f32 {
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
            Control::Switch { .. } => Rect::new(theme::SETTINGS_PAD, top, Self::inner_w(), row.height() - 6.0),
            Control::Info { .. } => Rect::new(theme::SETTINGS_PAD, top + 22.0, Self::inner_w(), row.info_value_height()),
            _ => Rect::new(theme::SETTINGS_PAD, top + 25.0 + row.hint_height(), Self::inner_w(), theme::SETTINGS_CONTROL_H),
        }
    }

    /// Panel-local rectangle of segment `j` of segmented row `i` (including disabled segments, for UIA).
    pub fn segment_rect(&self, i: usize, j: usize) -> Option<Rect> {
        let row = self.rows.get(i)?;
        let Control::Segmented { options, .. } = &row.control else { return None };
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
                Control::Action { enabled: true, .. } => out.push((Part::Next(i), Self::action_button(r))),
                Control::Action { .. } => {}
                Control::Info { .. } => {}
                Control::Stepper { .. } => {
                    out.push((Part::Previous(i), Rect::new(r.x, r.y, Self::stepper_arrow_w(), r.h)));
                    out.push((Part::Next(i), Rect::new(r.x + Self::stepper_arrow_w(), r.y, r.w - Self::stepper_arrow_w(), r.h)));
                }
                Control::Segmented { options, .. } => {
                    let w = r.w / options.len().max(1) as f32;
                    for j in 0..options.len() {
                        if !row.is_disabled(j) {
                            out.push((Part::Segment(i, j), Rect::new(r.x + w * j as f32, r.y, w, r.h)));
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
        parts.iter().find(|(p, r)| r.contains(x, y) && (*p == Part::Close || in_rows)).map(|(p, _)| *p)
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
        let Some(row) = self.rows.get_mut(i) else { return Outcome::None };
        if matches!(row.control, Control::Info { .. }) {
            return Outcome::None;
        }
        if let Control::Action { enabled, .. } = row.control {
            return if enabled { Outcome::Changed(Change { row: row.id, index: 1 }) } else { Outcome::None };
        }
        let count = row.option_count();
        if count == 0 {
            return Outcome::None;
        }
        let index = index.min(count - 1);
        if row.is_disabled(index) || index == row.selected() {
            return Outcome::None;
        }
        match &mut row.control {
            Control::Stepper { selected, .. } | Control::Segmented { selected, .. } => *selected = index,
            Control::Switch { on } => *on = index == 1,
            Control::Action { .. } | Control::Info { .. } => {}
        }
        Outcome::Changed(Change { row: row.id, index })
    }

    fn step(&mut self, i: usize, delta: i32, wrap: bool) -> Outcome {
        let Some(row) = self.rows.get(i) else { return Outcome::None };
        if matches!(row.control, Control::Info { .. }) {
            return Outcome::None;
        }
        if matches!(row.control, Control::Action { .. }) {
            // Arrow keys only move through the rows; the button is pressed with Enter or Space.
            return if delta > 0 && wrap { self.choose(i, 1) } else { Outcome::None };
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
        let next = if wrap { (at + delta).rem_euclid(n) } else { (at + delta).clamp(0, n - 1) };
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
                if self.rows.get(i).is_none_or(|r| matches!(r.control, Control::Info { .. })) {
                    return Outcome::None;
                }
                self.focus_visible = false;
                self.focus = Stop::Row(i);
                self.step(i, -1, true)
            }
            Part::Next(i) => {
                if self.rows.get(i).is_none_or(|r| matches!(r.control, Control::Info { .. })) {
                    return Outcome::None;
                }
                self.focus_visible = false;
                self.focus = Stop::Row(i);
                self.step(i, 1, true)
            }
            Part::Toggle(i) => {
                if self.rows.get(i).is_none_or(|r| matches!(r.control, Control::Info { .. })) {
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
        if !matches!(row.control, Control::Switch { .. } | Control::Info { .. }) {
            c.text(row.label, Rect::new(r.x, top, r.w, 21.0), &c.fonts.body, theme::TEXT);
            if let Some(hint) = row.hint_text() {
                c.text(hint, Rect::new(r.x, top + 21.0, r.w, row.hint_height()), &c.fonts.note_wrap, theme::TEXT_DIM);
            }
            draw_control_frame(c, r, focused);
        }
        match &row.control {
            Control::Info { value } => {
                c.text(row.label, Rect::new(r.x, top, r.w, 21.0), &c.fonts.body, theme::TEXT);
                c.text(value, r, &c.fonts.note_wrap, theme::TEXT_DIM);
                if let Some(hint) = row.hint_text() {
                    c.text(hint, Rect::new(r.x, r.bottom() + 2.0, r.w, row.hint_height()), &c.fonts.note_wrap, theme::TEXT_DIM);
                }
            }
            Control::Switch { on } => {
                if let Some(bg) = self.highlight(Part::Toggle(i)) {
                    c.fill_rrect(r.inflate(8.0, 0.0), radius, bg.faded(0.55));
                }
                let label = Rect::new(r.x, top + 8.0, r.w - 64.0, 22.0);
                c.text(row.label, label, &c.fonts.body, theme::TEXT);
                if let Some(h) = row.hint_text() {
                    c.text(h, Rect::new(r.x, label.bottom() + 4.0, r.w, row.hint_height()), &c.fonts.note_wrap, theme::TEXT_DIM);
                }
                let cy = if row.hint_text().is_some() { label.center().1 } else { r.center().1 };
                let pill = Rect::new(r.right() - theme::SWITCH_W, cy - theme::SWITCH_H / 2.0, theme::SWITCH_W, theme::SWITCH_H);
                draw_switch(c, pill, *on, focused)?;
            }
            Control::Stepper { options, selected } => {
                let value = options.get(*selected).map_or("", String::as_str);
                draw_stepper(c, r, value, [
                    self.highlight(Part::Previous(i)), self.highlight(Part::Next(i)),
                ]);
            }
            Control::Action { value, button, enabled } => {
                let b = Self::action_button(r);
                c.label(value, Rect::new(r.x + 14.0, r.y, r.w - b.w - 14.0, r.h), Align::Left, theme::TEXT);
                let face = b.inflate(-4.0, -4.0);
                c.fill_rrect(face, radius - 4.0, self.highlight(Part::Next(i)).unwrap_or(theme::BUTTON_BG));
                c.stroke_rrect(face, radius - 4.0, c.hairline(), theme::BUTTON_BORDER);
                c.label(button, b, Align::Center, if *enabled { theme::TEXT } else { theme::ICON_DISABLED });
            }
            Control::Segmented { options, selected, .. } => {
                let w = r.w / options.len().max(1) as f32;
                for (j, label) in options.iter().enumerate() {
                    let seg = Rect::new(r.x + w * j as f32, r.y, w, r.h);
                    let face = seg.inflate(-3.0, -3.0);
                    let disabled = row.is_disabled(j);
                    let is_selected = !disabled && j == *selected;
                    if is_selected {
                        c.fill_rrect(Rect { y: face.y + 1.5, ..face }, radius - 3.0, theme::Color::black(0.30));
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
    fn automatic_translation_switch_follows_speech_model_and_maps_both_values() {
        let mut settings = Settings::default();
        let rows = rows_for(&settings, true);
        let i = row_index(&rows, RowId::TranslateAuto);
        assert_eq!(i, row_index(&rows, RowId::TranslationModel) + 1);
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
            let rows = rows_with(&s, true, 0, &status, &ModelsView::unknown());
            let row = row_for(&rows, RowId::UpdateCheck);
            assert_eq!(row.label, strings::text(Key::SettingUpdateCheck));
            assert_eq!(row.control, Control::Action { value: expected, button: strings::text(Key::UpdateCheckNow), enabled: true });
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
        let row_stops = p.stops().len() - 1;
        for _ in 0..row_stops - 1 {
            p.key(PanelKey::Down);
            let Stop::Row(i) = p.focus else { panic!("a row has the focus") };
            let r = p.control_rect(i);
            assert!(r.y >= theme::SETTINGS_HEADER_H && r.bottom() <= 300.0, "focused row {r:?} is visible");
        }
    }

    fn hw(gpu_kind: Gpu, gpu_name: &str, vram: u64, avx2: bool, logical: u32, ram_total: u64) -> Arc<Hardware> {
        use crate::speech::gpu::{CpuInfo, GpuInfo};
        Arc::new(Hardware {
            gpu: GpuInfo { kind: gpu_kind, name: gpu_name.into(), vram, index: 0 },
            cpu: CpuInfo { name: "AMD Ryzen 5 3600".into(), logical, avx2, ram_total },
        })
    }

    fn view_for(hardware: Arc<Hardware>, ram_available: u64, saved: Option<&CpuCheck>) -> ModelsView {
        ModelsView::from_hardware(Some(hardware), ram_available, saved)
    }

    #[test]
    fn disabled_accessor_is_bounds_safe() {
        let empty = Control::Segmented { options: vec!["A".into(), "B".into()], selected: 0, disabled: Vec::new() };
        assert!(!empty.is_disabled(0) && !empty.is_disabled(1) && !empty.is_disabled(99));

        let partial = Control::Segmented {
            options: vec!["A".into(), "B".into(), "C".into()],
            selected: 0,
            disabled: vec![false, true],
        };
        assert!(!partial.is_disabled(0));
        assert!(partial.is_disabled(1));
        assert!(!partial.is_disabled(2));
        assert!(!partial.is_disabled(50));

        assert!(!Control::Switch { on: true }.is_disabled(0));
        assert!(!Control::Info { value: "x".into() }.is_disabled(0));
    }

    #[test]
    fn a_disabled_segment_ignores_click_keys_and_activation() {
        let s = Settings::default();
        // 6 GiB card: TranslationModel has [Auto (en), Light (en), Accurate (dis)].
        let models = view_for(hw(Gpu::Discrete, "RX 5600 XT", 6 * GIB, true, 12, 16 * GIB), 8 * GIB, None);
        let rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &models);
        let tr_i = row_index(&rows, RowId::TranslationModel);
        let mut p = SettingsPanel::new(rows, 1400.0);
        p.focus = Stop::Row(0);
        p.focus_visible = true;

        // Disabled segment is absent from clickable parts / hit testing.
        let disabled_rect = p.segment_rect(tr_i, 2).unwrap();
        let (dx, dy) = disabled_rect.center();
        assert_eq!(p.hit(dx, dy), None, "hit() ignores a disabled segment");

        // Direct click on disabled segment leaves selection, focus and focus_visible untouched.
        assert_eq!(p.click(Part::Segment(tr_i, 2)), Outcome::None);
        assert_eq!(p.rows[tr_i].selected(), 0);
        assert_eq!(p.focus, Stop::Row(0));
        assert!(p.focus_visible);

        // Moving to the row and using arrows / Activate skips disabled segment 2.
        p.focus = Stop::Row(tr_i);
        assert_eq!(p.key(PanelKey::Right), Outcome::Changed(Change { row: RowId::TranslationModel, index: 1 }));
        assert_eq!(p.key(PanelKey::Right), Outcome::None, "Right cannot enter disabled segment 2");
        assert_eq!(p.rows[tr_i].selected(), 1);
        assert_eq!(p.key(PanelKey::Activate), Outcome::Changed(Change { row: RowId::TranslationModel, index: 0 }));

        // When both Light and Accurate are disabled, arrows and Activate stay on Auto.
        let unfit = view_for(hw(Gpu::None, "", 0, false, 12, 16 * GIB), 8 * GIB, None);
        let mut p2 = SettingsPanel::new(rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &unfit), 1400.0);
        let tr2 = row_index(&p2.rows, RowId::TranslationModel);
        p2.focus = Stop::Row(tr2);
        assert_eq!(p2.key(PanelKey::Right), Outcome::None);
        assert_eq!(p2.key(PanelKey::Left), Outcome::None);
        assert_eq!(p2.key(PanelKey::Activate), Outcome::None);
        assert_eq!(p2.click(Part::Segment(tr2, 1)), Outcome::None);
        assert_eq!(p2.click(Part::Segment(tr2, 2)), Outcome::None);
        assert_eq!(p2.rows[tr2].selected(), 0);

        // Middle segment disabled (SpeechModel on no-GPU: [Auto (en), Accurate (dis), Fast (en)]):
        // Right/Left/Activate jump over segment 1 cleanly.
        let sp = row_index(&p2.rows, RowId::SpeechModel);
        p2.focus = Stop::Row(sp);
        assert_eq!(p2.key(PanelKey::Right), Outcome::Changed(Change { row: RowId::SpeechModel, index: 2 }));
        assert_eq!(p2.key(PanelKey::Left), Outcome::Changed(Change { row: RowId::SpeechModel, index: 0 }));
        assert_eq!(p2.key(PanelKey::Activate), Outcome::Changed(Change { row: RowId::SpeechModel, index: 2 }));
        assert_eq!(p2.click(Part::Segment(sp, 1)), Outcome::None);
    }

    #[test]
    fn focus_skips_the_info_row() {
        let mut p = panel();
        let gpu_i = row_index(&p.rows, RowId::GraphicsCard);
        let speech_i = row_index(&p.rows, RowId::SpeechModel);
        let tr_i = row_index(&p.rows, RowId::TranslationModel);
        assert!(matches!(p.rows[gpu_i].control, Control::Info { .. }));
        assert!(!p.stops().contains(&Stop::Row(gpu_i)));
        assert!(p.parts().iter().all(|(part, _)| !matches!(
            part,
            Part::Segment(i, _) | Part::Previous(i) | Part::Next(i) | Part::Toggle(i) if *i == gpu_i
        )));
        assert_eq!(p.choose(gpu_i, 0), Outcome::None);

        p.focus = Stop::Row(speech_i);
        p.key(PanelKey::Down);
        assert_eq!(p.focus, Stop::Row(tr_i), "Down skips GraphicsCard");
        p.key(PanelKey::Up);
        assert_eq!(p.focus, Stop::Row(speech_i), "Up skips GraphicsCard");
    }

    #[test]
    fn rows_follow_the_hardware() {
        strings::set_language(Lang::En);
        let s = Settings::default();

        // Unknown hardware: no disabled segments, GraphicsCard says "Checking PC…".
        let unknown = rows_for(&s, true);
        assert_eq!(row_for(&unknown, RowId::GraphicsCard).selected_label(), strings::text(Key::GraphicsCardReading));
        assert!(!row_for(&unknown, RowId::SpeechModel).is_disabled(1));
        assert!(!row_for(&unknown, RowId::TranslationModel).is_disabled(1));
        assert!(!row_for(&unknown, RowId::TranslationModel).is_disabled(2));
        assert!(!unknown.iter().any(|r| r.id == RowId::ProcessorCheck));

        // 12 GiB discrete GPU: all enabled, no slowdown note, no ProcessorCheck.
        let v12 = view_for(hw(Gpu::Discrete, "AMD Radeon RX 6700 XT", 12 * GIB, true, 12, 16 * GIB), 8 * GIB, None);
        let r12 = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &v12);
        assert_eq!(row_for(&r12, RowId::GraphicsCard).selected_label(), "AMD Radeon RX 6700 XT · 12 GB");
        assert!(!row_for(&r12, RowId::SpeechModel).is_disabled(1));
        let tr12 = row_for(&r12, RowId::TranslationModel);
        assert!(!tr12.is_disabled(1) && !tr12.is_disabled(2));
        assert_eq!(tr12.hint_text(), Some(strings::text(Key::TranslationModelHintGpu)));
        assert!(!r12.iter().any(|r| r.id == RowId::ProcessorCheck));

        // 8 GiB discrete GPU (7.9 GiB reported): Accurate enabled with slowdown note, no ProcessorCheck.
        let v8 = view_for(hw(Gpu::Discrete, "RTX 4060", 7 * GIB + 9 * GIB / 10, true, 12, 16 * GIB), 8 * GIB, None);
        let r8 = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &v8);
        assert_eq!(row_for(&r8, RowId::GraphicsCard).selected_label(), "RTX 4060 · 8 GB");
        let tr8 = row_for(&r8, RowId::TranslationModel);
        assert!(!tr8.is_disabled(1) && !tr8.is_disabled(2));
        assert_eq!(tr8.hint_text(), Some(strings::text(Key::TranslationModelHint8gb)));
        assert!(!r8.iter().any(|r| r.id == RowId::ProcessorCheck));

        // 6 GiB discrete GPU: Light enabled (GPU), Accurate disabled with 7.5 GB reason, no ProcessorCheck.
        let v6 = view_for(hw(Gpu::Discrete, "GTX 1660", 6 * GIB, true, 12, 16 * GIB), 8 * GIB, None);
        let r6 = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &v6);
        let tr6 = row_for(&r6, RowId::TranslationModel);
        assert!(!tr6.is_disabled(1) && tr6.is_disabled(2));
        let hint6 = tr6.hint_text().unwrap();
        assert!(hint6.contains("7.5"), "{hint6}");
        assert!(!r6.iter().any(|r| r.id == RowId::ProcessorCheck));

        // No GPU + fit CPU (passed calibration): GraphicsCard none, Speech Accurate disabled,
        // Translation Light on CPU, Accurate disabled, ProcessorCheck visible with result.
        let passed = CpuCheck {
            cpu: "AMD Ryzen 5 3600".into(),
            model: TranslationModel::Light.id().into(),
            secs: 11.3,
            limit: models::CALIBRATION_MAX_SECS,
        };
        let v_cpu = view_for(hw(Gpu::None, "", 0, true, 12, 16 * GIB), 8 * GIB, Some(&passed));
        let r_cpu = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &v_cpu);
        assert_eq!(row_for(&r_cpu, RowId::GraphicsCard).selected_label(), strings::text(Key::GraphicsCardNone));
        assert!(row_for(&r_cpu, RowId::SpeechModel).is_disabled(1));
        assert_eq!(row_for(&r_cpu, RowId::SpeechModel).hint_text(), Some(strings::text(Key::SpeechAccurateNeedsGpu)));
        let tr_cpu = row_for(&r_cpu, RowId::TranslationModel);
        assert!(!tr_cpu.is_disabled(1) && tr_cpu.is_disabled(2));
        let proc_row = row_for(&r_cpu, RowId::ProcessorCheck);
        assert!(proc_row.selected_label().contains("11.3") && proc_row.selected_label().contains("OK"), "{}", proc_row.selected_label());

        // No GPU + unfit CPU (no AVX2): both Light and Accurate disabled with their real causes, no ProcessorCheck.
        let v_unfit = view_for(hw(Gpu::None, "", 0, false, 12, 16 * GIB), 8 * GIB, None);
        let r_unfit = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &v_unfit);
        let tr_unfit = row_for(&r_unfit, RowId::TranslationModel);
        assert!(tr_unfit.is_disabled(1) && tr_unfit.is_disabled(2));
        let hint_unfit = tr_unfit.hint_text().unwrap();
        assert!(hint_unfit.contains("AVX2") && hint_unfit.contains("7.5"), "{hint_unfit}");
        assert!(!r_unfit.iter().any(|r| r.id == RowId::ProcessorCheck));
    }

    #[test]
    fn processor_check_row_shows_that_it_is_measuring_and_disables_its_button() {
        strings::set_language(Lang::En);
        let s = Settings { translate_auto: false, ..Settings::default() };
        let checks = |secs: f64| CpuCheck {
            cpu: "AMD Ryzen 5 3600".into(),
            model: TranslationModel::Light.id().into(),
            secs,
            limit: models::CALIBRATION_MAX_SECS,
        };
        let passed = checks(11.3);
        let slow = checks(25.4);
        // The outcomes a calibration can end with: OK, too slow, and failed or cancelled (nothing saved).
        for saved in [None, Some(&passed), Some(&slow)] {
            let view = view_for(hw(Gpu::None, "", 0, true, 12, 16 * GIB), 8 * GIB, saved);
            let build = |calibrating: bool| rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &view.clone().with_calibrating(calibrating));

            let rows = build(true);
            let idx = row_index(&rows, RowId::ProcessorCheck);
            assert!(
                matches!(&rows[idx].control, Control::Action { value, enabled: false, .. } if value == strings::text(Key::ProcessorCheckRunning)),
                "{:?}",
                rows[idx].control
            );
            let mut p = SettingsPanel::new(rows, 900.0);
            assert_eq!(p.click(Part::Next(idx)), Outcome::None, "a disabled button starts nothing");
            assert!(!p.parts().iter().any(|(part, _)| *part == Part::Next(idx)));

            let rows = build(false);
            let idx = row_index(&rows, RowId::ProcessorCheck);
            assert!(
                matches!(&rows[idx].control, Control::Action { value, enabled: true, .. } if value != strings::text(Key::ProcessorCheckRunning)),
                "{:?}",
                rows[idx].control
            );
            let mut p = SettingsPanel::new(rows, 900.0);
            assert_eq!(p.click(Part::Next(idx)), Outcome::Changed(Change { row: RowId::ProcessorCheck, index: 1 }));
        }
    }

    #[test]
    fn processor_check_row_survives_a_failed_calibration_and_needs_no_film() {
        strings::set_language(Lang::En);
        let s = Settings { translate_auto: false, ..Settings::default() };
        let slow = CpuCheck {
            cpu: "AMD Ryzen 5 3600".into(),
            model: TranslationModel::Light.id().into(),
            secs: 25.4,
            limit: models::CALIBRATION_MAX_SECS,
        };
        let models = view_for(hw(Gpu::None, "", 0, true, 12, 16 * GIB), 8 * GIB, Some(&slow));
        assert_eq!(models.cpu, CpuState::TooSlow);
        assert!(models.cpu_eligible, "eligibility follows hardware requirements, not calibration speed");

        // Even though choose() returns None after TooSlow, ProcessorCheck stays visible with Run again.
        let cap = Capacity { gpu: Gpu::None, vram: 0, cpu: models.cpu };
        assert_eq!(models::choose(s.translation_choice, &cap), None);

        let rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &models);
        let idx = row_index(&rows, RowId::ProcessorCheck);
        let row = &rows[idx];
        assert!(
            matches!(&row.control, Control::Action { value, button, .. } if value.contains("25.4") && value.contains("too slow") && *button == strings::text(Key::ProcessorCheckRun)),
            "{:?}",
            row.control
        );
        let mut p = SettingsPanel::new(rows, 900.0);
        assert_eq!(p.click(Part::Next(idx)), Outcome::Changed(Change { row: RowId::ProcessorCheck, index: 1 }));
        let mut s_copy = s.clone();
        assert!(!apply_change(&mut s_copy, Change { row: RowId::ProcessorCheck, index: 1 }));
    }

    #[test]
    fn row_order_in_the_subtitles_section() {
        let s = Settings::default();
        let subtitles_ids = |rows: &[Row]| -> Vec<RowId> {
            let start = row_index(rows, RowId::SpeechModel);
            let end = row_index(rows, RowId::SpeechSpace);
            rows[start..=end].iter().map(|r| r.id).collect()
        };

        let gpu_models = view_for(hw(Gpu::Discrete, "RX 6700 XT", 12 * GIB, true, 12, 16 * GIB), 8 * GIB, None);
        let gpu_rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &gpu_models);
        assert_eq!(
            subtitles_ids(&gpu_rows),
            [RowId::SpeechModel, RowId::GraphicsCard, RowId::TranslationModel, RowId::TranslateAuto, RowId::SpeechSpace]
        );

        let cpu_models = view_for(hw(Gpu::None, "", 0, true, 12, 16 * GIB), 8 * GIB, None);
        let cpu_rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &cpu_models);
        assert_eq!(
            subtitles_ids(&cpu_rows),
            [
                RowId::SpeechModel,
                RowId::GraphicsCard,
                RowId::TranslationModel,
                RowId::ProcessorCheck,
                RowId::TranslateAuto,
                RowId::SpeechSpace,
            ]
        );
    }

    #[test]
    fn removed_row_ids_are_not_reused() {
        let all = [
            RowId::AudioLanguage,
            RowId::SubtitleLanguage,
            RowId::SubtitleMode,
            RowId::RememberPosition,
            RowId::HardwareDecoding,
            RowId::WindowSize,
            RowId::SeekStep,
            RowId::VolumeStep,
            RowId::AutoUpdate,
            RowId::UiLanguage,
            RowId::CastQuality,
            RowId::SubtitleSize,
            RowId::SubtitleBackground,
            RowId::RememberRecent,
            RowId::ClearerDialogue,
            RowId::SpeechModel,
            RowId::SpeechSpace,
            RowId::UpdateCheck,
            RowId::TranslateAuto,
            RowId::TranslationModel,
            RowId::GraphicsCard,
            RowId::ProcessorCheck,
        ];
        let mut ids: Vec<usize> = all.iter().map(|r| *r as usize).collect();
        assert!(!ids.contains(&17) && !ids.contains(&18), "removed ids 17 and 18 must never be reused");
        assert_eq!(RowId::TranslationModel as usize, 21);
        assert_eq!(RowId::GraphicsCard as usize, 22);
        assert_eq!(RowId::ProcessorCheck as usize, 23);
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
    }

    #[test]
    fn long_localized_hints_wrap_and_show_every_reason() {
        let s = Settings::default();
        let unfit = view_for(hw(Gpu::None, "", 0, false, 12, 16 * GIB), 8 * GIB, None);
        for lang in [Lang::De, Lang::Ja] {
            strings::set_language(lang);
            let rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &unfit);
            let tr_i = row_index(&rows, RowId::TranslationModel);
            let tr = &rows[tr_i];
            let hint = tr.hint_text().expect("disabled choices must explain why");
            assert!(hint.contains(strings::text(Key::TranslationCpuNoAvx2)), "{lang:?}: missing CPU reason in {hint:?}");
            assert!(hint.contains(strings::text(Key::TranslationModelAccurate)), "{lang:?}: missing Accurate reason in {hint:?}");
            assert!(hint.contains(&format_gib_localized(7.5)), "{lang:?}: missing 7.5 GB threshold in {hint:?}");
            assert!(tr.hint_height() > 18.0, "{lang:?}: multi-reason hint must wrap past 18 px, got {}", tr.hint_height());

            let panel = SettingsPanel::new(rows, 900.0);
            let tr_ctrl = panel.control_rect(tr_i);
            let next_top = panel.row_top(tr_i + 1);
            assert!(tr_ctrl.bottom() <= next_top, "{lang:?}: wrapped row must not overlap the next row");
        }
    }

    #[test]
    fn a_saved_choice_that_no_longer_fits_shows_auto() {
        let s = Settings {
            translation_choice: TranslationChoice::Accurate,
            speech_model: ModelChoice::Accurate,
            ..Settings::default()
        };
        let card_6gb = view_for(hw(Gpu::Discrete, "GTX 1660", 6 * GIB, true, 12, 16 * GIB), 8 * GIB, None);
        let rows_6gb = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &card_6gb);
        let tr = row_for(&rows_6gb, RowId::TranslationModel);
        assert_eq!(tr.selected(), 0, "saved Accurate on 6 GiB displays as Auto");
        assert!(tr.is_disabled(2));
        assert_eq!(s.translation_choice, TranslationChoice::Accurate, "saved setting is not overwritten");

        let no_gpu = view_for(hw(Gpu::None, "", 0, true, 12, 16 * GIB), 8 * GIB, None);
        let rows_no_gpu = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &no_gpu);
        let sp = row_for(&rows_no_gpu, RowId::SpeechModel);
        assert_eq!(sp.selected(), 0, "saved speech Accurate without GPU displays as Auto");
        assert!(sp.is_disabled(1));
        assert_eq!(s.speech_model, ModelChoice::Accurate);
    }

    #[test]
    fn focus_is_restored_by_row_id_after_a_rebuild() {
        let s = Settings::default();
        let gpu_models = view_for(hw(Gpu::Discrete, "RX 6700 XT", 12 * GIB, true, 12, 16 * GIB), 8 * GIB, None);
        let cpu_models = view_for(hw(Gpu::None, "", 0, true, 12, 16 * GIB), 8 * GIB, None);

        let gpu_rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &gpu_models);
        let mut p = SettingsPanel::new(gpu_rows, 700.0);
        let auto_before = row_index(&p.rows, RowId::TranslateAuto);
        p.focus = Stop::Row(auto_before);

        // Rebuild with ProcessorCheck inserted right before TranslateAuto -> focus tracks RowId::TranslateAuto.
        let cpu_rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &cpu_models);
        let auto_after = row_index(&cpu_rows, RowId::TranslateAuto);
        assert_eq!(auto_after, auto_before + 1);
        p.set_rows(cpu_rows);
        assert_eq!(p.focus, Stop::Row(auto_after));
        assert_eq!(p.rows[auto_after].id, RowId::TranslateAuto);

        // Focus ProcessorCheck, then rebuild without it -> focus moves to a valid non-Info stop.
        let proc_i = row_index(&p.rows, RowId::ProcessorCheck);
        p.focus = Stop::Row(proc_i);
        p.set_rows(rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &gpu_models));
        assert!(p.stops().contains(&p.focus), "focus must always be a valid stop after rebuild: {:?}", p.focus);
        if let Stop::Row(i) = p.focus {
            assert!(!matches!(p.rows[i].control, Control::Info { .. }));
        }
    }
}
