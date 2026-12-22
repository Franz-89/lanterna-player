use super::*;
use lanterna_core::settings::choices::SLIDESHOW_INTERVALS;

/// Position of a row in the list.
fn at(rows: &[Row], id: RowId) -> usize {
    rows.iter().position(|r| r.id == id).expect("row")
}

fn panel() -> SettingsPanel {
    let s = Settings {
        audio_languages: vec!["it".into()],
        subtitle_languages: vec!["it".into()],
        ..Settings::default()
    };
    SettingsPanel::new(rows_for(&s, 0), 700.0)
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
        window_size: WindowSize::Double,
        ..Settings::default()
    };
    let rows = rows_for(&s, 0);
    let row = |id| &rows[at(&rows, id)];
    assert_eq!(
        row(RowId::UiLanguage).selected_label(),
        i18n::setting_ui_language_auto()
    );
    assert_eq!(row(RowId::AudioLanguage).selected_label(), "Francese");
    assert_eq!(
        row(RowId::SubtitleLanguage).selected_label(),
        i18n::no_language()
    );
    assert_eq!(row(RowId::SubtitleMode).selected(), 1);
    assert_eq!(row(RowId::RememberPosition).selected(), 0);
    assert_eq!(row(RowId::HardwareDecoding).selected(), 1);
    let window = row(RowId::WindowSize);
    assert_eq!(window.label, i18n::setting_window_size());
    assert_eq!(window.hint, Some(i18n::setting_window_size_hint()));
    assert_eq!(window.selected_label(), i18n::window_size_double());
    assert_eq!(row(RowId::SeekStep).selected_label(), "10 s");
    assert_eq!(row(RowId::VolumeStep).selected_label(), "2 %");
    assert_eq!(
        row(RowId::CastQuality).selected_label(),
        i18n::text(i18n::Key::CastQualityAuto)
    );
}

#[test]
fn rows_come_in_titled_groups_and_the_new_options_round_trip() {
    let mut s = Settings::default();
    for (row, index) in [
        (RowId::SubtitleSize, 3),
        (RowId::SubtitleBackground, 1),
        (RowId::RememberRecent, 0),
        (RowId::ClearerDialogue, 1),
        (RowId::AudioPassthrough, 1),
    ] {
        assert!(apply_change(&mut s, Change { row, index }));
        let rows = rows_for(&s, 0);
        assert_eq!(rows[at(&rows, row)].selected(), index);
    }
    assert_eq!(s.subtitle_scale, lanterna_core::SubtitleSize::ExtraLarge);
    assert!(s.subtitle_background && s.clearer_dialogue && !s.remember_recent);
    assert!(s.audio_passthrough);
    let rows = rows_for(&s, 0);
    assert_eq!(
        rows.iter()
            .filter_map(|row| row.id.heading())
            .collect::<Vec<_>>(),
        [
            i18n::Key::MenuPlayback,
            i18n::Key::MenuAudio,
            i18n::Key::MenuSubtitles,
            i18n::Key::ShortcutsWindow
        ]
    );
    // Each group starts with its own row.
    for (heading, first) in [
        (i18n::Key::MenuAudio, RowId::AudioLanguage),
        (i18n::Key::MenuSubtitles, RowId::SubtitleLanguage),
    ] {
        assert_eq!(first.heading(), Some(heading));
    }
    // A title takes room above its row, and only above that one.
    let p = SettingsPanel::new(rows, 700.0);
    let gap = |i: usize| p.row_top(i) - p.row_top(i - 1) - p.rows[i - 1].height();
    assert_eq!(
        gap(at(&p.rows, RowId::AudioLanguage)),
        theme::SETTINGS_HEADING_H
    );
    assert_eq!(gap(at(&p.rows, RowId::ClearerDialogue)), 0.0);
}

#[test]
fn the_cast_quality_row_saves_the_choice() {
    let mut s = Settings::default();
    let at_cast = |s: &Settings| {
        let rows = rows_for(s, 0);
        let i = at(&rows, RowId::CastQuality);
        (rows[i].option_count(), rows[i].selected())
    };
    assert_eq!(at_cast(&s).0, 4);
    for (index, quality) in [
        (1, Quality::P1080),
        (2, Quality::P720),
        (3, Quality::P2160),
        (0, Quality::Auto),
    ] {
        let row = RowId::CastQuality;
        assert!(apply_change(&mut s, Change { row, index }));
        assert_eq!(s.cast_quality, quality);
        assert_eq!(at_cast(&s).1, index);
    }
}

#[test]
fn the_speech_model_row_saves_the_choice() {
    let mut s = Settings::default();
    let rows = rows_for(&s, 0);
    let row = &rows[at(&rows, RowId::SpeechModel)];
    assert_eq!((row.option_count(), row.selected()), (3, 0));
    for (index, (choice, _)) in SPEECH_MODELS.into_iter().enumerate().skip(1) {
        let change = Change {
            row: RowId::SpeechModel,
            index,
        };
        assert!(apply_change(&mut s, change));
        assert_eq!(s.speech_model, choice);
        let rows = rows_for(&s, 0);
        assert_eq!(rows[at(&rows, RowId::SpeechModel)].selected(), index);
    }
}

#[test]
fn the_space_row_is_a_button_that_reports_a_press_and_changes_nothing() {
    i18n::set_language(i18n::Lang::En);
    let mut p = SettingsPanel::new(rows_for(&Settings::default(), 190_085_487), 700.0);
    let i = at(&p.rows, RowId::SpeechSpace);
    let Control::Action { value, button } = &p.rows[i].control else {
        panic!("an action row")
    };
    assert_eq!((value.as_str(), *button), ("190 MB", "Delete"));
    assert_eq!(p.rows[i].selected_label(), "190 MB");
    // Only the button is clickable, and it reports a press every time.
    let parts = p.parts();
    let rects: Vec<_> = parts
        .iter()
        .filter(|(part, _)| matches!(part, Part::Next(n) if *n == i))
        .collect();
    assert_eq!(rects.len(), 1);
    let control = p.control_rect(i);
    assert_eq!(rects[0].1, SettingsPanel::action_button(control));
    assert!(
        rects[0].1.x > control.x + control.w / 2.0,
        "the button is the right part of the control"
    );
    assert!(!parts.iter().any(|(part, _)| matches!(part, Part::Previous(n) | Part::Toggle(n) | Part::Segment(n, _) if *n == i)));
    let press = Outcome::Changed(Change {
        row: RowId::SpeechSpace,
        index: 1,
    });
    assert_eq!(p.click(Part::Next(i)), press);
    assert_eq!(p.click(Part::Next(i)), press);
    // The keyboard: the arrows change nothing, Enter presses the button.
    p.focus = Stop::Row(i);
    assert_eq!(p.key(PanelKey::Left), Outcome::None);
    assert_eq!(p.key(PanelKey::Right), Outcome::None);
    assert_eq!(p.key(PanelKey::Activate), press);
    // The value is not a setting.
    let mut s = Settings::default();
    assert!(!apply_change(
        &mut s,
        Change {
            row: RowId::SpeechSpace,
            index: 1
        }
    ));
    assert_eq!(s, Settings::default());
}

#[test]
fn window_size_defaults_to_original_and_every_choice_is_written() {
    let rows = rows_for(&Settings::default(), 0);
    let window = &rows[at(&rows, RowId::WindowSize)];
    assert_eq!(window.option_count(), 4);
    assert_eq!(window.selected_label(), i18n::window_size_original());
    for (index, size) in WINDOW_SIZES.into_iter().enumerate() {
        let mut s = Settings::default();
        let changed = apply_change(
            &mut s,
            Change {
                row: RowId::WindowSize,
                index,
            },
        );
        assert_eq!(s.window_size, size);
        assert_eq!(changed, size != WindowSize::Original);
    }
}

#[test]
fn interface_language_row_lists_automatic_then_every_language_by_its_own_name() {
    let (options, selected) = ui_language_options(None);
    assert_eq!(selected, 0);
    assert_eq!(options.len(), 11);
    assert_eq!(options[0], i18n::setting_ui_language_auto());
    assert_eq!(options[1], "Italiano");
    assert_eq!(options[10], "한국어");
    // A stored tag selects its language; one that matches nothing shows as Automatic.
    assert_eq!(ui_language_options(Some("de")).1, 5);
    assert_eq!(ui_language_options(Some("pt")).1, 6);
    assert_eq!(ui_language_options(Some("zh-Hans")).1, 8);
    assert_eq!(ui_language_options(Some("xx")).1, 0);
}

#[test]
fn interface_language_change_is_stored_and_automatic_clears_it() {
    let mut s = Settings::default();
    let pick = |s: &mut Settings, index| {
        apply_change(
            s,
            Change {
                row: RowId::UiLanguage,
                index,
            },
        )
    };
    assert!(pick(&mut s, 6));
    assert_eq!(s.ui_language.as_deref(), Some("pt-BR"));
    assert!(pick(&mut s, 2));
    assert_eq!(s.ui_language.as_deref(), Some("en"));
    assert!(pick(&mut s, 0));
    assert_eq!(s.ui_language, None);
    assert!(!pick(&mut s, 0), "Automatic again changes nothing");
}

#[test]
fn audio_language_names_follow_the_interface_language() {
    i18n::set_language(i18n::Lang::En);
    let (options, _) = language_options(Some("it"));
    assert_eq!(options[0], "Italian");
    i18n::set_language(i18n::Lang::It);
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
    assert_eq!(
        language_choice(
            &list,
            lanterna_core::media::tracks::PREFERRED_LANGUAGES.len()
        ),
        Vec::<String>::new(),
        "Nessuna clears the list"
    );
}

#[test]
fn changes_are_written_to_the_settings() {
    let mut s = Settings::default();
    assert!(apply_change(
        &mut s,
        Change {
            row: RowId::SeekStep,
            index: 1
        }
    ));
    assert_eq!(s.seek_step_secs, 10);
    assert!(apply_change(
        &mut s,
        Change {
            row: RowId::VolumeStep,
            index: 2
        }
    ));
    assert_eq!(s.volume_step, 10);
    assert!(apply_change(
        &mut s,
        Change {
            row: RowId::SubtitleMode,
            index: 2
        }
    ));
    assert_eq!(s.subtitle_mode, SubtitleMode::Off);
    assert!(apply_change(
        &mut s,
        Change {
            row: RowId::HardwareDecoding,
            index: 0
        }
    ));
    assert!(!s.hardware_decoding);
    assert!(
        !apply_change(
            &mut s,
            Change {
                row: RowId::HardwareDecoding,
                index: 0
            }
        ),
        "no change, no save"
    );
    assert!(apply_change(
        &mut s,
        Change {
            row: RowId::AudioLanguage,
            index: 3
        }
    ));
    assert_eq!(s.audio_languages[0], "de");
}

#[test]
fn keyboard_moves_focus_and_changes_values() {
    let mut p = panel();
    assert_eq!(p.focus, Stop::Row(0));
    assert_eq!(p.key(PanelKey::Down), Outcome::None);
    assert_eq!(p.focus, Stop::Row(1));
    p.key(PanelKey::Tab { backwards: true });
    p.key(PanelKey::Tab { backwards: true });
    assert_eq!(
        p.focus,
        Stop::Close,
        "Shift+Tab wraps through the close button"
    );
    p.key(PanelKey::Tab { backwards: true });
    assert_eq!(
        p.focus,
        Stop::Row(p.rows.len() - 1),
        "and then to the last row"
    );
    p.focus = Stop::Row(at(&p.rows, RowId::VolumeStep));
    assert_eq!(
        p.key(PanelKey::Left),
        Outcome::Changed(Change {
            row: RowId::VolumeStep,
            index: 0
        })
    );
    assert_eq!(
        p.key(PanelKey::Left),
        Outcome::None,
        "segmented rows do not wrap"
    );
    p.focus = Stop::Row(at(&p.rows, RowId::RememberPosition));
    assert_eq!(
        p.key(PanelKey::Activate),
        Outcome::Changed(Change {
            row: RowId::RememberPosition,
            index: 0
        })
    );
    assert_eq!(
        p.key(PanelKey::Right),
        Outcome::Changed(Change {
            row: RowId::RememberPosition,
            index: 1
        })
    );
    p.focus = Stop::Close;
    assert_eq!(p.key(PanelKey::Activate), Outcome::Close);
    assert!(p.focus_visible);
}

#[test]
fn a_stored_language_that_is_not_listed_does_not_make_the_stepper_drift() {
    let mut s = Settings {
        audio_languages: vec!["nl".into()],
        ..Settings::default()
    };
    let mut p = SettingsPanel::new(rows_for(&s, 0), 700.0);
    let audio = at(&p.rows, RowId::AudioLanguage);
    assert_eq!(p.rows[audio].selected_label(), "Olandese");
    let mut shown = Vec::new();
    for _ in 0..3 {
        let Outcome::Changed(c) = p.click(Part::Next(audio)) else {
            panic!("a change")
        };
        assert!(apply_change(&mut s, c));
        p.refresh(&s, 0, &ModelsView::unknown());
        shown.push((p.rows[audio].selected_label(), s.audio_languages[0].clone()));
    }
    assert_eq!(shown[0], ("Italiano".to_string(), "it".to_string()));
    assert_eq!(
        shown[1],
        ("Inglese".to_string(), "en".to_string()),
        "what is shown is what is stored"
    );
    assert_eq!(shown[2], ("Francese".to_string(), "fr".to_string()));
}

#[test]
fn steppers_wrap_and_mouse_hides_the_focus_ring() {
    let mut p = panel();
    p.focus_visible = true;
    let audio = at(&p.rows, RowId::AudioLanguage);
    let mode = at(&p.rows, RowId::SubtitleMode);
    let last = p.rows[audio].option_count() - 1;
    assert_eq!(
        p.click(Part::Previous(audio)),
        Outcome::Changed(Change {
            row: RowId::AudioLanguage,
            index: last
        })
    );
    assert!(!p.focus_visible);
    assert_eq!(
        p.click(Part::Next(audio)),
        Outcome::Changed(Change {
            row: RowId::AudioLanguage,
            index: 0
        })
    );
    assert_eq!(
        p.click(Part::Segment(mode, 2)),
        Outcome::Changed(Change {
            row: RowId::SubtitleMode,
            index: 2
        })
    );
    assert_eq!(p.click(Part::Segment(mode, 2)), Outcome::None);
    assert_eq!(p.click(Part::Close), Outcome::Close);
}

#[test]
fn hit_testing_follows_the_scroll_and_ignores_rows_under_the_header() {
    let mut p = SettingsPanel::new(rows_for(&Settings::default(), 0), 400.0);
    let parts = p.parts();
    let seg = parts
        .iter()
        .find(|(part, _)| *part == Part::Segment(3, 1))
        .map(|(_, r)| *r)
        .unwrap();
    let (cx, cy) = seg.center();
    assert_eq!(p.hit(cx, cy), Some(Part::Segment(3, 1)));
    assert!(p.max_scroll() > 100.0, "400 dip cannot hold all rows");
    p.scroll_by(30.0);
    assert_eq!(p.hit(cx, cy - p.scroll), Some(Part::Segment(3, 1)));
    assert_eq!(
        p.hit(cx, cy),
        None,
        "the previous centre is now between controls"
    );
    p.scroll_by(cy - p.scroll - theme::SETTINGS_HEADER_H + 4.0);
    assert_eq!(
        p.hit(cx, cy - p.scroll),
        None,
        "the header obscures the scrolled segment"
    );
    let close = SettingsPanel::close_rect();
    assert_eq!(p.hit(close.x + 4.0, close.y + 4.0), Some(Part::Close));
    p.scroll_by(-1000.0);
    assert_eq!(p.scroll, 0.0);
}

#[test]
fn focusing_a_hidden_row_scrolls_it_into_view() {
    let mut p = SettingsPanel::new(rows_for(&Settings::default(), 0), 300.0);
    for _ in 0..6 {
        p.key(PanelKey::Down);
    }
    let Stop::Row(i) = p.focus else {
        panic!("a row has the focus")
    };
    let r = p.control_rect(i);
    assert!(
        r.y >= theme::SETTINGS_HEADER_H && r.bottom() <= 300.0,
        "focused row {r:?} is visible"
    );
}

#[test]
fn the_automatic_translation_switch_follows_the_speech_model_and_maps_both_values() {
    i18n::set_language(i18n::Lang::En);
    let mut settings = Settings::default();
    let rows = rows_for(&settings, 0);
    let i = at(&rows, RowId::TranslateAuto);
    // The graphics card and the translation model rows sit between them.
    assert_eq!(i, at(&rows, RowId::TranslationModel) + 1);
    assert_eq!(
        at(&rows, RowId::TranslationModel),
        at(&rows, RowId::SpeechModel) + 2
    );
    assert_eq!(rows[i].control, Control::Switch { on: false });
    assert_eq!(rows[i].label, "Translate subtitles automatically");
    assert_eq!(rows[i].hint, Some("Everything stays on this PC."));
    for on in [true, false] {
        let change = Change {
            row: RowId::TranslateAuto,
            index: usize::from(on),
        };
        assert!(apply_change(&mut settings, change));
        assert_eq!(settings.translate_auto, on);
        assert!(!apply_change(&mut settings, change), "no change, no save");
    }
}

#[test]
fn saving_subtitles_next_to_the_video_is_on_by_default_and_maps_both_values() {
    i18n::set_language(i18n::Lang::En);
    let mut settings = Settings::default();
    let rows = rows_for(&settings, 0);
    let i = at(&rows, RowId::SaveSubtitles);
    assert_eq!(i, at(&rows, RowId::TranslateAuto) + 1);
    assert_eq!(rows[i].control, Control::Switch { on: true });
    assert_eq!(rows[i].label, "Save AI subtitles next to the video");
    for on in [false, true] {
        let change = Change {
            row: RowId::SaveSubtitles,
            index: usize::from(on),
        };
        assert!(apply_change(&mut settings, change));
        assert_eq!(settings.save_subtitles_next_to_video, on);
        assert!(!apply_change(&mut settings, change), "no change, no save");
    }
}

// -------------------------------------------------------- hardware rows (graphics card, model)

use crate::speech::gpu::{self, CpuInfo, GpuInfo};

fn hardware(kind: Gpu, vram_gib: u64, avx2: bool) -> Arc<Hardware> {
    Arc::new(Hardware {
        gpu: GpuInfo {
            kind,
            name: "Test Radeon".into(),
            vram: vram_gib * GIB,
            index: 1,
        },
        cpu: CpuInfo {
            name: "Test CPU".into(),
            logical: 8,
            avx2,
            ram_total: 16 * GIB,
        },
    })
}

fn view(hw: Arc<Hardware>, saved: Option<&CpuCheck>) -> ModelsView {
    ModelsView::from_hardware(Some(hw), 8 * GIB, saved)
}

fn rows_on(s: &Settings, v: &ModelsView) -> Vec<Row> {
    rows_with(s, 0, v)
}

#[test]
fn unknown_hardware_says_checking_and_disables_nothing() {
    i18n::set_language(i18n::Lang::En);
    let rows = rows_on(&Settings::default(), &ModelsView::unknown());
    let card = &rows[at(&rows, RowId::GraphicsCard)];
    assert_eq!(card.selected_label(), "Checking PC\u{2026}");
    let tr = &rows[at(&rows, RowId::TranslationModel)];
    assert!(tr.disabled.is_empty() && tr.detail.is_none());
    assert!(rows.iter().all(|r| r.id != RowId::ProcessorCheck));
}

#[test]
fn a_big_card_offers_both_models_and_shows_its_name_and_memory() {
    i18n::set_language(i18n::Lang::En);
    let rows = rows_on(
        &Settings::default(),
        &view(hardware(Gpu::Discrete, 12, true), None),
    );
    assert_eq!(
        rows[at(&rows, RowId::GraphicsCard)].selected_label(),
        "Test Radeon \u{b7} 12 GB"
    );
    let tr = &rows[at(&rows, RowId::TranslationModel)];
    assert_eq!(tr.disabled, vec![false, false, false]);
    assert_eq!(
        tr.detail.as_deref(),
        Some("Light (1.3 GB) \u{b7} Accurate (5.1 GB)")
    );
    assert!(
        rows.iter().all(|r| r.id != RowId::ProcessorCheck),
        "a card is used, not the processor"
    );
    // 8 GB: both fit, with the note that Accurate may slow the generation down.
    let rows = rows_on(
        &Settings::default(),
        &view(hardware(Gpu::Discrete, 8, true), None),
    );
    let tr = &rows[at(&rows, RowId::TranslationModel)];
    assert_eq!(tr.disabled, vec![false, false, false]);
    assert!(tr.detail.as_deref().unwrap().contains("may slow down"));
}

#[test]
fn a_small_card_or_none_dims_accurate_and_the_processor_check_shows() {
    i18n::set_language(i18n::Lang::En);
    // 6 GB: Light on the card, Accurate dimmed with its reason.
    let rows = rows_on(
        &Settings::default(),
        &view(hardware(Gpu::Discrete, 6, true), None),
    );
    let tr = &rows[at(&rows, RowId::TranslationModel)];
    assert_eq!(tr.disabled, vec![false, false, true]);
    assert!(
        tr.detail
            .as_deref()
            .unwrap()
            .contains("Accurate: needs a dedicated graphics card with 7.5 GB")
    );
    // No card: the processor does Light; the card row says so and the check row appears.
    let rows = rows_on(
        &Settings::default(),
        &view(hardware(Gpu::None, 0, true), None),
    );
    assert_eq!(
        rows[at(&rows, RowId::GraphicsCard)].selected_label(),
        "No graphics card for AI: translation runs on the processor"
    );
    let tr = &rows[at(&rows, RowId::TranslationModel)];
    assert_eq!(tr.disabled, vec![false, false, true]);
    let check = &rows[at(&rows, RowId::ProcessorCheck)];
    assert_eq!(check.selected_label(), "Not run yet");
    // A processor without AVX2 cannot translate: both dimmed, and no check to run.
    let rows = rows_on(
        &Settings::default(),
        &view(hardware(Gpu::None, 0, false), None),
    );
    assert_eq!(
        rows[at(&rows, RowId::TranslationModel)].disabled,
        vec![false, true, true]
    );
    assert!(rows.iter().all(|r| r.id != RowId::ProcessorCheck));
}

#[test]
fn a_saved_choice_that_no_longer_fits_acts_as_automatic_and_stays_saved() {
    i18n::set_language(i18n::Lang::En);
    let s = Settings {
        translation_choice: TranslationChoice::Accurate,
        ..Settings::default()
    };
    let rows = rows_on(&s, &view(hardware(Gpu::Discrete, 4, true), None));
    let tr = &rows[at(&rows, RowId::TranslationModel)];
    assert_eq!(tr.selected(), 0, "shown as Automatic");
    assert_eq!(s.translation_choice, TranslationChoice::Accurate);
    // A dimmed segment cannot be picked, by pointer or by key.
    let mut p = SettingsPanel::new(rows, 700.0);
    let i = at(&p.rows, RowId::TranslationModel);
    assert_eq!(p.choose(i, 2), Outcome::None);
    p.focus = Stop::Row(i);
    assert_eq!(
        p.key(PanelKey::Right),
        Outcome::Changed(Change {
            row: RowId::TranslationModel,
            index: 1
        })
    );
    assert_eq!(
        p.key(PanelKey::Right),
        Outcome::None,
        "the arrow does not land on a dimmed segment"
    );
    let mut saved = Settings::default();
    assert!(apply_change(
        &mut saved,
        Change {
            row: RowId::TranslationModel,
            index: 2
        }
    ));
    assert_eq!(saved.translation_choice, TranslationChoice::Accurate);
}

#[test]
fn the_speech_accurate_option_is_dimmed_under_two_gigabytes() {
    i18n::set_language(i18n::Lang::En);
    let rows = rows_on(
        &Settings::default(),
        &view(hardware(Gpu::None, 0, true), None),
    );
    let speech = &rows[at(&rows, RowId::SpeechModel)];
    assert_eq!(speech.disabled, vec![false, true, false]);
    assert_eq!(
        speech.detail.as_deref(),
        Some("Accurate needs a graphics card with at least 2 GB")
    );
    let rows = rows_on(
        &Settings::default(),
        &view(hardware(Gpu::Integrated, 4, true), None),
    );
    assert_eq!(
        rows[at(&rows, RowId::SpeechModel)].disabled,
        vec![false, false, false]
    );
}

#[test]
fn the_processor_check_row_shows_the_result_and_its_button_is_off_while_it_runs() {
    i18n::set_language(i18n::Lang::En);
    let hw = hardware(Gpu::None, 0, true);
    let check = |secs: f64| CpuCheck {
        cpu: "Test CPU".into(),
        model: TranslationModel::Light.id().into(),
        secs,
        limit: 20.0,
    };
    let row_of = |v: &ModelsView| {
        let rows = rows_on(&Settings::default(), v);
        rows[at(&rows, RowId::ProcessorCheck)].clone()
    };
    assert_eq!(
        row_of(&view(hw.clone(), Some(&check(11.24)))).selected_label(),
        "11.2 s per 10 lines: OK"
    );
    assert_eq!(
        row_of(&view(hw.clone(), Some(&check(25.0)))).selected_label(),
        "25 s per 10 lines: too slow"
    );
    // A verdict of another processor does not count.
    let other = CpuCheck {
        cpu: "Other".into(),
        ..check(5.0)
    };
    assert_eq!(
        row_of(&view(hw.clone(), Some(&other))).selected_label(),
        "Not run yet"
    );
    let running = row_of(&view(hw.clone(), None).with_calibrating(true));
    assert_eq!(running.selected_label(), "Measuring\u{2026}");
    assert!(running.is_disabled(0));
    let mut p = SettingsPanel::new(vec![running], 700.0);
    assert_eq!(
        p.choose(0, 1),
        Outcome::None,
        "a running check cannot be started again"
    );
    let idle = row_of(&view(hw, None));
    assert!(!idle.is_disabled(0));
    let mut p = SettingsPanel::new(vec![idle], 700.0);
    assert_eq!(
        p.choose(0, 1),
        Outcome::Changed(Change {
            row: RowId::ProcessorCheck,
            index: 1
        })
    );
}

#[test]
fn the_keyboard_skips_the_graphics_card_row() {
    i18n::set_language(i18n::Lang::En);
    let rows = rows_on(
        &Settings::default(),
        &view(hardware(Gpu::Discrete, 12, true), None),
    );
    let (speech, card, tr) = (
        at(&rows, RowId::SpeechModel),
        at(&rows, RowId::GraphicsCard),
        at(&rows, RowId::TranslationModel),
    );
    let mut p = SettingsPanel::new(rows, 700.0);
    assert!(!p.stops().contains(&Stop::Row(card)));
    p.focus = Stop::Row(speech);
    p.key(PanelKey::Down);
    assert_eq!(p.focus, Stop::Row(tr));
    p.key(PanelKey::Up);
    assert_eq!(p.focus, Stop::Row(speech));
    assert!(p.parts().iter().all(|(part, _)| !matches!(part,
        Part::Segment(i, _) | Part::Previous(i) | Part::Next(i) | Part::Toggle(i) if *i == card)));
    // The detail lines make the row taller.
    assert!(p.rows[tr].height() > theme::SETTINGS_ROW_H);
    let _ = gpu::GIB;
}

#[test]
fn the_skip_and_next_episode_rows_save_their_choices() {
    let mut s = Settings::default();
    let rows = rows_for(&s, 0);
    assert_eq!(rows[at(&rows, RowId::SkipIntro)].option_count(), 3);
    assert_eq!(rows[at(&rows, RowId::SkipIntro)].selected(), 0);
    assert_eq!(rows[at(&rows, RowId::AutoNextEpisode)].selected(), 1);
    // They sit with the other playback rows.
    assert!(at(&rows, RowId::SkipIntro) < at(&rows, RowId::AudioLanguage));
    assert!(at(&rows, RowId::AutoNextEpisode) < at(&rows, RowId::AudioLanguage));
    for (index, mode) in [
        (1, lanterna_core::SkipMode::Auto),
        (2, lanterna_core::SkipMode::Never),
        (0, lanterna_core::SkipMode::Ask),
    ] {
        let row = RowId::SkipIntro;
        assert!(apply_change(&mut s, Change { row, index }));
        assert_eq!(s.skip_intro, mode);
        let rows = rows_for(&s, 0);
        assert_eq!(rows[at(&rows, row)].selected(), index);
    }
    let row = RowId::AutoNextEpisode;
    assert!(apply_change(&mut s, Change { row, index: 0 }));
    assert!(!s.auto_next_episode);
    assert!(apply_change(&mut s, Change { row, index: 1 }));
    assert!(s.auto_next_episode);
    assert_eq!(
        row_label(&rows_for(&s, 0), RowId::SkipIntro),
        i18n::text(i18n::Key::SettingSkipIntro)
    );
}

fn row_label(rows: &[Row], id: RowId) -> &'static str {
    rows[at(rows, id)].label
}

#[test]
fn the_passthrough_row_follows_the_clearer_dialogue_with_its_hint() {
    let rows = rows_for(&Settings::default(), 0);
    let i = at(&rows, RowId::AudioPassthrough);
    assert_eq!(i, at(&rows, RowId::ClearerDialogue) + 1);
    assert_eq!(i + 1, at(&rows, RowId::VolumeStep));
    assert_eq!(rows[i].label, i18n::text(i18n::Key::SettingPassthrough));
    assert_eq!(
        rows[i].hint,
        Some(i18n::text(i18n::Key::SettingPassthroughHint))
    );
    assert_eq!(rows[i].selected(), 0);
}

#[test]
fn the_slideshow_interval_row_saves_the_presets_and_shows_an_unlisted_value() {
    let mut s = Settings::default();
    let rows = rows_for(&s, 0);
    let i = at(&rows, RowId::SlideshowInterval);
    assert_eq!(
        rows[i].label,
        i18n::text(i18n::Key::SettingSlideshowInterval)
    );
    assert!(at(&rows, RowId::AutoNextEpisode) < i);
    assert_eq!(rows[i].option_count(), SLIDESHOW_INTERVALS.len());
    for (index, secs) in SLIDESHOW_INTERVALS.into_iter().enumerate() {
        let row = RowId::SlideshowInterval;
        assert!(apply_change(&mut s, Change { row, index }));
        assert_eq!(s.slideshow_interval_secs, secs);
        let rows = rows_for(&s, 0);
        assert_eq!(rows[at(&rows, row)].selected(), index);
    }
    // A value from the settings file that is not a preset stays in its place in the list.
    s.slideshow_interval_secs = 15;
    let rows = rows_for(&s, 0);
    let row = &rows[at(&rows, RowId::SlideshowInterval)];
    assert_eq!(row.option_count(), SLIDESHOW_INTERVALS.len() + 1);
    assert_eq!(row.selected(), 4);
    assert_eq!(row.selected_label(), i18n::seek_step(15));
}
