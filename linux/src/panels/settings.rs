//! The settings panel: model, layout, hit testing and keyboard handling of the overlay on the right
//! edge of the window (the same rows and behaviour as windows/src/panels/settings/settings_panel.rs). It knows
//! nothing about GTK or the player: the controls feed it the current values and apply the
//! [`Change`]s it reports; `panel.rs` draws it.

use lanterna_core::cast::Quality;
use lanterna_core::settings::WindowSize;
use std::sync::Arc;

use lanterna_core::speech::{CpuCheck, ModelChoice, TranslationChoice, TranslationModel};
use lanterna_core::{Settings, SubtitleMode};

use crate::controls::layout::Rect;
use crate::i18n;
use crate::menus::SUBTITLE_SIZES;
use crate::speech::gpu::{GIB, Hardware};
use crate::speech::logic::Gpu;
use crate::speech::models::{self, Capacity, CpuFacts, CpuReason, CpuState, Placement, Why};
use crate::theme;

mod labels;
mod models_view;
mod panel;
mod rows;

pub(crate) use labels::*;
pub(crate) use models_view::*;
pub(crate) use panel::*;
pub(crate) use rows::*;

/// Height of the QR code's frame in the phone remote panel, dip.
pub const QR_HEIGHT: f32 = 164.0;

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
    /// Whether and how the intro, recap, credits and preview chapters are skipped.
    SkipIntro,
    /// Play the next episode by itself after a countdown.
    AutoNextEpisode,
    /// How long a picture stays on screen during a slideshow.
    SlideshowInterval,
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
    /// Save complete generated and translated subtitles next to the video.
    SaveSubtitles,
    /// The space the speech models use, with the button that deletes them.
    SpeechSpace,
    RememberRecent,
    ClearerDialogue,
    /// Send the undecoded sound to a receiver (HDMI or S/PDIF).
    AudioPassthrough,
    CastQuality,
    /// The button of the statistics panel that copies the report.
    StatisticsCopy,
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
    /// The rows of the information panel of a picture, one per fact core reports.
    ImageInfoName,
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
    /// The QR code of the phone remote's pairing link.
    RemoteQr,
    /// The pairing link, with the button that copies it.
    RemoteAddress,
    /// The session code, shown only.
    RemoteCode,
    /// The connected phones, with the button that turns the remote off.
    RemoteStop,
}

/// What the panel in the settings slot shows: the settings, the read-only statistics, the
/// information of a picture or the phone remote session (same rows, scrolling, keyboard and
/// accessibility, without the footnote).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    Settings,
    Statistics,
    ImageInfo,
    Remote,
}

impl PanelKind {
    /// The title of the panel.
    pub fn title(self) -> &'static str {
        match self {
            Self::Settings => i18n::settings_title(),
            Self::Statistics => i18n::text(i18n::Key::StatisticsTitle),
            Self::ImageInfo => i18n::text(i18n::Key::ImageInfo),
            Self::Remote => i18n::text(i18n::Key::RemoteTitle),
        }
    }

    /// Whether the rows are followed by the settings footnote.
    pub fn has_footnote(self) -> bool {
        self == Self::Settings
    }
}

impl RowId {
    /// The title of the group this row opens, if it is the first of one.
    pub fn heading(self) -> Option<i18n::Key> {
        match self {
            Self::RememberPosition => Some(i18n::Key::MenuPlayback),
            Self::AudioLanguage => Some(i18n::Key::MenuAudio),
            Self::SubtitleLanguage => Some(i18n::Key::MenuSubtitles),
            Self::UiLanguage => Some(i18n::Key::ShortcutsWindow),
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
    /// A read-only row: a label with its value.
    pub fn info(id: RowId, label: &'static str, value: String) -> Row {
        Row {
            id,
            label,
            hint: None,
            detail: None,
            disabled: Vec::new(),
            control: Control::Info { value },
        }
    }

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
                i18n::setting_yes()
            } else {
                i18n::setting_no()
            }
            .to_string(),
            Control::Action { value, .. } | Control::Info { value } => value.clone(),
        }
    }

    pub fn height(&self) -> f32 {
        if self.id == RowId::RemoteQr {
            return theme::SETTINGS_ROW_H - theme::SETTINGS_CONTROL_H + QR_HEIGHT;
        }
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

/// Writes a change into the settings. Returns false when nothing changed.
pub fn apply_change(s: &mut Settings, c: Change) -> bool {
    let before = s.clone();
    match c.row {
        RowId::UiLanguage => {
            s.ui_language = c
                .index
                .checked_sub(1)
                .and_then(|i| i18n::UI_LANGUAGES.get(i))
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
        RowId::SkipIntro => {
            s.skip_intro = SKIP_MODES
                .get(c.index)
                .map(|(mode, _)| *mode)
                .unwrap_or_default()
        }
        RowId::AutoNextEpisode => s.auto_next_episode = c.index == 1,
        RowId::SlideshowInterval => {
            let (values, _) = slideshow_interval_values(s.slideshow_interval_secs);
            if let Some(&secs) = values.get(c.index) {
                s.slideshow_interval_secs = secs;
            }
        }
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
        RowId::SaveSubtitles => s.save_subtitles_next_to_video = c.index == 1,
        // Buttons and information, not settings: the application handles their actions itself.
        RowId::SpeechSpace | RowId::GraphicsCard | RowId::ProcessorCheck => {}
        RowId::StatisticsCopy
        | RowId::StatisticsSource
        | RowId::StatisticsContainer
        | RowId::StatisticsVideoCodec
        | RowId::StatisticsAudioCodec
        | RowId::StatisticsResolution
        | RowId::StatisticsFps
        | RowId::StatisticsHdr
        | RowId::StatisticsDolbyVision
        | RowId::StatisticsBitrate
        | RowId::StatisticsHwdec
        | RowId::StatisticsDecoderDropped
        | RowId::StatisticsOutputDropped
        | RowId::StatisticsAvSync
        | RowId::StatisticsAudioOutput
        | RowId::ImageInfoName
        | RowId::ImageInfoFormat
        | RowId::ImageInfoSize
        | RowId::ImageInfoFileSize
        | RowId::ImageInfoFrames
        | RowId::ImageInfoTaken
        | RowId::ImageInfoCamera
        | RowId::ImageInfoLens
        | RowId::ImageInfoExposure
        | RowId::ImageInfoFocal
        | RowId::ImageInfoLocation
        | RowId::ImageInfoTriangles
        | RowId::ImageInfoVertices
        | RowId::ImageInfoParts
        | RowId::ImageInfoTextures
        | RowId::ImageInfoMissingFiles
        | RowId::RemoteQr
        | RowId::RemoteAddress
        | RowId::RemoteCode
        | RowId::RemoteStop => {}
        RowId::RememberRecent => s.remember_recent = c.index == 1,
        RowId::ClearerDialogue => s.clearer_dialogue = c.index == 1,
        RowId::AudioPassthrough => s.audio_passthrough = c.index == 1,
        RowId::CastQuality => {
            s.cast_quality = CAST_QUALITIES
                .get(c.index)
                .map(|(q, _)| *q)
                .unwrap_or_default()
        }
    }
    *s != before
}

pub(crate) mod draw;
pub(crate) mod options;
#[cfg(test)]
mod tests;
pub(crate) mod video_ui;
