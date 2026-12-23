//! The rows of the settings panel and the events it reports.

use super::SettingsPanel;
use crate::strings::{self, Key};
use crate::theme;

/// The settings the panel edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    SaveSubtitles = 110,
    SlideshowInterval = 111,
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
    ImageInfoMissing,
    SkipIntro = 100,
    AutoNextEpisode = 101,
    RemoteQr = 102,
    RemoteStop,
    RemoteAddress,
    RemoteCode,
}

impl RowId {
    pub(crate) fn heading(self) -> Option<Key> {
        match self {
            Self::RememberPosition => Some(Key::MenuPlayback),
            Self::AudioLanguage => Some(Key::MenuAudio),
            Self::SubtitleLanguage => Some(Key::MenuSubtitles),
            Self::UiLanguage => Some(Key::ShortcutsWindow),
            _ => None,
        }
    }

    pub(crate) fn heading_height(self) -> f32 {
        if self.heading().is_some() { 30.0 } else { 0.0 }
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
        disabled: Vec<bool>,
        /// The saved choice when it differs from the one shown (a saved model the hardware cannot
        /// run shows as Automatic). Choosing the shown option then still counts as a change, so
        /// the user can replace the saved value.
        stored: Option<usize>,
    },
    Switch {
        on: bool,
    },
    /// A value with a button next to it that does something instead of choosing. A button that is
    /// not `enabled` is greyed, takes no click and is reported not enabled to accessibility.
    Action {
        value: String,
        button: &'static str,
        enabled: bool,
    },
    /// Read-only informative row without interactive controls.
    Info {
        value: String,
    },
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
    /// A read-only row: a label with its value under it.
    pub fn info(id: RowId, label: &'static str, value: String) -> Row {
        Row {
            id,
            label,
            hint: None,
            detail: None,
            control: Control::Info { value },
        }
    }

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
            Control::Stepper { options, selected }
            | Control::Segmented {
                options, selected, ..
            } => options.get(*selected).cloned().unwrap_or_default(),
            Control::Switch { on } => {
                strings::text(if *on { Key::SettingYes } else { Key::SettingNo }).to_string()
            }
            Control::Action { value, .. } | Control::Info { value } => value.clone(),
        }
    }

    pub(crate) fn info_value_height(&self) -> f32 {
        if self.id == RowId::RemoteQr {
            return crate::phone_remote::panel::QR_HEIGHT;
        }
        match &self.control {
            Control::Info { value } if !value.is_empty() => {
                measure_note_height(value, SettingsPanel::inner_w())
            }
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

/// Remembers measured text heights so a hit test or a repaint, which ask for the height of every
/// row, build a DirectWrite layout only the first time a text is seen at a given width and
/// language. The key holds the text, the width and the language, so a changed text, width or
/// language is measured again; heights are in dip, so the display scale does not matter.
#[derive(Default)]
pub(super) struct HeightCache {
    lang: Option<crate::strings::Lang>,
    /// Width (bit pattern) -> text -> measured height.
    heights: std::collections::HashMap<u32, std::collections::HashMap<String, f32>>,
    len: usize,
}

impl HeightCache {
    /// Progress texts change often; past this many entries the cache starts over.
    const MAX_ENTRIES: usize = 512;

    pub(super) fn get_or_measure(
        &mut self,
        lang: crate::strings::Lang,
        text: &str,
        width: f32,
        measure: impl FnOnce() -> f32,
    ) -> f32 {
        if self.lang != Some(lang) || self.len >= Self::MAX_ENTRIES {
            self.heights.clear();
            self.len = 0;
            self.lang = Some(lang);
        }
        let by_text = self.heights.entry(width.to_bits()).or_default();
        if let Some(&h) = by_text.get(text) {
            return h;
        }
        let h = measure();
        by_text.insert(text.to_owned(), h);
        self.len += 1;
        h
    }
}

thread_local! {
    static FONTS: std::cell::RefCell<Option<(crate::strings::Lang, crate::draw::gfx::Fonts)>> =
        const { std::cell::RefCell::new(None) };
    static HEIGHTS: std::cell::RefCell<HeightCache> =
        std::cell::RefCell::new(HeightCache::default());
}

/// Measures wrapped small-note height in dip using DirectWrite (matching [`Canvas`]'s `note_wrap`),
/// falling back to a conservative line estimate if DirectWrite is unavailable. Results are cached
/// per text, width and language.
fn measure_note_height(text: &str, width: f32) -> f32 {
    let lang = strings::language();
    HEIGHTS.with(|cache| {
        cache
            .borrow_mut()
            .get_or_measure(lang, text, width, || measure_uncached(lang, text, width))
    })
}

fn measure_uncached(lang: crate::strings::Lang, text: &str, width: f32) -> f32 {
    let measured = FONTS.with(|cell| {
        let mut slot = cell.borrow_mut();
        if !slot.as_ref().is_some_and(|(cached, _)| *cached == lang) {
            *slot = crate::draw::gfx::Fonts::for_language(lang)
                .ok()
                .map(|f| (lang, f));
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
