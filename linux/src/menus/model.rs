//! The names a choice of the menus has as the target of its GTK action.

use lanterna_core::media::sleep::{LADDER, SleepAction, SleepSetting};
use lanterna_core::menu::{Aspect, PROJECTIONS, REPEAT_MODES, SUBTITLE_SIZES};
use lanterna_core::{ProjectionOverride, Repeat, SubtitleSize};

/// The names of [`PROJECTIONS`], in the same order.
const PROJECTION_KEYS: [&str; PROJECTIONS.len()] = ["auto", "on", "on180", "off"];

pub fn projection_key(choice: Option<ProjectionOverride>) -> &'static str {
    PROJECTIONS
        .iter()
        .position(|(mode, _)| *mode == choice)
        .map_or("auto", |i| PROJECTION_KEYS[i])
}

pub fn projection_from_key(key: &str) -> Option<Option<ProjectionOverride>> {
    let at = PROJECTION_KEYS.iter().position(|k| *k == key)?;
    Some(PROJECTIONS[at].0)
}

/// The name of the label of an aspect ratio stands for it.
pub fn aspect_from_key(key: &str) -> Option<Aspect> {
    Aspect::ALL.into_iter().find(|a| a.label_id() == key)
}

/// Stable name of a repeat mode, the target of the repeat action.
pub fn repeat_key(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::Off => "off",
        Repeat::File => "file",
        Repeat::Folder => "folder",
    }
}

pub fn repeat_from_key(key: &str) -> Option<Repeat> {
    REPEAT_MODES
        .iter()
        .map(|(mode, _)| *mode)
        .find(|mode| repeat_key(*mode) == key)
}

/// Stable name of a sleep-timer setting, the target of the sleep-setting action.
pub fn sleep_setting_key(setting: SleepSetting) -> String {
    match setting {
        SleepSetting::Off => "off".into(),
        SleepSetting::Minutes(m) => m.to_string(),
        SleepSetting::EndOfFile => "file".into(),
        SleepSetting::EndOfPlaylist => "playlist".into(),
    }
}

pub fn sleep_setting_from_key(key: &str) -> Option<SleepSetting> {
    LADDER
        .into_iter()
        .find(|setting| sleep_setting_key(*setting) == key)
}

/// Stable name of what the sleep timer does at its end, the target of the sleep-action action.
pub fn sleep_action_key(action: SleepAction) -> &'static str {
    match action {
        SleepAction::Pause => "pause",
        SleepAction::Close => "close",
        SleepAction::Suspend => "suspend",
        SleepAction::Shutdown => "shutdown",
    }
}

pub fn sleep_action_from_key(key: &str) -> Option<SleepAction> {
    SleepAction::ALL
        .into_iter()
        .find(|action| sleep_action_key(*action) == key)
}

/// Stable name of a subtitle size, the target of the size action.
pub fn subtitle_size_key(size: SubtitleSize) -> &'static str {
    match size {
        SubtitleSize::Small => "small",
        SubtitleSize::Normal => "normal",
        SubtitleSize::Large => "large",
        SubtitleSize::ExtraLarge => "extra-large",
    }
}

pub fn subtitle_size_from_key(key: &str) -> Option<SubtitleSize> {
    SUBTITLE_SIZES
        .iter()
        .map(|(size, _)| *size)
        .find(|size| subtitle_size_key(*size) == key)
}
