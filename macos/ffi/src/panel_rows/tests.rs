use super::*;
use crate::speech::models::Why;
use crate::speech::translate::reason_text;
use crate::speech_ctl::ModelAvailability;
use crate::strings::{Lang, set_language};
use lanterna_core::panels::settings::{Control, Row};
use lanterna_core::speech::TranslationChoice;

fn mac(chip: &str, light: ModelAvailability, accurate: ModelAvailability) -> HardwareState {
    HardwareState {
        chip: chip.into(),
        memory_gb: 16,
        has_gpu: !chip.is_empty(),
        light,
        accurate,
        accurate_may_slow_down: false,
        speech_accurate_fits: !chip.is_empty(),
    }
}

fn apple() -> HardwareState {
    mac(
        "Apple M2 Pro",
        ModelAvailability::Available,
        ModelAvailability::Available,
    )
}

fn settings(edit: impl FnOnce(&mut lanterna_core::Settings)) -> Settings {
    let mut settings = lanterna_core::Settings {
        audio_languages: vec!["it".into()],
        subtitle_languages: vec!["it".into()],
        ..Default::default()
    };
    edit(&mut settings);
    settings.into()
}

fn rows(settings: Settings, hardware: HardwareState) -> Vec<Row> {
    set_language(Lang::En);
    settings_core_rows(settings, hardware, 0)
}

fn row(rows: &[Row], id: RowId) -> &Row {
    rows.iter().find(|r| r.id == id).expect("the row")
}

fn change(settings: &mut Settings, row: RowId, index: u32) -> bool {
    match settings_after_choice(settings.clone(), row, index) {
        Some(changed) => {
            *settings = changed;
            true
        }
        None => false,
    }
}

#[test]
fn a_mac_is_told_what_its_translation_models_can_do_in_its_own_words() {
    let choice = settings(|s| s.translation_choice = TranslationChoice::Accurate);
    let all = rows(choice.clone(), apple());
    assert_eq!(
        row(&all, RowId::GraphicsCard).control,
        Control::Info {
            value: "Apple M2 Pro \u{b7} 16 GB".into()
        }
    );
    assert!(!all.iter().any(|r| r.id == RowId::ProcessorCheck));
    assert!(!all.iter().any(|r| r.id == RowId::AutoUpdate));
    assert_eq!(
        row(&all, RowId::TranslationModel).detail.as_deref(),
        Some("Light (1.3 GB) \u{b7} Accurate (5.1 GB)")
    );

    let missing = ModelAvailability::NoAppleChip;
    let intel = rows(choice, mac("", missing, missing));
    let model = row(&intel, RowId::TranslationModel);
    let detail = model.detail.as_deref().expect("why neither can run");
    assert_eq!(
        detail.matches(&reason_text(Why::NoAppleChip)).count(),
        2,
        "{detail}"
    );
    let Control::Segmented {
        selected,
        disabled,
        stored,
        ..
    } = &model.control
    else {
        panic!("{:?}", model.control)
    };
    assert_eq!((*selected, *stored), (0, Some(2)), "Automatic stands in");
    assert_eq!(disabled, &[false, true, true]);
    let Control::Info { value } = &row(&intel, RowId::GraphicsCard).control else {
        panic!("a fact")
    };
    assert!(!value.is_empty() && !value.contains("GB"), "{value}");
}

#[test]
fn a_mac_with_little_memory_can_run_the_light_model_only() {
    let small = mac(
        "Apple M1",
        ModelAvailability::Available,
        ModelAvailability::NeedsMemory { ram_gib: 16 },
    );
    let rows = rows(settings(|_| {}), small);
    let model = row(&rows, RowId::TranslationModel);
    let Control::Segmented { disabled, .. } = &model.control else {
        panic!("{:?}", model.control)
    };
    assert_eq!(disabled, &[false, false, true]);
    assert_eq!(
        model.detail.as_deref(),
        Some(
            format!(
                "Light (1.3 GB, GPU)\nAccurate: {}",
                reason_text(Why::NeedsMemory { ram_gib: 16 })
            )
            .as_str()
        )
    );
}

#[test]
fn the_speech_accurate_model_is_dimmed_and_explained_without_a_graphics_card_and_acts_as_automatic()
{
    let accurate = settings(|s| s.speech_model = lanterna_core::speech::ModelChoice::Accurate);
    let missing = ModelAvailability::NoAppleChip;
    let intel = rows(accurate.clone(), mac("", missing, missing));
    let model = row(&intel, RowId::SpeechModel);
    let Control::Segmented {
        selected, disabled, ..
    } = &model.control
    else {
        panic!("{:?}", model.control)
    };
    assert_eq!(
        (*selected, disabled.as_slice()),
        (0, &[false, true, false][..])
    );
    assert_eq!(
        model.detail.as_deref(),
        Some("Accurate needs a graphics card with at least 2 GB")
    );
    let fits = rows(accurate, apple());
    assert_eq!(row(&fits, RowId::SpeechModel).selected(), 1);
}

#[test]
fn the_space_the_models_use_is_said_in_megabytes_beside_a_button_that_changes_no_setting() {
    set_language(Lang::En);
    let listed = settings_core_rows(settings(|_| {}), apple(), 574_041_195);
    let Control::Action { value, enabled, .. } = &row(&listed, RowId::SpeechSpace).control else {
        panic!("an action row")
    };
    assert_eq!((value.as_str(), *enabled), ("574 MB", true));
    let mut s = settings(|_| {});
    assert!(!change(&mut s, RowId::SpeechSpace, 1));
    assert!(
        !change(&mut s, RowId::GraphicsCard, 1),
        "the card is shown only"
    );
}

#[test]
fn the_rows_are_in_the_groups_of_the_windows_panel() {
    let all = rows(settings(|_| {}), apple());
    let ids: Vec<_> = all.iter().map(|r| r.id).collect();
    assert_eq!(
        ids,
        [
            RowId::RememberPosition,
            RowId::RememberRecent,
            RowId::HardwareDecoding,
            RowId::SeekStep,
            RowId::SkipIntro,
            RowId::AutoNextEpisode,
            RowId::SlideshowInterval,
            RowId::CastAutoSearch,
            RowId::CastQuality,
            RowId::AudioLanguage,
            RowId::ClearerDialogue,
            RowId::AudioPassthrough,
            RowId::VolumeStep,
            RowId::SubtitleLanguage,
            RowId::SubtitleMode,
            RowId::SubtitleSize,
            RowId::SubtitleBackground,
            RowId::SpeechModel,
            RowId::GraphicsCard,
            RowId::TranslationModel,
            RowId::TranslateAuto,
            RowId::SaveSubtitles,
            RowId::SpeechSpace,
            RowId::UiLanguage,
            RowId::WindowSize,
        ]
    );
}

#[test]
fn a_choice_gives_the_new_settings_and_a_button_none() {
    let settings: Settings = lanterna_core::Settings::default().into();
    let changed = settings_after_choice(settings.clone(), RowId::SeekStep, 1).expect("a change");
    assert_eq!(changed.seek_step_secs, 10);
    assert_eq!(settings_after_choice(changed, RowId::SeekStep, 1), None);
    assert_eq!(settings_after_choice(settings, RowId::SpeechSpace, 1), None);
}

#[test]
fn the_choices_are_written_to_the_settings_and_the_same_choice_is_no_change() {
    let mut s = settings(|_| {});
    assert!(change(&mut s, RowId::SeekStep, 1));
    assert_eq!(s.seek_step_secs, 10);
    assert!(change(&mut s, RowId::VolumeStep, 2));
    assert_eq!(s.volume_step, 10);
    assert!(change(&mut s, RowId::SubtitleMode, 2));
    assert!(change(&mut s, RowId::HardwareDecoding, 0));
    assert!(!s.hardware_decoding);
    assert!(
        !change(&mut s, RowId::HardwareDecoding, 0),
        "nothing changed"
    );
    assert!(change(&mut s, RowId::TranslateAuto, 1));
    assert!(
        s.translate_auto && !s.translate_never_ask,
        "the switch leaves the other setting alone"
    );
    assert!(change(&mut s, RowId::SaveSubtitles, 0));
    assert!(!s.save_subtitles_next_to_video);
    assert!(change(&mut s, RowId::TranslationModel, 2));
    assert!(change(&mut s, RowId::TranslationModel, 1));
    assert!(
        !change(&mut s, RowId::TranslationModel, 9),
        "no such choice"
    );
    assert!(change(&mut s, RowId::SpeechModel, 1));
    assert!(change(&mut s, RowId::SubtitleSize, 3));
    assert!(change(&mut s, RowId::SubtitleBackground, 1));
    assert!(change(&mut s, RowId::RememberRecent, 0));
    assert!(change(&mut s, RowId::CastAutoSearch, 0));
    assert!(change(&mut s, RowId::ClearerDialogue, 1));
    assert!(!s.remember_recent && !s.cast_auto_search);
    assert!(s.clearer_dialogue && s.subtitle_background);
}

#[test]
fn the_cast_quality_the_intro_and_the_next_episode_are_written_and_read_back() {
    let mut s = settings(|_| {});
    let shown = |s: &Settings, id| row(&rows(s.clone(), apple()), id).selected();
    assert_eq!(shown(&s, RowId::CastQuality), 0);
    for index in 1..=3 {
        assert!(change(&mut s, RowId::CastQuality, index));
        assert_eq!(shown(&s, RowId::CastQuality), index as usize);
    }
    assert!(!change(&mut s, RowId::CastQuality, 3), "no change, no save");
    assert!(change(&mut s, RowId::CastQuality, 0));
    assert_eq!(
        (
            shown(&s, RowId::SkipIntro),
            shown(&s, RowId::AutoNextEpisode)
        ),
        (0, 1)
    );
    assert!(change(&mut s, RowId::SkipIntro, 1));
    assert!(change(&mut s, RowId::AutoNextEpisode, 0));
    assert!(!s.auto_next_episode);
}

#[test]
fn the_slideshow_interval_round_trips_each_preset_and_an_unlisted_value_is_shown_as_it_is() {
    let mut s = settings(|_| {});
    for (index, secs) in [2, 3, 5, 10, 20, 30, 60].into_iter().enumerate() {
        change(&mut s, RowId::SlideshowInterval, index as u32);
        assert_eq!(s.slideshow_interval_secs, secs);
        assert_eq!(
            row(&rows(s.clone(), apple()), RowId::SlideshowInterval).selected(),
            index
        );
    }
    let mut odd = settings(|s| s.slideshow_interval_secs = 15);
    let all = rows(odd.clone(), apple());
    let Control::Stepper { options, selected } = &row(&all, RowId::SlideshowInterval).control
    else {
        panic!("a stepper")
    };
    assert_eq!((options.len(), *selected), (8, 4));
    assert!(change(&mut odd, RowId::SlideshowInterval, 5));
    assert_eq!(odd.slideshow_interval_secs, 20);
}

#[test]
fn the_interface_language_offers_automatic_then_every_language_and_the_choice_saves_its_code() {
    let all = rows(settings(|_| {}), apple());
    let Control::Stepper { options, selected } = &row(&all, RowId::UiLanguage).control else {
        panic!("a stepper")
    };
    assert_eq!(options[0], "Automatic");
    assert_eq!(options.len(), 11);
    assert_eq!(*selected, 0);
    let mut s = settings(|_| {});
    assert!(change(&mut s, RowId::UiLanguage, 9));
    assert_eq!(s.ui_language.as_deref(), Some("ja"));
    assert!(change(&mut s, RowId::UiLanguage, 6));
    assert_eq!(s.ui_language.as_deref(), Some("pt-BR"));
    assert!(!change(&mut s, RowId::UiLanguage, 6));
    assert!(change(&mut s, RowId::UiLanguage, 0));
    assert_eq!(s.ui_language, None);
    let german = rows(settings(|s| s.ui_language = Some("de".into())), apple());
    assert_eq!(
        row(&german, RowId::UiLanguage).selected_label(&by_id),
        "Deutsch"
    );
    let unknown = rows(
        settings(|s| s.ui_language = Some("klingon".into())),
        apple(),
    );
    assert_eq!(
        row(&unknown, RowId::UiLanguage).selected_label(&by_id),
        "Automatic"
    );
}

#[test]
fn a_language_that_is_not_listed_is_kept_and_a_choice_goes_first() {
    let mut s = settings(|s| s.audio_languages = vec!["sv".into(), "en".into()]);
    let all = rows(s.clone(), apple());
    let Control::Stepper { options, selected } = &row(&all, RowId::AudioLanguage).control else {
        panic!("a stepper")
    };
    assert_eq!((*selected, options[0].as_str()), (0, "Swedish"));
    assert!(change(&mut s, RowId::AudioLanguage, 1));
    assert_eq!(s.audio_languages, ["it", "sv", "en"]);
    let mut subtitles = settings(|s| s.subtitle_languages = vec!["it".into(), "en".into()]);
    assert!(change(&mut subtitles, RowId::SubtitleLanguage, 1));
    assert_eq!(subtitles.subtitle_languages, ["en", "it"]);
}

#[test]
fn choosing_the_shown_value_replaces_a_saved_one_that_cannot_run() {
    let accurate = settings(|s| s.speech_model = lanterna_core::speech::ModelChoice::Accurate);
    let missing = ModelAvailability::NoAppleChip;
    let mut s = accurate;
    let shown = rows(s.clone(), mac("", missing, missing));
    let Control::Segmented { stored, .. } = &row(&shown, RowId::SpeechModel).control else {
        panic!("segments")
    };
    assert_eq!(*stored, Some(1));
    assert!(change(&mut s, RowId::SpeechModel, 0));
    assert_eq!(s.speech_model, crate::settings::SpeechModel::Auto);
}

#[test]
fn the_window_size_choices_update_the_settings() {
    use crate::settings::WindowSize;
    let mut s = settings(|_| {});
    for (index, size) in [WindowSize::Half, WindowSize::Original, WindowSize::Double]
        .into_iter()
        .enumerate()
    {
        s.window_size = WindowSize::Custom;
        assert!(change(&mut s, RowId::WindowSize, index as u32));
        assert_eq!(s.window_size, size);
        assert_eq!(
            row(&rows(s.clone(), apple()), RowId::WindowSize).selected(),
            index
        );
    }
}

#[test]
fn the_statistics_the_picture_facts_and_the_remote_are_not_settings() {
    let mut s = settings(|_| {});
    for id in [
        RowId::StatisticsCopy,
        RowId::StatisticsSource,
        RowId::ImageInfoName,
        RowId::ImageInfoLocation,
        RowId::RemoteQr,
        RowId::RemoteAddress,
        RowId::RemoteCode,
        RowId::RemoteStop,
    ] {
        assert!(!change(&mut s, id, 1), "{id:?}");
    }
}

#[test]
fn the_statistics_rows_are_dashes_before_a_reading() {
    set_language(Lang::En);
    let rows = StatisticsReading::rows(None);
    assert_eq!(rows.len(), 15);
    assert!(rows.iter().skip(1).all(|r| r.control
        == Control::Info {
            value: "\u{2014}".into()
        }));
    let Control::Action { enabled, .. } = &rows[0].control else {
        panic!("the copy button")
    };
    assert!(!enabled);
}
