//! The rows of the settings panel and the events it reports.

use super::SettingsPanel;
use crate::strings::{self, Key};
use crate::theme;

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

/// Measures wrapped small-note height in dip using DirectWrite (matching [`Canvas`]'s `note_wrap`),
/// falling back to a conservative line estimate if DirectWrite is unavailable.
fn measure_note_height(text: &str, width: f32) -> f32 {
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(crate::strings::Lang, crate::draw::gfx::Fonts)>> =
            const { std::cell::RefCell::new(None) };
    }
    let lang = strings::language();
    let measured = CACHE.with(|cell| {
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
