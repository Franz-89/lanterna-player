//! The settings panel: model, layout, hit testing and keyboard handling of the overlay on the right
//! edge of the window (the same rows and behaviour as windows/src/ui/settings_panel.rs). It knows
//! nothing about GTK or the player: the controls feed it the current values and apply the
//! [`Change`]s it reports; `panel.rs` draws it.

use lanterna_core::cast::Quality;
use lanterna_core::settings::WindowSize;
use std::sync::Arc;

use lanterna_core::speech::{CpuCheck, ModelChoice, TranslationChoice, TranslationModel};
use lanterna_core::{Settings, SubtitleMode};

use super::layout::Rect;
use crate::menu::SUBTITLE_SIZES;
use crate::speech::gpu::{GIB, Hardware};
use crate::speech::logic::Gpu;
use crate::speech::models::{self, Capacity, CpuFacts, CpuReason, CpuState, Placement, Why};
use crate::strings;
use crate::theme;

/// The settings the panel edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowId {
    UiLanguage,
    AudioLanguage,
    SubtitleLanguage,
    SubtitleMode,
    RememberPosition,
    HardwareDecoding,
    WindowSize,
    SeekStep,
    VolumeStep,
    SubtitleSize,
    SubtitleBackground,
    /// The model that recognizes the speech of generated subtitles.
    SpeechModel,
    /// The graphics card the translation and the recognition use (shown, not chosen).
    GraphicsCard,
    /// The model that translates the subtitles.
    TranslationModel,
    /// The check of the processor for translating without a graphics card, with its button.
    ProcessorCheck,
    /// Translate the subtitles by itself when they are in another language.
    TranslateAuto,
    /// The space the speech models use, with the button that deletes them.
    SpeechSpace,
    RememberRecent,
    ClearerDialogue,
    CastQuality,
}

impl RowId {
    /// The title of the group this row opens, if it is the first of one.
    pub fn heading(self) -> Option<strings::Key> {
        match self {
            Self::RememberPosition => Some(strings::Key::MenuPlayback),
            Self::AudioLanguage => Some(strings::Key::MenuAudio),
            Self::SubtitleLanguage => Some(strings::Key::MenuSubtitles),
            Self::UiLanguage => Some(strings::Key::ShortcutsWindow),
            _ => None,
        }
    }

    /// Space the group title takes above the row.
    pub fn heading_height(self) -> f32 {
        if self.heading().is_some() {
            theme::SETTINGS_HEADING_H
        } else {
            0.0
        }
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
    },
    Switch {
        on: bool,
    },
    /// A value that only informs: nothing to choose or press.
    Info {
        value: String,
    },
    /// A value with a button next to it that does something instead of choosing.
    Action {
        value: String,
        button: &'static str,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: RowId,
    pub label: &'static str,
    pub hint: Option<&'static str>,
    /// Lines under the control that say what the hardware allows (several, one per line).
    pub detail: Option<String>,
    /// Options that cannot be chosen now (a segment, or the button of an action row), by position.
    pub disabled: Vec<bool>,
    pub control: Control,
}

impl Row {
    pub fn option_count(&self) -> usize {
        match &self.control {
            Control::Stepper { options, .. } | Control::Segmented { options, .. } => options.len(),
            Control::Switch { .. } | Control::Action { .. } => 2,
            Control::Info { .. } => 1,
        }
    }

    /// The option `index` cannot be chosen now.
    pub fn is_disabled(&self, index: usize) -> bool {
        self.disabled.get(index).copied().unwrap_or(false)
    }

    /// The row only informs: the keyboard skips it.
    pub fn is_info(&self) -> bool {
        matches!(self.control, Control::Info { .. })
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
            Control::Stepper { options, selected } | Control::Segmented { options, selected } => {
                options.get(*selected).cloned().unwrap_or_default()
            }
            Control::Switch { on } => if *on {
                strings::setting_yes()
            } else {
                strings::setting_no()
            }
            .to_string(),
            Control::Action { value, .. } | Control::Info { value } => value.clone(),
        }
    }

    pub fn height(&self) -> f32 {
        let base = if matches!(self.control, Control::Switch { .. }) {
            theme::SETTINGS_SWITCH_ROW_H
        } else {
            theme::SETTINGS_ROW_H
        };
        base + self.detail_height()
    }

    /// Space the detail lines take under the control.
    pub fn detail_height(&self) -> f32 {
        self.detail
            .as_deref()
            .map_or(0.0, |d| DETAIL_LINE_H * detail_lines(d) as f32 + DETAIL_GAP)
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

/// Languages offered for the audio and subtitle preferences (ISO 639-1 codes); their names come
/// from the interface language.
pub const LANGUAGES: [&str; 10] = ["it", "en", "fr", "de", "es", "pt", "ja", "ko", "zh", "ru"];
/// The choices of the model for generated subtitles, in display order.
pub const SPEECH_MODELS: [(ModelChoice, strings::Key); 3] = [
    (ModelChoice::Auto, strings::Key::SpeechModelAuto),
    (ModelChoice::Accurate, strings::Key::SpeechModelAccurate),
    (ModelChoice::Fast, strings::Key::SpeechModelFast),
];
/// The choices of the translation model, in display order.
pub const TRANSLATION_MODELS: [(TranslationChoice, strings::Key); 3] = [
    (TranslationChoice::Auto, strings::Key::TranslationModelAuto),
    (
        TranslationChoice::Light,
        strings::Key::TranslationModelLight,
    ),
    (
        TranslationChoice::Accurate,
        strings::Key::TranslationModelAccurate,
    ),
];
/// Height of one line of a detail text and the gap above it, in dip.
pub const DETAIL_LINE_H: f32 = 17.0;
pub const DETAIL_GAP: f32 = 6.0;
/// How many characters of a detail line fit the width of the panel.
const DETAIL_CHARS: usize = 46;

/// The lines a detail text takes: each of its own lines, wrapped to the width of the panel.
pub fn detail_lines(detail: &str) -> usize {
    detail
        .lines()
        .map(|l| l.chars().count().div_ceil(DETAIL_CHARS).max(1))
        .sum::<usize>()
        .max(1)
}
pub const SEEK_STEPS: [u32; 2] = [5, 10];
pub const VOLUME_STEPS: [u32; 3] = [2, 5, 10];
/// The quality choices of casting to a TV, in the order the row shows them.
const CAST_QUALITIES: [(Quality, strings::Key); 4] = [
    (Quality::Auto, strings::Key::CastQualityAuto),
    (Quality::P1080, strings::Key::CastQuality1080),
    (Quality::P720, strings::Key::CastQuality720),
    (Quality::P2160, strings::Key::CastQuality2160),
];
/// The window-size choices, in the order of the stepper.
const WINDOW_SIZES: [WindowSize; 4] = [
    WindowSize::Half,
    WindowSize::Original,
    WindowSize::Double,
    WindowSize::Custom,
];

fn window_size_label(size: WindowSize) -> &'static str {
    match size {
        WindowSize::Half => strings::window_size_half(),
        WindowSize::Original => strings::window_size_original(),
        WindowSize::Double => strings::window_size_double(),
        WindowSize::Custom => strings::window_size_custom(),
    }
}

const MODES: [SubtitleMode; 3] = [SubtitleMode::Auto, SubtitleMode::Always, SubtitleMode::Off];

/// Choices of a language row (the languages, then "Nessuna") and the one matching `current`
/// (the first preferred language). An unknown current language is listed first.
pub fn language_options(current: Option<&str>) -> (Vec<String>, usize) {
    let mut options: Vec<String> = LANGUAGES
        .iter()
        .map(|c| strings::language_name(c).unwrap_or(c).to_string())
        .collect();
    options.push(strings::no_language().to_string());
    let Some(code) = current
        .map(str::to_ascii_lowercase)
        .filter(|c| !c.is_empty())
    else {
        return (options, LANGUAGES.len());
    };
    if let Some(i) = LANGUAGES.iter().position(|c| *c == code) {
        return (options, i);
    }
    options.insert(
        0,
        strings::language_name(&code).map_or_else(|| code.to_uppercase(), str::to_string),
    );
    (options, 0)
}

/// Preferred-language list after choosing option `index` of a row built by [`language_options`]
/// for `list`: the choice goes first, the other entries stay as fall-backs.
pub fn language_choice(list: &[String], index: usize) -> Vec<String> {
    let first = list.first().map(String::as_str);
    let unknown_first = first.is_some_and(|c| !LANGUAGES.contains(&c));
    let offset = usize::from(unknown_first);
    let mut out: Vec<String> = Vec::new();
    if index >= offset && index - offset < LANGUAGES.len() {
        out.push(LANGUAGES[index - offset].to_string());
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

/// Choices of the interface-language row (Automatic, then every language in its own name) and
/// the one matching `current`. A stored language that matches nothing shows as Automatic.
pub fn ui_language_options(current: Option<&str>) -> (Vec<String>, usize) {
    let mut options = vec![strings::setting_ui_language_auto().to_string()];
    options.extend(
        strings::UI_LANGUAGES
            .iter()
            .map(|(_, name)| (*name).to_string()),
    );
    let selected = current
        .and_then(strings::match_language)
        .and_then(|lang| strings::UI_LANGUAGES.iter().position(|(l, _)| *l == lang))
        .map_or(0, |i| i + 1);
    (options, selected)
}

/// What the Subtitles group shows about the computer: the graphics card, the processor check and
/// what the translation models can do on them.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelsView {
    /// `None` until the hardware has been read.
    pub hardware: Option<Arc<Hardware>>,
    pub cpu: CpuState,
    pub cpu_secs: Option<f64>,
    /// The processor path applies (no card that can translate, processor requirements met), even
    /// after a failed check, so that the user can run it again.
    pub cpu_eligible: bool,
    /// A processor check is running.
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
        ModelsView {
            calibrating,
            ..self
        }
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
            .then(|| {
                saved
                    .filter(|c| c.cpu == hw.cpu.name && c.model == model_id)
                    .map(|c| c.secs)
            })
            .flatten();
        let has_translation_gpu =
            hw.gpu.kind == Gpu::Discrete && hw.gpu.vram >= models::LIGHT_MIN_VRAM;
        ModelsView {
            hardware: Some(hw),
            cpu,
            cpu_secs,
            cpu_eligible: !has_translation_gpu && req.is_ok(),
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
    raw.replace('.', strings::text(strings::Key::DecimalSeparator))
}

fn format_secs_localized(secs: f64) -> String {
    let rounded = (secs * 10.0).round() / 10.0;
    let raw = if (rounded - rounded.round()).abs() < 0.05 {
        format!("{}", rounded.round() as u64)
    } else {
        format!("{rounded:.1}")
    };
    raw.replace('.', strings::text(strings::Key::DecimalSeparator))
}

fn why_reason_text(why: Why) -> String {
    use strings::Key;
    match why {
        Why::NeedsGpu { gib_needed } => strings::text_with(
            Key::TranslationNeedsGpu,
            &[("size", &format_gib_localized(gib_needed))],
        ),
        Why::Cpu(CpuReason::NoAvx2) => strings::text(Key::TranslationCpuNoAvx2).to_string(),
        Why::Cpu(CpuReason::FewProcessors) => {
            strings::text(Key::TranslationCpuFewProcessors).to_string()
        }
        Why::Cpu(CpuReason::LittleRam) => strings::text(Key::TranslationCpuLittleRam).to_string(),
        Why::Cpu(CpuReason::LowFreeRam) => strings::text(Key::TranslationCpuLowFreeRam).to_string(),
        Why::TooSlow => strings::text(Key::TranslationTooSlowReason).to_string(),
    }
}

/// The lines under the translation model row: what each model does here, or why it cannot.
fn translation_model_detail(
    gpu: Gpu,
    vram: u64,
    light: Result<Placement, Why>,
    accurate: Result<Placement, Why>,
) -> String {
    use strings::Key;
    if light.is_ok() && accurate.is_ok() {
        return if gpu == Gpu::Discrete && vram < models::AUTO_ACCURATE_VRAM {
            strings::text(Key::TranslationModelHint8gb).to_string()
        } else {
            strings::text(Key::TranslationModelHintGpu).to_string()
        };
    }
    let mut lines = Vec::new();
    match light {
        Ok(Placement::Gpu) => {
            lines.push(strings::text(Key::TranslationModelHintLightGpu).to_string())
        }
        Ok(Placement::Cpu) => lines.push(strings::text(Key::TranslationModelHintCpu).to_string()),
        Err(why) => lines.push(strings::text_with(
            Key::TranslationModelHintDisabled,
            &[
                ("model", strings::text(Key::TranslationModelLight)),
                ("reason", &why_reason_text(why)),
            ],
        )),
    }
    if let Err(why) = accurate {
        lines.push(strings::text_with(
            Key::TranslationModelHintDisabled,
            &[
                ("model", strings::text(Key::TranslationModelAccurate)),
                ("reason", &why_reason_text(why)),
            ],
        ));
    }
    lines.join("\n")
}

/// The processor check: while it measures the row says so and its button is off; afterwards it
/// shows the result and the button runs the check again.
fn processor_check_row(
    cpu: CpuState,
    cpu_secs: Option<f64>,
    calibrating: bool,
) -> (Control, Vec<bool>) {
    use strings::Key;
    let value = if calibrating {
        strings::text(Key::ProcessorCheckRunning).to_string()
    } else {
        match (cpu, cpu_secs) {
            (CpuState::Passed, Some(secs)) => strings::text_with(
                Key::ProcessorCheckValue,
                &[
                    ("secs", &format_secs_localized(secs)),
                    ("result", strings::text(Key::ProcessorCheckOk)),
                ],
            ),
            (CpuState::TooSlow, Some(secs)) => strings::text_with(
                Key::ProcessorCheckValue,
                &[
                    ("secs", &format_secs_localized(secs)),
                    ("result", strings::text(Key::ProcessorCheckSlow)),
                ],
            ),
            _ => strings::text(Key::ProcessorCheckNever).to_string(),
        }
    };
    (
        Control::Action {
            value,
            button: strings::text(Key::ProcessorCheckRun),
        },
        vec![calibrating],
    )
}

/// The rows for the current settings, with the hardware not read yet.
#[cfg(test)]
pub fn rows_for(s: &Settings, speech_bytes: u64) -> Vec<Row> {
    rows_with(s, speech_bytes, &ModelsView::unknown())
}

/// The rows for the current settings; `speech_bytes` is the space the speech models use.
pub fn rows_with(s: &Settings, speech_bytes: u64, models_view: &ModelsView) -> Vec<Row> {
    let (ui, ui_i) = ui_language_options(s.ui_language.as_deref());
    let (audio, audio_i) = language_options(s.audio_languages.first().map(String::as_str));
    let (subs, subs_i) = language_options(s.subtitle_languages.first().map(String::as_str));
    let segmented =
        |options: Vec<String>, selected: usize| Control::Segmented { options, selected };
    let (speech_selected, speech_disabled, speech_detail) = match &models_view.hardware {
        Some(hw) => {
            let fits = models::speech_accurate_fits(hw.gpu.kind, hw.gpu.vram);
            let effective =
                models::effective_speech_choice(s.speech_model, hw.gpu.kind, hw.gpu.vram);
            (
                SPEECH_MODELS
                    .iter()
                    .position(|(c, _)| *c == effective)
                    .unwrap_or(0),
                vec![false, !fits, false],
                (!fits).then(|| strings::text(strings::Key::SpeechAccurateNeedsGpu).to_string()),
            )
        }
        None => (
            SPEECH_MODELS
                .iter()
                .position(|(c, _)| *c == s.speech_model)
                .unwrap_or(0),
            Vec::new(),
            None,
        ),
    };
    let gpu_value = match &models_view.hardware {
        None => strings::text(strings::Key::GraphicsCardReading).to_string(),
        Some(hw) if hw.gpu.kind == Gpu::Discrete && hw.gpu.vram > 0 && !hw.gpu.name.is_empty() => {
            let gb = ((hw.gpu.vram as f64) / (GIB as f64)).round().max(1.0) as u64;
            strings::text_with(
                strings::Key::GraphicsCardValue,
                &[("name", &hw.gpu.name), ("size", &gb.to_string())],
            )
        }
        Some(_) => strings::text(strings::Key::GraphicsCardNone).to_string(),
    };
    let (tr_selected, tr_disabled, tr_detail) = match &models_view.hardware {
        None => (
            TRANSLATION_MODELS
                .iter()
                .position(|(c, _)| *c == s.translation_choice)
                .unwrap_or(0),
            Vec::new(),
            None,
        ),
        Some(hw) => {
            let cap = Capacity {
                gpu: hw.gpu.kind,
                vram: hw.gpu.vram,
                cpu: models_view.cpu,
            };
            let light = models::availability(TranslationModel::Light, &cap);
            let accurate = models::availability(TranslationModel::Accurate, &cap);
            let effective = models::effective_choice(s.translation_choice, &cap);
            (
                TRANSLATION_MODELS
                    .iter()
                    .position(|(c, _)| *c == effective)
                    .unwrap_or(0),
                vec![false, light.is_err(), accurate.is_err()],
                Some(translation_model_detail(
                    hw.gpu.kind,
                    hw.gpu.vram,
                    light,
                    accurate,
                )),
            )
        }
    };
    [
        // Playback
        Row {
            id: RowId::RememberPosition,
            detail: None,
            disabled: Vec::new(),
            label: strings::setting_remember(),
            hint: Some(strings::setting_remember_hint()),
            control: Control::Switch {
                on: s.remember_position,
            },
        },
        Row {
            id: RowId::RememberRecent,
            detail: None,
            disabled: Vec::new(),
            label: strings::remember_recent(),
            hint: Some(strings::remember_recent_hint()),
            control: Control::Switch {
                on: s.remember_recent,
            },
        },
        Row {
            id: RowId::HardwareDecoding,
            detail: None,
            disabled: Vec::new(),
            label: strings::setting_hwdec(),
            hint: Some(strings::setting_hwdec_hint()),
            control: Control::Switch {
                on: s.hardware_decoding,
            },
        },
        Row {
            id: RowId::SeekStep,
            detail: None,
            disabled: Vec::new(),
            label: strings::setting_seek_step(),
            hint: None,
            control: segmented(
                SEEK_STEPS.iter().map(|v| strings::seek_step(*v)).collect(),
                SEEK_STEPS
                    .iter()
                    .position(|v| *v == s.seek_step_secs)
                    .unwrap_or(0),
            ),
        },
        Row {
            id: RowId::CastQuality,
            detail: None,
            disabled: Vec::new(),
            label: strings::text(strings::Key::SettingCastQuality),
            hint: Some(strings::text(strings::Key::SettingCastQualityHint)),
            control: segmented(
                CAST_QUALITIES
                    .iter()
                    .map(|(_, key)| strings::text(*key).to_string())
                    .collect(),
                CAST_QUALITIES
                    .iter()
                    .position(|(q, _)| *q == s.cast_quality)
                    .unwrap_or(0),
            ),
        },
        // Audio
        Row {
            id: RowId::AudioLanguage,
            detail: None,
            disabled: Vec::new(),
            label: strings::setting_audio_language(),
            hint: None,
            control: Control::Stepper {
                options: audio,
                selected: audio_i,
            },
        },
        Row {
            id: RowId::ClearerDialogue,
            detail: None,
            disabled: Vec::new(),
            label: strings::clearer_dialogue(),
            hint: None,
            control: Control::Switch {
                on: s.clearer_dialogue,
            },
        },
        Row {
            id: RowId::VolumeStep,
            detail: None,
            disabled: Vec::new(),
            label: strings::setting_volume_step(),
            hint: None,
            control: segmented(
                VOLUME_STEPS
                    .iter()
                    .map(|v| strings::volume_step(*v))
                    .collect(),
                VOLUME_STEPS
                    .iter()
                    .position(|v| *v == s.volume_step)
                    .unwrap_or(1),
            ),
        },
        // Subtitles
        Row {
            id: RowId::SubtitleLanguage,
            detail: None,
            disabled: Vec::new(),
            label: strings::setting_subtitle_language(),
            hint: None,
            control: Control::Stepper {
                options: subs,
                selected: subs_i,
            },
        },
        Row {
            id: RowId::SubtitleMode,
            detail: None,
            disabled: Vec::new(),
            label: strings::setting_subtitle_mode(),
            hint: None,
            control: segmented(
                vec![
                    strings::mode_auto().into(),
                    strings::mode_always().into(),
                    strings::mode_never().into(),
                ],
                MODES
                    .iter()
                    .position(|m| *m == s.subtitle_mode)
                    .unwrap_or(0),
            ),
        },
        Row {
            id: RowId::SubtitleSize,
            detail: None,
            disabled: Vec::new(),
            label: strings::subtitle_size(),
            hint: None,
            control: Control::Stepper {
                options: SUBTITLE_SIZES
                    .iter()
                    .map(|(_, key)| strings::text(*key).to_string())
                    .collect(),
                selected: SUBTITLE_SIZES
                    .iter()
                    .position(|(size, _)| *size == s.subtitle_scale)
                    .unwrap_or(1),
            },
        },
        Row {
            id: RowId::SubtitleBackground,
            detail: None,
            disabled: Vec::new(),
            label: strings::subtitle_background(),
            hint: None,
            control: Control::Switch {
                on: s.subtitle_background,
            },
        },
        Row {
            id: RowId::SpeechModel,
            detail: speech_detail,
            disabled: speech_disabled,
            label: strings::text(strings::Key::SettingSpeechModel),
            hint: Some(strings::text(strings::Key::SettingSpeechModelHint)),
            control: segmented(
                SPEECH_MODELS
                    .iter()
                    .map(|(_, key)| strings::text(*key).to_string())
                    .collect(),
                speech_selected,
            ),
        },
        Row {
            id: RowId::GraphicsCard,
            detail: None,
            disabled: Vec::new(),
            label: strings::text(strings::Key::SettingGraphicsCard),
            hint: None,
            control: Control::Info { value: gpu_value },
        },
        Row {
            id: RowId::TranslationModel,
            detail: tr_detail,
            disabled: tr_disabled,
            label: strings::text(strings::Key::SettingTranslationModel),
            hint: None,
            control: segmented(
                TRANSLATION_MODELS
                    .iter()
                    .map(|(_, key)| strings::text(*key).to_string())
                    .collect(),
                tr_selected,
            ),
        },
    ]
    .into_iter()
    .chain(models_view.cpu_eligible.then(|| {
        let (control, disabled) = processor_check_row(
            models_view.cpu,
            models_view.cpu_secs,
            models_view.calibrating,
        );
        Row {
            id: RowId::ProcessorCheck,
            detail: None,
            disabled,
            label: strings::text(strings::Key::SettingProcessorCheck),
            hint: None,
            control,
        }
    }))
    .chain([
        Row {
            id: RowId::TranslateAuto,
            detail: None,
            disabled: Vec::new(),
            label: strings::text(strings::Key::SettingTranslateAuto),
            hint: Some(strings::text(strings::Key::SettingTranslateAutoHint)),
            control: Control::Switch {
                on: s.translate_auto,
            },
        },
        Row {
            id: RowId::SpeechSpace,
            detail: None,
            disabled: Vec::new(),
            label: strings::text(strings::Key::SettingSpeechSpace),
            hint: None,
            control: Control::Action {
                value: strings::text_with(
                    strings::Key::SpeechSpaceValue,
                    &[(
                        "size",
                        &crate::speech::logic::megabytes(speech_bytes).to_string(),
                    )],
                ),
                button: strings::text(strings::Key::SpeechSpaceDelete),
            },
        },
        // Window
        Row {
            id: RowId::UiLanguage,
            detail: None,
            disabled: Vec::new(),
            label: strings::setting_ui_language(),
            hint: None,
            control: Control::Stepper {
                options: ui,
                selected: ui_i,
            },
        },
        Row {
            id: RowId::WindowSize,
            detail: None,
            disabled: Vec::new(),
            label: strings::setting_window_size(),
            hint: Some(strings::setting_window_size_hint()),
            control: Control::Stepper {
                options: WINDOW_SIZES
                    .iter()
                    .map(|size| window_size_label(*size).to_string())
                    .collect(),
                selected: WINDOW_SIZES
                    .iter()
                    .position(|size| *size == s.window_size)
                    .unwrap_or(1),
            },
        },
    ])
    .collect()
}

/// Writes a change into the settings. Returns false when nothing changed.
pub fn apply_change(s: &mut Settings, c: Change) -> bool {
    let before = s.clone();
    match c.row {
        RowId::UiLanguage => {
            s.ui_language = c
                .index
                .checked_sub(1)
                .and_then(|i| strings::UI_LANGUAGES.get(i))
                .map(|(lang, _)| lang.code().to_string());
        }
        RowId::AudioLanguage => s.audio_languages = language_choice(&s.audio_languages, c.index),
        RowId::SubtitleLanguage => {
            s.subtitle_languages = language_choice(&s.subtitle_languages, c.index)
        }
        RowId::SubtitleMode => s.subtitle_mode = MODES.get(c.index).copied().unwrap_or_default(),
        RowId::RememberPosition => s.remember_position = c.index == 1,
        RowId::HardwareDecoding => s.hardware_decoding = c.index == 1,
        RowId::WindowSize => s.window_size = WINDOW_SIZES.get(c.index).copied().unwrap_or_default(),
        RowId::SeekStep => s.seek_step_secs = SEEK_STEPS.get(c.index).copied().unwrap_or(5),
        RowId::VolumeStep => s.volume_step = VOLUME_STEPS.get(c.index).copied().unwrap_or(5),
        RowId::SubtitleSize => {
            s.subtitle_scale = SUBTITLE_SIZES
                .get(c.index)
                .map(|(size, _)| *size)
                .unwrap_or_default()
        }
        RowId::SubtitleBackground => s.subtitle_background = c.index == 1,
        RowId::SpeechModel => {
            s.speech_model = SPEECH_MODELS
                .get(c.index)
                .map(|(choice, _)| *choice)
                .unwrap_or_default()
        }
        // A button, not a setting: the window asks and deletes.
        RowId::TranslationModel => {
            s.translation_choice = TRANSLATION_MODELS
                .get(c.index)
                .map(|(choice, _)| *choice)
                .unwrap_or_default()
        }
        RowId::TranslateAuto => s.translate_auto = c.index == 1,
        // Buttons and information, not settings: the application handles their actions itself.
        RowId::SpeechSpace | RowId::GraphicsCard | RowId::ProcessorCheck => {}
        RowId::RememberRecent => s.remember_recent = c.index == 1,
        RowId::ClearerDialogue => s.clearer_dialogue = c.index == 1,
        RowId::CastQuality => {
            s.cast_quality = CAST_QUALITIES
                .get(c.index)
                .map(|(q, _)| *q)
                .unwrap_or_default()
        }
    }
    *s != before
}

// ---------------------------------------------------------------------------- the panel

/// Space above the footnote, its minimum height (one slot of two lines) and the space below it.
pub const FOOTNOTE_GAP: f32 = 4.0;
pub const FOOTNOTE_H: f32 = 40.0;
const FOOTNOTE_BOTTOM: f32 = 8.0;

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
    /// Measured height of the wrapped footnote in dip; it depends on the language.
    pub footnote_h: f32,
}

impl SettingsPanel {
    pub fn new(rows: Vec<Row>, height: f32) -> SettingsPanel {
        SettingsPanel {
            rows,
            scroll: 0.0,
            height,
            hot: None,
            pressed: None,
            focus: Stop::Row(0),
            focus_visible: false,
            footnote_h: FOOTNOTE_H,
        }
    }

    /// Sets the measured height of the footnote and keeps the scroll position inside the new extent.
    pub fn set_footnote_height(&mut self, height: f32) {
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
    pub(super) fn row_top(&self, i: usize) -> f32 {
        theme::SETTINGS_HEADER_H
            + self.rows[..i]
                .iter()
                .map(|r| r.height() + r.id.heading_height())
                .sum::<f32>()
            + self.rows.get(i).map_or(0.0, |r| r.id.heading_height())
    }

    /// Total height of the rows and the footnote, in dip.
    pub fn content_height(&self) -> f32 {
        self.row_top(self.rows.len()) + FOOTNOTE_GAP + self.footnote_h + FOOTNOTE_BOTTOM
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

#[cfg(test)]
mod tests;
