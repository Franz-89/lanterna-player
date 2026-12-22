//! Builds the settings rows from the settings and applies a change back to them.

use super::model::Change;
use super::model::Control;
use super::model::Row;
use super::model::RowId;
use super::models_view::ModelsView;
use super::models_view::UpdateCheckStatus;
use super::models_view::format_secs_localized;
use super::models_view::translation_model_detail;
use super::values::CAST_QUALITIES;
use super::values::MODES;
use super::values::SEEK_STEPS;
use super::values::SKIP_MODES;
use super::values::SPEECH_MODELS;
use super::values::TRANSLATION_MODELS;
use super::values::VOLUME_STEPS;
use super::values::WINDOW_SIZES;
use super::values::language_choice;
use super::values::language_options;
use super::values::slideshow_interval_options;
use super::values::slideshow_interval_values;
use super::values::ui_language_index;
use crate::speech::gpu::GIB;
use crate::speech::logic::Gpu;
use crate::speech::models::{self, Capacity, CpuState};
use crate::strings::{self, Key};
use lanterna_core::Settings;
use lanterna_core::speech::TranslationModel;
pub use lanterna_kit::strings::UI_LANGUAGES;

/// The rows for the current settings, with no speech models on the disk, no update check made, and
/// unknown hardware (showing "Checking PC…").
#[cfg(test)]
pub fn rows_for(s: &Settings, auto_update: bool) -> Vec<Row> {
    rows_with(
        s,
        auto_update,
        0,
        &UpdateCheckStatus::Idle,
        &ModelsView::unknown(),
    )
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
    let (slideshow_intervals, slideshow_i) = slideshow_interval_options(s.slideshow_interval_secs);
    let segmented = |options: Vec<String>, selected: usize| Control::Segmented {
        options,
        selected,
        disabled: Vec::new(),
        stored: None,
    };

    let (speech_selected, speech_disabled, speech_detail) = match &models.hardware {
        Some(hw) => {
            let accurate_ok = models::speech_accurate_fits(hw.gpu.kind, hw.gpu.vram);
            let effective =
                models::effective_speech_choice(s.speech_model, hw.gpu.kind, hw.gpu.vram);
            let sel = SPEECH_MODELS
                .iter()
                .position(|(c, _)| *c == effective)
                .unwrap_or(0);
            let detail =
                (!accurate_ok).then(|| strings::text(Key::SpeechAccurateNeedsGpu).to_string());
            (sel, vec![false, !accurate_ok, false], detail)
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

    let gpu_value = match &models.hardware {
        None => strings::text(Key::GraphicsCardReading).to_string(),
        Some(hw) if hw.gpu.kind == Gpu::Discrete && hw.gpu.vram > 0 && !hw.gpu.name.is_empty() => {
            let gb = ((hw.gpu.vram as f64) / (GIB as f64)).round().max(1.0) as u64;
            strings::text_with(
                Key::GraphicsCardValue,
                &[("name", &hw.gpu.name), ("size", &gb.to_string())],
            )
        }
        Some(_) => strings::text(Key::GraphicsCardNone).to_string(),
    };

    let (tr_selected, tr_disabled, tr_detail) = match &models.hardware {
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
                cpu: models.cpu,
            };
            let light_avail = models::availability(TranslationModel::Light, &cap);
            let accurate_avail = models::availability(TranslationModel::Accurate, &cap);
            let effective = models::effective_choice(s.translation_choice, &cap);
            let sel = TRANSLATION_MODELS
                .iter()
                .position(|(c, _)| *c == effective)
                .unwrap_or(0);
            let disabled = vec![false, light_avail.is_err(), accurate_avail.is_err()];
            let detail =
                translation_model_detail(hw.gpu.kind, hw.gpu.vram, light_avail, accurate_avail);
            (sel, disabled, Some(detail))
        }
    };

    let mut rows = vec![
        Row {
            id: RowId::RememberPosition,
            label: strings::setting_remember(),
            hint: Some(strings::setting_remember_hint()),
            detail: None,
            control: Control::Switch {
                on: s.remember_position,
            },
        },
        Row {
            id: RowId::RememberRecent,
            label: strings::text(Key::RememberRecent),
            hint: Some(strings::text(Key::RememberRecentHint)),
            detail: None,
            control: Control::Switch {
                on: s.remember_recent,
            },
        },
        Row {
            id: RowId::HardwareDecoding,
            label: strings::setting_hwdec(),
            hint: Some(strings::setting_hwdec_hint()),
            detail: None,
            control: Control::Switch {
                on: s.hardware_decoding,
            },
        },
        Row {
            id: RowId::SeekStep,
            label: strings::setting_seek_step(),
            hint: None,
            detail: None,
            control: segmented(
                SEEK_STEPS.into_iter().map(strings::seek_step).collect(),
                SEEK_STEPS
                    .iter()
                    .position(|v| *v == s.seek_step_secs)
                    .unwrap_or(0),
            ),
        },
        Row {
            id: RowId::SkipIntro,
            label: strings::text(Key::SettingSkipIntro),
            hint: Some(strings::text(Key::SettingSkipIntroHint)),
            detail: None,
            control: segmented(
                SKIP_MODES
                    .iter()
                    .map(|(_, key)| strings::text(*key).to_string())
                    .collect(),
                SKIP_MODES
                    .iter()
                    .position(|(mode, _)| *mode == s.skip_intro)
                    .unwrap_or(0),
            ),
        },
        Row {
            id: RowId::AutoNextEpisode,
            label: strings::text(Key::SettingAutoNext),
            hint: Some(strings::text(Key::SettingAutoNextHint)),
            detail: None,
            control: Control::Switch {
                on: s.auto_next_episode,
            },
        },
        Row {
            id: RowId::SlideshowInterval,
            label: strings::text(Key::SettingSlideshowInterval),
            hint: None,
            detail: None,
            control: Control::Stepper {
                options: slideshow_intervals,
                selected: slideshow_i,
            },
        },
        Row {
            id: RowId::CastQuality,
            label: strings::text(Key::SettingCastQuality),
            hint: Some(strings::text(Key::SettingCastQualityHint)),
            detail: None,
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
        Row {
            id: RowId::AudioLanguage,
            label: strings::setting_audio_language(),
            hint: None,
            detail: None,
            control: Control::Stepper {
                options: audio,
                selected: audio_i,
            },
        },
        Row {
            id: RowId::ClearerDialogue,
            label: strings::text(Key::ClearerDialogue),
            hint: None,
            detail: None,
            control: Control::Switch {
                on: s.clearer_dialogue,
            },
        },
        Row {
            id: RowId::AudioPassthrough,
            label: strings::text(Key::SettingPassthrough),
            hint: Some(strings::text(Key::SettingPassthroughHint)),
            detail: None,
            control: Control::Switch {
                on: s.audio_passthrough,
            },
        },
        Row {
            id: RowId::VolumeStep,
            label: strings::setting_volume_step(),
            hint: None,
            detail: None,
            control: segmented(
                VOLUME_STEPS.into_iter().map(strings::volume_step).collect(),
                VOLUME_STEPS
                    .iter()
                    .position(|v| *v == s.volume_step)
                    .unwrap_or(1),
            ),
        },
        Row {
            id: RowId::SubtitleLanguage,
            label: strings::setting_subtitle_language(),
            hint: None,
            detail: None,
            control: Control::Stepper {
                options: subs,
                selected: subs_i,
            },
        },
        Row {
            id: RowId::SubtitleMode,
            label: strings::setting_subtitle_mode(),
            hint: None,
            detail: None,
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
            label: strings::text(Key::SubtitleSize),
            hint: None,
            detail: None,
            control: Control::Stepper {
                options: crate::menus::menu::SUBTITLE_SIZES
                    .iter()
                    .map(|(_, id)| crate::input::text_of(id).into())
                    .collect(),
                selected: crate::menus::menu::SUBTITLE_SIZES
                    .iter()
                    .position(|(size, _)| *size == s.subtitle_scale)
                    .unwrap_or(1),
            },
        },
        Row {
            id: RowId::SubtitleBackground,
            label: strings::text(Key::SubtitleBackground),
            hint: None,
            detail: None,
            control: Control::Switch {
                on: s.subtitle_background,
            },
        },
        Row {
            id: RowId::SpeechModel,
            label: strings::text(Key::SettingSpeechModel),
            hint: Some(strings::text(Key::SettingSpeechModelHint)),
            detail: speech_detail,
            control: Control::Segmented {
                options: SPEECH_MODELS
                    .iter()
                    .map(|(_, key)| strings::text(*key).to_string())
                    .collect(),
                selected: speech_selected,
                disabled: speech_disabled,
                stored: SPEECH_MODELS
                    .iter()
                    .position(|(c, _)| *c == s.speech_model)
                    .filter(|&i| i != speech_selected),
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
                options: TRANSLATION_MODELS
                    .iter()
                    .map(|(_, key)| strings::text(*key).to_string())
                    .collect(),
                selected: tr_selected,
                disabled: tr_disabled,
                stored: TRANSLATION_MODELS
                    .iter()
                    .position(|(c, _)| *c == s.translation_choice)
                    .filter(|&i| i != tr_selected),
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
            control: Control::Switch {
                on: s.translate_auto,
            },
        },
        Row {
            id: RowId::SaveSubtitles,
            label: strings::text(Key::SettingSaveSubtitles),
            hint: Some(strings::text(Key::SettingSaveSubtitlesHint)),
            detail: None,
            control: Control::Switch {
                on: s.save_subtitles_next_to_video,
            },
        },
        Row {
            id: RowId::SpeechSpace,
            label: strings::text(Key::SettingSpeechSpace),
            hint: None,
            detail: None,
            control: Control::Action {
                value: strings::text_with(
                    Key::SpeechSpaceValue,
                    &[(
                        "size",
                        &crate::speech::logic::megabytes(speech_bytes).to_string(),
                    )],
                ),
                button: strings::text(Key::SpeechSpaceDelete),
                enabled: true,
            },
        },
        Row {
            id: RowId::UiLanguage,
            label: strings::text(Key::SettingUiLanguage),
            hint: None,
            detail: None,
            control: Control::Stepper {
                options: languages,
                selected: ui_language_index(s.ui_language.as_deref()),
            },
        },
        Row {
            id: RowId::WindowSize,
            label: strings::setting_window_size(),
            hint: Some(strings::setting_window_size_hint()),
            detail: None,
            control: Control::Stepper {
                options: WINDOW_SIZES
                    .iter()
                    .map(|(_, label)| label().into())
                    .collect(),
                selected: WINDOW_SIZES
                    .iter()
                    .position(|(size, _)| *size == s.window_size)
                    .unwrap_or(1),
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
            control: Control::Action {
                value: update_check.text(),
                button: strings::text(Key::UpdateCheckNow),
                enabled: true,
            },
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
    Control::Action {
        value,
        button: strings::text(Key::ProcessorCheckRun),
        enabled: !calibrating,
    }
}

/// Writes a change into the settings. Returns false when nothing changed.
pub fn apply_change(s: &mut Settings, c: Change) -> bool {
    let before = s.clone();
    match c.row {
        RowId::UiLanguage => match c.index.checked_sub(1) {
            None => s.ui_language = None,
            Some(index) if let Some((lang, _)) = UI_LANGUAGES.get(index) => {
                s.ui_language = Some(lang.code().to_string())
            }
            _ => return false,
        },
        RowId::AudioLanguage => s.audio_languages = language_choice(&s.audio_languages, c.index),
        RowId::SubtitleLanguage => {
            s.subtitle_languages = language_choice(&s.subtitle_languages, c.index)
        }
        RowId::SubtitleMode => s.subtitle_mode = MODES.get(c.index).copied().unwrap_or_default(),
        RowId::RememberPosition => s.remember_position = c.index == 1,
        RowId::HardwareDecoding => s.hardware_decoding = c.index == 1,
        RowId::WindowSize => {
            s.window_size = WINDOW_SIZES
                .get(c.index)
                .map(|(size, _)| *size)
                .unwrap_or_default()
        }
        RowId::SeekStep => s.seek_step_secs = SEEK_STEPS.get(c.index).copied().unwrap_or(5),
        RowId::VolumeStep => s.volume_step = VOLUME_STEPS.get(c.index).copied().unwrap_or(5),
        RowId::AutoUpdate => s.auto_update = Some(c.index == 1),
        RowId::CastQuality => {
            s.cast_quality = CAST_QUALITIES
                .get(c.index)
                .map(|(q, _)| *q)
                .unwrap_or_default()
        }
        RowId::SubtitleSize => {
            s.subtitle_scale = crate::menus::menu::SUBTITLE_SIZES
                .get(c.index)
                .map(|(size, _)| *size)
                .unwrap_or_default()
        }
        RowId::SubtitleBackground => s.subtitle_background = c.index == 1,
        RowId::RememberRecent => s.remember_recent = c.index == 1,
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
        RowId::ClearerDialogue => s.clearer_dialogue = c.index == 1,
        RowId::AudioPassthrough => s.audio_passthrough = c.index == 1,
        RowId::SpeechModel => {
            s.speech_model = SPEECH_MODELS
                .get(c.index)
                .map(|(choice, _)| *choice)
                .unwrap_or_default()
        }
        RowId::TranslationModel => {
            s.translation_choice = TRANSLATION_MODELS
                .get(c.index)
                .map(|(choice, _)| *choice)
                .unwrap_or_default()
        }
        RowId::TranslateAuto => s.translate_auto = c.index == 1,
        RowId::SaveSubtitles => s.save_subtitles_next_to_video = c.index == 1,
        // Buttons and info rows, not settings: the application handles their actions directly.
        _ => {}
    }
    *s != before
}
