//! The rows of the settings panel, built from the settings and the state of the speech models.

use super::*;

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
    let (slideshow_intervals, slideshow_i) = slideshow_interval_options(s.slideshow_interval_secs);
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
                (!fits).then(|| i18n::text(i18n::Key::SpeechAccurateNeedsGpu).to_string()),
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
        None => i18n::text(i18n::Key::GraphicsCardReading).to_string(),
        Some(hw) if hw.gpu.kind == Gpu::Discrete && hw.gpu.vram > 0 && !hw.gpu.name.is_empty() => {
            let gb = ((hw.gpu.vram as f64) / (GIB as f64)).round().max(1.0) as u64;
            i18n::text_with(
                i18n::Key::GraphicsCardValue,
                &[("name", &hw.gpu.name), ("size", &gb.to_string())],
            )
        }
        Some(_) => i18n::text(i18n::Key::GraphicsCardNone).to_string(),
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
            label: i18n::setting_remember(),
            hint: Some(i18n::setting_remember_hint()),
            control: Control::Switch {
                on: s.remember_position,
            },
        },
        Row {
            id: RowId::RememberRecent,
            detail: None,
            disabled: Vec::new(),
            label: i18n::remember_recent(),
            hint: Some(i18n::remember_recent_hint()),
            control: Control::Switch {
                on: s.remember_recent,
            },
        },
        Row {
            id: RowId::HardwareDecoding,
            detail: None,
            disabled: Vec::new(),
            label: i18n::setting_hwdec(),
            hint: Some(i18n::setting_hwdec_hint()),
            control: Control::Switch {
                on: s.hardware_decoding,
            },
        },
        Row {
            id: RowId::SeekStep,
            detail: None,
            disabled: Vec::new(),
            label: i18n::setting_seek_step(),
            hint: None,
            control: segmented(
                SEEK_STEPS.iter().map(|v| i18n::seek_step(*v)).collect(),
                SEEK_STEPS
                    .iter()
                    .position(|v| *v == s.seek_step_secs)
                    .unwrap_or(0),
            ),
        },
        Row {
            id: RowId::SkipIntro,
            detail: None,
            disabled: Vec::new(),
            label: i18n::text(i18n::Key::SettingSkipIntro),
            hint: Some(i18n::text(i18n::Key::SettingSkipIntroHint)),
            control: segmented(
                SKIP_MODES
                    .iter()
                    .map(|(_, key)| i18n::text(*key).to_string())
                    .collect(),
                SKIP_MODES
                    .iter()
                    .position(|(mode, _)| *mode == s.skip_intro)
                    .unwrap_or(0),
            ),
        },
        Row {
            id: RowId::AutoNextEpisode,
            detail: None,
            disabled: Vec::new(),
            label: i18n::text(i18n::Key::SettingAutoNext),
            hint: Some(i18n::text(i18n::Key::SettingAutoNextHint)),
            control: Control::Switch {
                on: s.auto_next_episode,
            },
        },
        Row {
            id: RowId::SlideshowInterval,
            detail: None,
            disabled: Vec::new(),
            label: i18n::text(i18n::Key::SettingSlideshowInterval),
            hint: None,
            control: Control::Stepper {
                options: slideshow_intervals,
                selected: slideshow_i,
            },
        },
        Row {
            id: RowId::CastQuality,
            detail: None,
            disabled: Vec::new(),
            label: i18n::text(i18n::Key::SettingCastQuality),
            hint: Some(i18n::text(i18n::Key::SettingCastQualityHint)),
            control: segmented(
                CAST_QUALITIES
                    .iter()
                    .map(|(_, key)| i18n::text(*key).to_string())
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
            label: i18n::setting_audio_language(),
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
            label: i18n::clearer_dialogue(),
            hint: None,
            control: Control::Switch {
                on: s.clearer_dialogue,
            },
        },
        Row {
            id: RowId::AudioPassthrough,
            detail: None,
            disabled: Vec::new(),
            label: i18n::text(i18n::Key::SettingPassthrough),
            hint: Some(i18n::text(i18n::Key::SettingPassthroughHint)),
            control: Control::Switch {
                on: s.audio_passthrough,
            },
        },
        Row {
            id: RowId::VolumeStep,
            detail: None,
            disabled: Vec::new(),
            label: i18n::setting_volume_step(),
            hint: None,
            control: segmented(
                VOLUME_STEPS.iter().map(|v| i18n::volume_step(*v)).collect(),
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
            label: i18n::setting_subtitle_language(),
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
            label: i18n::setting_subtitle_mode(),
            hint: None,
            control: segmented(
                vec![
                    i18n::mode_auto().into(),
                    i18n::mode_always().into(),
                    i18n::mode_never().into(),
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
            label: i18n::subtitle_size(),
            hint: None,
            control: Control::Stepper {
                options: SUBTITLE_SIZES
                    .iter()
                    .map(|(_, id)| crate::input::text_of(id).to_string())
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
            label: i18n::subtitle_background(),
            hint: None,
            control: Control::Switch {
                on: s.subtitle_background,
            },
        },
        Row {
            id: RowId::SpeechModel,
            detail: speech_detail,
            disabled: speech_disabled,
            label: i18n::text(i18n::Key::SettingSpeechModel),
            hint: Some(i18n::text(i18n::Key::SettingSpeechModelHint)),
            control: segmented(
                SPEECH_MODELS
                    .iter()
                    .map(|(_, key)| i18n::text(*key).to_string())
                    .collect(),
                speech_selected,
            ),
        },
        Row {
            id: RowId::GraphicsCard,
            detail: None,
            disabled: Vec::new(),
            label: i18n::text(i18n::Key::SettingGraphicsCard),
            hint: None,
            control: Control::Info { value: gpu_value },
        },
        Row {
            id: RowId::TranslationModel,
            detail: tr_detail,
            disabled: tr_disabled,
            label: i18n::text(i18n::Key::SettingTranslationModel),
            hint: None,
            control: segmented(
                TRANSLATION_MODELS
                    .iter()
                    .map(|(_, key)| i18n::text(*key).to_string())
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
            label: i18n::text(i18n::Key::SettingProcessorCheck),
            hint: None,
            control,
        }
    }))
    .chain([
        Row {
            id: RowId::TranslateAuto,
            detail: None,
            disabled: Vec::new(),
            label: i18n::text(i18n::Key::SettingTranslateAuto),
            hint: Some(i18n::text(i18n::Key::SettingTranslateAutoHint)),
            control: Control::Switch {
                on: s.translate_auto,
            },
        },
        // A sandbox that cannot write next to the videos would only promise a file that never comes.
        if crate::platform::sandbox::can_write_beside_videos() {
            Row {
                id: RowId::SaveSubtitles,
                detail: None,
                disabled: Vec::new(),
                label: i18n::text(i18n::Key::SettingSaveSubtitles),
                hint: Some(i18n::text(i18n::Key::SettingSaveSubtitlesHint)),
                control: Control::Switch {
                    on: s.save_subtitles_next_to_video,
                },
            }
        } else {
            Row::info(
                RowId::SaveSubtitles,
                i18n::text(i18n::Key::SettingSaveSubtitles),
                i18n::text(i18n::Key::SettingSaveSubtitlesSandboxed).to_owned(),
            )
        },
        Row {
            id: RowId::SpeechSpace,
            detail: None,
            disabled: Vec::new(),
            label: i18n::text(i18n::Key::SettingSpeechSpace),
            hint: None,
            control: Control::Action {
                value: i18n::text_with(
                    i18n::Key::SpeechSpaceValue,
                    &[(
                        "size",
                        &crate::speech::logic::megabytes(speech_bytes).to_string(),
                    )],
                ),
                button: i18n::text(i18n::Key::SpeechSpaceDelete),
            },
        },
        // Window
        Row {
            id: RowId::UiLanguage,
            detail: None,
            disabled: Vec::new(),
            label: i18n::setting_ui_language(),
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
            label: i18n::setting_window_size(),
            hint: Some(i18n::setting_window_size_hint()),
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
