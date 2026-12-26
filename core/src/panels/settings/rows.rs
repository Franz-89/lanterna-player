//! The rows of the settings, and the change of the settings a choice makes.

use super::super::text::{fill, language_name, say};
use super::{Change, Control, ModelFacts, Row, RowId};
use crate::cast::Quality;
use crate::common::messages;
use crate::input::Texts;
use crate::media::tracks::{apply_preferred_language, preferred_language_options};
use crate::menu::SUBTITLE_SIZES;
use crate::settings::choices::{
    CAST_QUALITIES, SEEK_STEPS, SKIP_MODES, SPEECH_MODELS, SUBTITLE_MODES, TRANSLATION_MODELS,
    VOLUME_STEPS, WINDOW_SIZES, slideshow_choices,
};
use crate::settings::ui_language::{UI_LANGUAGES, match_ui_language};
use crate::settings::{Settings, SkipMode, SubtitleMode, WindowSize};
use crate::speech::catalog::megabytes;
use crate::speech::{ModelChoice, TranslationChoice};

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
    /// What the row says; `running` is the version that runs.
    pub fn text(&self, running: &str, text: Texts) -> String {
        let (id, version) = match self {
            Self::Idle => ("update_check_idle", running),
            Self::Running => ("update_check_running", ""),
            Self::Latest => ("update_check_latest", running),
            Self::Ready(version) => ("update_check_ready", version.as_str()),
            Self::Failed => ("update_check_failed", ""),
        };
        fill(text, id, &[("version", version)])
    }
}

/// What an app that updates itself shows.
#[derive(Debug, Clone, Copy)]
pub struct Updates<'a> {
    pub automatic: bool,
    pub check: &'a UpdateCheckStatus,
    /// The version that runs.
    pub version: &'a str,
}

/// What the rows say besides the settings.
#[derive(Debug, Clone, Copy)]
pub struct SettingsFacts<'a> {
    /// What the speech models use on the disk.
    pub speech_bytes: u64,
    pub models: &'a ModelFacts,
    /// `None` when the system updates the app.
    pub updates: Option<Updates<'a>>,
    /// The app may write files next to the videos. A sandbox that may not would only promise a file that never comes,
    /// so the row says so instead of offering it.
    pub saves_beside_videos: bool,
}

fn cast_quality_id(quality: Quality) -> &'static str {
    match quality {
        Quality::Auto => "cast_quality_auto",
        Quality::P1080 => "cast_quality_1080",
        Quality::P720 => "cast_quality_720",
        Quality::P2160 => "cast_quality_2160",
    }
}

fn skip_mode_id(mode: SkipMode) -> &'static str {
    match mode {
        SkipMode::Ask => "skip_mode_ask",
        SkipMode::Auto => "skip_mode_auto",
        SkipMode::Never => "skip_mode_never",
    }
}

fn subtitle_mode_id(mode: SubtitleMode) -> &'static str {
    match mode {
        SubtitleMode::Auto => "mode_auto",
        SubtitleMode::Always => "mode_always",
        SubtitleMode::Off => "mode_never",
    }
}

fn window_size_id(size: WindowSize) -> &'static str {
    match size {
        WindowSize::Half => "window_size_half",
        WindowSize::Original => "window_size_original",
        WindowSize::Double => "window_size_double",
        WindowSize::Custom => "window_size_custom",
    }
}

fn speech_model_id(model: ModelChoice) -> &'static str {
    match model {
        ModelChoice::Auto => "speech_model_auto",
        ModelChoice::Accurate => "speech_model_accurate",
        ModelChoice::Fast => "speech_model_fast",
    }
}

fn translation_model_id(model: TranslationChoice) -> &'static str {
    match model {
        TranslationChoice::Auto => "translation_model_auto",
        TranslationChoice::Light => "translation_model_light",
        TranslationChoice::Accurate => "translation_model_accurate",
    }
}

fn index_of<T: PartialEq>(values: &[T], value: &T) -> Option<usize> {
    values.iter().position(|v| v == value)
}

fn segmented(options: Vec<String>, selected: usize) -> Control {
    Control::Segmented {
        options,
        selected,
        disabled: Vec::new(),
        stored: None,
    }
}

/// A choice between models, some of which `can` not run here: a saved one that cannot shows as the first, Automatic.
fn model_choice<T: PartialEq>(
    models: &[T],
    saved: &T,
    can: impl Fn(&T) -> bool,
    label: impl Fn(&T) -> String,
) -> Control {
    let stored = index_of(models, saved);
    let shown = stored.filter(|_| can(saved)).unwrap_or(0);
    Control::Segmented {
        options: models.iter().map(label).collect(),
        selected: shown,
        disabled: models.iter().map(|m| !can(m)).collect(),
        stored: stored.filter(|&i| i != shown),
    }
}

/// Choices of a language row (the languages, then none) and the one matching the first preferred language, which is
/// listed first when it is not one of them.
fn language_row(preferred: &[String], text: Texts) -> Control {
    let known = preferred_language_options(preferred.first().map(String::as_str));
    let names = known.codes.iter().map(|code| language_name(text, code));
    Control::Stepper {
        options: names.chain([text("no_language").to_owned()]).collect(),
        selected: known.selected,
    }
}

/// Automatic, then every interface language in its own name. A stored language that matches nothing shows as
/// Automatic.
fn ui_language_row(stored: Option<&str>, text: Texts) -> Control {
    let codes = UI_LANGUAGES.map(|(code, _)| code);
    let selected = stored
        .and_then(|tag| match_ui_language(tag, &codes))
        .and_then(|code| index_of(&codes, &code));
    let names = UI_LANGUAGES.iter().map(|(_, name)| *name);
    Control::Stepper {
        options: std::iter::once(text("setting_ui_language_auto"))
            .chain(names)
            .map(str::to_owned)
            .collect(),
        selected: selected.map_or(0, |i| i + 1),
    }
}

/// The rows for the current settings in their groups: Playback, Audio, Subtitles, Window.
pub fn settings_rows(s: &Settings, facts: &SettingsFacts, text: Texts) -> Vec<Row> {
    let models = facts.models;
    let row = |id, label, control| Row::new(id, text(label), control);
    let hinted = |id, label, hint, control| Row {
        hint: Some(text(hint)),
        ..Row::new(id, text(label), control)
    };
    let switch = |on| Control::Switch { on };
    let words = |ids: &[&'static str]| -> Vec<String> {
        ids.iter().map(|id| text(id).to_owned()).collect()
    };
    let seconds = |secs: &u32| say(text, |t| messages::seek_step(t, *secs));
    let (intervals, interval) = slideshow_choices(s.slideshow_interval_secs);

    let mut rows = vec![
        hinted(
            RowId::RememberPosition,
            "setting_remember",
            "setting_remember_hint",
            switch(s.remember_position),
        ),
        hinted(
            RowId::RememberRecent,
            "remember_recent",
            "remember_recent_hint",
            switch(s.remember_recent),
        ),
        hinted(
            RowId::HardwareDecoding,
            "setting_hwdec",
            "setting_hwdec_hint",
            switch(s.hardware_decoding),
        ),
        row(
            RowId::SeekStep,
            "setting_seek_step",
            segmented(
                SEEK_STEPS.iter().map(seconds).collect(),
                index_of(&SEEK_STEPS, &s.seek_step_secs).unwrap_or(0),
            ),
        ),
        hinted(
            RowId::SkipIntro,
            "setting_skip_intro",
            "setting_skip_intro_hint",
            segmented(
                words(&SKIP_MODES.map(skip_mode_id)),
                index_of(&SKIP_MODES, &s.skip_intro).unwrap_or(0),
            ),
        ),
        hinted(
            RowId::AutoNextEpisode,
            "setting_auto_next",
            "setting_auto_next_hint",
            switch(s.auto_next_episode),
        ),
        row(
            RowId::SlideshowInterval,
            "setting_slideshow_interval",
            Control::Stepper {
                options: intervals.iter().map(seconds).collect(),
                selected: interval,
            },
        ),
        hinted(
            RowId::CastAutoSearch,
            "setting_cast_auto_search",
            "setting_cast_auto_search_hint",
            switch(s.cast_auto_search),
        ),
        hinted(
            RowId::CastQuality,
            "setting_cast_quality",
            "setting_cast_quality_hint",
            segmented(
                words(&CAST_QUALITIES.map(cast_quality_id)),
                index_of(&CAST_QUALITIES, &s.cast_quality).unwrap_or(0),
            ),
        ),
        row(
            RowId::AudioLanguage,
            "setting_audio_language",
            language_row(&s.audio_languages, text),
        ),
        row(
            RowId::ClearerDialogue,
            "clearer_dialogue",
            switch(s.clearer_dialogue),
        ),
        hinted(
            RowId::AudioPassthrough,
            "setting_passthrough",
            "setting_passthrough_hint",
            switch(s.audio_passthrough),
        ),
        row(
            RowId::VolumeStep,
            "setting_volume_step",
            segmented(
                VOLUME_STEPS
                    .iter()
                    .map(|v| say(text, |t| messages::volume_step(t, *v)))
                    .collect(),
                index_of(&VOLUME_STEPS, &s.volume_step).unwrap_or(1),
            ),
        ),
        row(
            RowId::SubtitleLanguage,
            "setting_subtitle_language",
            language_row(&s.subtitle_languages, text),
        ),
        row(
            RowId::SubtitleMode,
            "setting_subtitle_mode",
            segmented(
                words(&SUBTITLE_MODES.map(subtitle_mode_id)),
                index_of(&SUBTITLE_MODES, &s.subtitle_mode).unwrap_or(0),
            ),
        ),
        row(
            RowId::SubtitleSize,
            "subtitle_size",
            Control::Stepper {
                options: words(&SUBTITLE_SIZES.map(|(_, id)| id)),
                selected: index_of(&SUBTITLE_SIZES.map(|(size, _)| size), &s.subtitle_scale)
                    .unwrap_or(1),
            },
        ),
        row(
            RowId::SubtitleBackground,
            "subtitle_background",
            switch(s.subtitle_background),
        ),
        Row {
            detail: (!models.accurate_speech).then(|| text("speech_accurate_needs_gpu").to_owned()),
            ..hinted(
                RowId::SpeechModel,
                "setting_speech_model",
                "setting_speech_model_hint",
                model_choice(
                    &SPEECH_MODELS,
                    &s.speech_model,
                    |m| *m != ModelChoice::Accurate || models.accurate_speech,
                    |m| text(speech_model_id(*m)).to_owned(),
                ),
            )
        },
        Row::info(
            RowId::GraphicsCard,
            text("setting_graphics_card"),
            models.graphics_card.clone(),
        ),
        Row {
            detail: models.translation_detail.clone(),
            ..hinted(
                RowId::TranslationModel,
                "setting_translation_model",
                "translation_model_hint_gpu",
                model_choice(
                    &TRANSLATION_MODELS,
                    &s.translation_choice,
                    |m| match m {
                        TranslationChoice::Auto => true,
                        TranslationChoice::Light => models.light,
                        TranslationChoice::Accurate => models.accurate,
                    },
                    |m| text(translation_model_id(*m)).to_owned(),
                ),
            )
        },
    ];
    if let Some(check) = &models.processor_check {
        rows.push(row(
            RowId::ProcessorCheck,
            "setting_processor_check",
            Control::Action {
                value: check.value.clone(),
                button: text("processor_check_run"),
                enabled: !check.running,
            },
        ));
    }
    rows.extend([
        hinted(
            RowId::TranslateAuto,
            "setting_translate_auto",
            "setting_translate_auto_hint",
            switch(s.translate_auto),
        ),
        if facts.saves_beside_videos {
            hinted(
                RowId::SaveSubtitles,
                "setting_save_subtitles",
                "setting_save_subtitles_hint",
                switch(s.save_subtitles_next_to_video),
            )
        } else {
            Row::info(
                RowId::SaveSubtitles,
                text("setting_save_subtitles"),
                text(super::super::SANDBOXED_ID).to_owned(),
            )
        },
        row(
            RowId::SpeechSpace,
            "setting_speech_space",
            Control::Action {
                value: fill(
                    text,
                    "speech_space_value",
                    &[("size", &megabytes(facts.speech_bytes).to_string())],
                ),
                button: text("speech_space_delete"),
                enabled: true,
            },
        ),
        row(
            RowId::UiLanguage,
            "setting_ui_language",
            ui_language_row(s.ui_language.as_deref(), text),
        ),
        hinted(
            RowId::WindowSize,
            "setting_window_size",
            "setting_window_size_hint",
            Control::Stepper {
                options: words(&WINDOW_SIZES.map(window_size_id)),
                selected: index_of(&WINDOW_SIZES, &s.window_size).unwrap_or(1),
            },
        ),
    ]);
    if let Some(updates) = facts.updates {
        rows.extend([
            hinted(
                RowId::AutoUpdate,
                "setting_auto_update",
                "setting_auto_update_hint",
                switch(updates.automatic),
            ),
            row(
                RowId::UpdateCheck,
                "setting_update_check",
                Control::Action {
                    value: updates.check.text(updates.version, text),
                    button: text("update_check_now"),
                    enabled: true,
                },
            ),
        ]);
    }
    rows
}

/// Writes a change into the settings. Returns false when nothing changed: also for the buttons and the rows that only
/// inform, which the app handles itself.
pub fn apply_change(s: &mut Settings, change: Change) -> bool {
    fn pick<T: Copy>(values: &[T], index: usize, into: &mut T) {
        if let Some(value) = values.get(index) {
            *into = *value;
        }
    }
    let before = s.clone();
    let (index, on) = (change.index, change.index == 1);
    match change.row {
        RowId::UiLanguage => match index.checked_sub(1) {
            None => s.ui_language = None,
            Some(i) => {
                if let Some((code, _)) = UI_LANGUAGES.get(i) {
                    s.ui_language = Some((*code).to_owned());
                }
            }
        },
        RowId::AudioLanguage => {
            s.audio_languages = apply_preferred_language(&s.audio_languages, index);
        }
        RowId::SubtitleLanguage => {
            s.subtitle_languages = apply_preferred_language(&s.subtitle_languages, index);
        }
        RowId::SubtitleMode => pick(&SUBTITLE_MODES, index, &mut s.subtitle_mode),
        RowId::WindowSize => pick(&WINDOW_SIZES, index, &mut s.window_size),
        RowId::SeekStep => pick(&SEEK_STEPS, index, &mut s.seek_step_secs),
        RowId::VolumeStep => pick(&VOLUME_STEPS, index, &mut s.volume_step),
        RowId::CastQuality => pick(&CAST_QUALITIES, index, &mut s.cast_quality),
        RowId::SkipIntro => pick(&SKIP_MODES, index, &mut s.skip_intro),
        RowId::SpeechModel => pick(&SPEECH_MODELS, index, &mut s.speech_model),
        RowId::TranslationModel => pick(&TRANSLATION_MODELS, index, &mut s.translation_choice),
        RowId::SubtitleSize => {
            pick(
                &SUBTITLE_SIZES.map(|(size, _)| size),
                index,
                &mut s.subtitle_scale,
            );
        }
        RowId::SlideshowInterval => {
            let (values, _) = slideshow_choices(s.slideshow_interval_secs);
            pick(&values, index, &mut s.slideshow_interval_secs);
        }
        RowId::RememberPosition => s.remember_position = on,
        RowId::HardwareDecoding => s.hardware_decoding = on,
        RowId::AutoUpdate => s.auto_update = Some(on),
        RowId::SubtitleBackground => s.subtitle_background = on,
        RowId::RememberRecent => s.remember_recent = on,
        RowId::CastAutoSearch => s.cast_auto_search = on,
        RowId::AutoNextEpisode => s.auto_next_episode = on,
        RowId::ClearerDialogue => s.clearer_dialogue = on,
        RowId::AudioPassthrough => s.audio_passthrough = on,
        RowId::TranslateAuto => s.translate_auto = on,
        RowId::SaveSubtitles => s.save_subtitles_next_to_video = on,
        _ => {}
    }
    *s != before
}
