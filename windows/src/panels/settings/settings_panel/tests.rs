use super::values::WINDOW_SIZES;
use super::values::ui_language_index;
use super::values::{language_choice, language_options};
use super::*;
use crate::speech::gpu::GIB;
use crate::speech::gpu::Hardware;
use crate::speech::logic::Gpu;
use crate::speech::models;
use crate::speech::models::Capacity;
use crate::speech::models::CpuState;
use crate::strings::Key;
use crate::strings::Lang;
use lanterna_core::Settings;
use lanterna_core::SubtitleMode;
use lanterna_core::cast::Quality;
use lanterna_core::speech::CpuCheck;
use lanterna_core::speech::ModelChoice;
use lanterna_core::speech::TranslationChoice;
use lanterna_core::speech::TranslationModel;
use std::sync::Arc;

fn panel() -> SettingsPanel {
    let s = Settings {
        audio_languages: vec!["it".into()],
        subtitle_languages: vec!["it".into()],
        ..Settings::default()
    };
    SettingsPanel::new(rows_for(&s, s.auto_update.unwrap_or(true)), 700.0)
}

fn row_index(rows: &[Row], id: RowId) -> usize {
    rows.iter().position(|row| row.id == id).unwrap()
}

fn row_for(rows: &[Row], id: RowId) -> &Row {
    &rows[row_index(rows, id)]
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
        auto_update: Some(false),
        ..Settings::default()
    };
    let rows = rows_for(&s, false);
    let row = |id| row_for(&rows, id);
    assert_eq!(row(RowId::AudioLanguage).selected_label(), "Francese");
    assert_eq!(
        row(RowId::SubtitleLanguage).selected_label(),
        strings::no_language()
    );
    assert_eq!(row(RowId::SubtitleMode).selected(), 1);
    assert_eq!(row(RowId::RememberPosition).selected(), 0);
    assert_eq!(row(RowId::HardwareDecoding).selected(), 1);
    assert_eq!(row(RowId::WindowSize).label, strings::setting_window_size());
    assert_eq!(
        row(RowId::WindowSize).hint,
        Some(strings::setting_window_size_hint())
    );
    assert_eq!(
        row(RowId::WindowSize).selected_label(),
        strings::window_size_original()
    );
    assert_eq!(row(RowId::SeekStep).selected_label(), "10 s");
    assert_eq!(row(RowId::VolumeStep).selected_label(), "2 %");
    assert_eq!(row(RowId::AutoUpdate).selected(), 0);
    assert_eq!(row(RowId::AutoUpdate).label, strings::setting_auto_update());
    assert_eq!(row(RowId::TranslateAuto).selected(), 0);
    assert_eq!(
        row(RowId::TranslateAuto).label,
        strings::text(Key::SettingTranslateAuto)
    );
    assert_eq!(
        row(RowId::TranslateAuto).hint,
        Some(strings::text(Key::SettingTranslateAutoHint))
    );
}

#[test]
fn automatic_translation_switch_follows_speech_model_and_maps_both_values() {
    let mut settings = Settings::default();
    let rows = rows_for(&settings, true);
    let i = row_index(&rows, RowId::TranslateAuto);
    assert_eq!(i, row_index(&rows, RowId::TranslationModel) + 1);
    assert_eq!(rows[i].control, Control::Switch { on: false });
    let mut panel = SettingsPanel::new(rows, 700.0);
    for on in [true, false] {
        let change = Change {
            row: RowId::TranslateAuto,
            index: usize::from(on),
        };
        assert_eq!(panel.click(Part::Toggle(i)), Outcome::Changed(change));
        assert!(apply_change(&mut settings, change));
        assert_eq!(settings.translate_auto, on);
        assert_eq!(rows_for(&settings, true)[i].control, Control::Switch { on });
    }
}

#[test]
fn saving_subtitles_next_to_the_video_is_on_by_default_and_maps_both_values() {
    let mut settings = Settings::default();
    let rows = rows_for(&settings, true);
    let i = row_index(&rows, RowId::SaveSubtitles);
    assert_eq!(i, row_index(&rows, RowId::TranslateAuto) + 1);
    assert_eq!(rows[i].control, Control::Switch { on: true });
    assert_eq!(rows[i].label, strings::text(Key::SettingSaveSubtitles));
    assert_eq!(
        rows[i].hint,
        Some(strings::text(Key::SettingSaveSubtitlesHint))
    );
    for on in [false, true] {
        let change = Change {
            row: RowId::SaveSubtitles,
            index: usize::from(on),
        };
        assert!(apply_change(&mut settings, change));
        assert_eq!(settings.save_subtitles_next_to_video, on);
        assert_eq!(rows_for(&settings, true)[i].control, Control::Switch { on });
    }
}

#[test]
fn update_check_row_follows_auto_update_and_shows_the_status() {
    let s = Settings::default();
    let rows = rows_for(&s, true);
    assert_eq!(
        row_index(&rows, RowId::UpdateCheck),
        row_index(&rows, RowId::AutoUpdate) + 1
    );
    let version = env!("CARGO_PKG_VERSION");
    let cases = [
        (
            UpdateCheckStatus::Idle,
            strings::text_with(Key::UpdateCheckIdle, &[("version", version)]),
        ),
        (
            UpdateCheckStatus::Running,
            strings::text(Key::UpdateCheckRunning).to_string(),
        ),
        (
            UpdateCheckStatus::Latest,
            strings::text_with(Key::UpdateCheckLatest, &[("version", version)]),
        ),
        (
            UpdateCheckStatus::Ready("9.9.9".into()),
            strings::text_with(Key::UpdateCheckReady, &[("version", "9.9.9")]),
        ),
        (
            UpdateCheckStatus::Failed,
            strings::text(Key::UpdateCheckFailed).to_string(),
        ),
    ];
    for (status, expected) in cases {
        let rows = rows_with(&s, true, 0, &status, &ModelsView::unknown());
        let row = row_for(&rows, RowId::UpdateCheck);
        assert_eq!(row.label, strings::text(Key::SettingUpdateCheck));
        assert_eq!(
            row.control,
            Control::Action {
                value: expected,
                button: strings::text(Key::UpdateCheckNow),
                enabled: true
            }
        );
    }
}

#[test]
fn activating_the_update_check_row_reports_a_change_that_edits_nothing() {
    let rows = rows_for(&Settings::default(), true);
    let index = row_index(&rows, RowId::UpdateCheck);
    let mut p = SettingsPanel::new(rows, 700.0);
    assert_eq!(
        p.click(Part::Next(index)),
        Outcome::Changed(Change {
            row: RowId::UpdateCheck,
            index: 1
        })
    );
    let mut settings = Settings::default();
    assert!(!apply_change(
        &mut settings,
        Change {
            row: RowId::UpdateCheck,
            index: 1
        }
    ));
}

#[test]
fn ui_language_has_automatic_and_ten_endonyms() {
    let rows = rows_for(&Settings::default(), true);
    let row = row_for(&rows, RowId::UiLanguage);
    assert_eq!(row.id, RowId::UiLanguage);
    assert_eq!(row.label, "Lingua");
    let Control::Stepper { options, selected } = &row.control else {
        panic!("expected language stepper")
    };
    assert_eq!(*selected, 0);
    assert_eq!(
        options,
        &[
            "Automatica",
            "Italiano",
            "English",
            "Español",
            "Français",
            "Deutsch",
            "Português (Brasil)",
            "Русский",
            "简体中文",
            "日本語",
            "한국어",
        ]
    );
}

#[test]
fn ui_language_choices_round_trip_as_canonical_setting_codes() {
    let mut settings = Settings::default();
    for (index, code) in [
        "it", "en", "es", "fr", "de", "pt-BR", "ru", "zh-Hans", "ja", "ko",
    ]
    .into_iter()
    .enumerate()
    {
        let index = index + 1;
        assert!(apply_change(
            &mut settings,
            Change {
                row: RowId::UiLanguage,
                index
            }
        ));
        assert_eq!(settings.ui_language.as_deref(), Some(code));
        assert_eq!(
            row_for(&rows_for(&settings, true), RowId::UiLanguage).selected(),
            index
        );
    }
    assert!(apply_change(
        &mut settings,
        Change {
            row: RowId::UiLanguage,
            index: 0
        }
    ));
    assert_eq!(settings.ui_language, None);
    assert_eq!(
        row_for(&rows_for(&settings, true), RowId::UiLanguage).selected(),
        0
    );
    assert_eq!(ui_language_index(Some("pt_BR")), 6);
    assert_eq!(ui_language_index(Some("zh-TW")), 0);
}

#[test]
fn automatic_selection_uses_startup_fallbacks() {
    let mut settings = Settings {
        ui_language: Some("de".into()),
        ..Settings::default()
    };
    assert!(apply_change(
        &mut settings,
        Change {
            row: RowId::UiLanguage,
            index: 0
        }
    ));
    for (installer, system, expected) in [
        (Some("ja"), vec!["fr-FR".into()], Lang::Ja),
        (
            Some("unsupported"),
            vec!["zh-TW".into(), "fr-FR".into()],
            Lang::Fr,
        ),
        (None, vec![], Lang::En),
    ] {
        let choice = strings::choose_language(settings.ui_language.as_deref(), installer, &system);
        assert_eq!(choice, strings::choose_language(None, installer, &system));
        assert_eq!(choice.0, expected);
    }
}

#[test]
fn rows_relocalize_with_the_same_selected_preferences() {
    let settings = Settings {
        audio_languages: vec!["fr".into()],
        subtitle_languages: vec!["ja".into()],
        ..Settings::default()
    };
    let italian = rows_for(&settings, true);
    strings::set_language(Lang::De);
    let german = rows_for(&settings, true);
    let row = |id| row_for(&german, id);
    assert_eq!(row(RowId::UiLanguage).label, "Sprache");
    assert_eq!(row(RowId::UiLanguage).selected_label(), "Automatisch");
    assert_eq!(row(RowId::AudioLanguage).label, "Bevorzugte Audiosprache");
    assert_eq!(row(RowId::AudioLanguage).selected_label(), "Französisch");
    assert_eq!(row(RowId::SubtitleLanguage).selected_label(), "Japanisch");
    assert_eq!(
        row(RowId::HardwareDecoding).hint,
        Some(strings::text_in(Lang::De, Key::SettingHwdecHint))
    );
    assert_eq!(
        german.iter().map(Row::selected).collect::<Vec<_>>(),
        italian.iter().map(Row::selected).collect::<Vec<_>>(),
    );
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
fn the_cast_quality_row_writes_and_reads_the_settings() {
    let mut s = Settings::default();
    let row = |s: &Settings| {
        rows_for(s, true)
            .into_iter()
            .find(|r| r.id == RowId::CastQuality)
            .unwrap()
    };
    assert_eq!(row(&s).selected_label(), "Auto");
    assert_eq!(row(&s).option_count(), 4);
    for (index, (quality, label)) in [
        (1, (Quality::P1080, "1080p")),
        (2, (Quality::P720, "720p")),
        (3, (Quality::P2160, "4K")),
    ] {
        assert!(apply_change(
            &mut s,
            Change {
                row: RowId::CastQuality,
                index
            }
        ));
        assert_eq!(s.cast_quality, quality);
        assert_eq!(row(&s).selected_label(), label);
    }
    assert!(
        !apply_change(
            &mut s,
            Change {
                row: RowId::CastQuality,
                index: 3
            }
        ),
        "no change, no save"
    );
    assert!(apply_change(
        &mut s,
        Change {
            row: RowId::CastQuality,
            index: 0
        }
    ));
    assert_eq!(s.cast_quality, Quality::Auto);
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
    assert!(apply_change(
        &mut s,
        Change {
            row: RowId::AutoUpdate,
            index: 0
        }
    ));
    assert_eq!(s.auto_update, Some(false));
    assert!(!apply_change(
        &mut s,
        Change {
            row: RowId::AutoUpdate,
            index: 0
        }
    ));
    assert!(apply_change(
        &mut s,
        Change {
            row: RowId::AutoUpdate,
            index: 1
        }
    ));
    assert_eq!(s.auto_update, Some(true));
}

#[test]
fn window_size_choices_update_the_settings_and_the_stepper() {
    let mut s = Settings::default();
    for (index, (size, label)) in WINDOW_SIZES.into_iter().enumerate() {
        let change = Change {
            row: RowId::WindowSize,
            index,
        };
        assert!(apply_change(&mut s, change));
        assert_eq!(s.window_size, size);
        assert_eq!(
            row_for(&rows_for(&s, true), RowId::WindowSize).selected_label(),
            label()
        );
        assert!(!apply_change(&mut s, change));
    }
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
    assert_eq!(
        p.key(PanelKey::Activate),
        Outcome::Changed(Change {
            row: RowId::UpdateCheck,
            index: 1
        })
    );
    p.key(PanelKey::Up);
    assert_eq!(
        p.key(PanelKey::Activate),
        Outcome::Changed(Change {
            row: RowId::AutoUpdate,
            index: 0
        })
    );
    p.key(PanelKey::Up);
    assert_eq!(p.focus, Stop::Row(row_index(&p.rows, RowId::WindowSize)));
    assert_eq!(
        p.key(PanelKey::Left),
        Outcome::Changed(Change {
            row: RowId::WindowSize,
            index: 0
        })
    );
    assert_eq!(
        p.key(PanelKey::Left),
        Outcome::Changed(Change {
            row: RowId::WindowSize,
            index: 3
        })
    );
    p.focus = Stop::Row(row_index(&p.rows, RowId::VolumeStep));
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
    p.focus = Stop::Row(row_index(&p.rows, RowId::RememberPosition));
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
fn steppers_wrap_and_mouse_hides_the_focus_ring() {
    let mut p = panel();
    p.focus_visible = true;
    let language = row_index(&p.rows, RowId::UiLanguage);
    let subtitle = row_index(&p.rows, RowId::SubtitleMode);
    let last = p.rows[language].option_count() - 1;
    assert_eq!(
        p.click(Part::Previous(language)),
        Outcome::Changed(Change {
            row: RowId::UiLanguage,
            index: last
        })
    );
    assert!(!p.focus_visible);
    assert_eq!(
        p.click(Part::Next(language)),
        Outcome::Changed(Change {
            row: RowId::UiLanguage,
            index: 0
        })
    );
    assert_eq!(
        p.click(Part::Segment(subtitle, 2)),
        Outcome::Changed(Change {
            row: RowId::SubtitleMode,
            index: 2
        })
    );
    assert_eq!(p.click(Part::Segment(subtitle, 2)), Outcome::None);
    assert_eq!(p.click(Part::Close), Outcome::Close);
}

#[test]
fn hit_testing_follows_the_scroll_and_ignores_rows_under_the_header() {
    let mut p = SettingsPanel::new(rows_for(&Settings::default(), true), 400.0);
    let part = Part::Segment(row_index(&p.rows, RowId::SeekStep), 1);
    let parts = p.parts();
    let seg = parts
        .iter()
        .find(|(candidate, _)| *candidate == part)
        .map(|(_, r)| *r)
        .unwrap();
    let (cx, cy) = seg.center();
    assert_eq!(p.hit(cx, cy), Some(part));
    assert!(p.max_scroll() > 100.0, "400 dip cannot hold all rows");
    p.scroll_by(30.0);
    assert_eq!(p.hit(cx, cy - p.scroll), Some(part));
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
fn new_global_options_round_trip_in_titled_groups() {
    let mut s = Settings::default();
    for (row, index) in [
        (RowId::SubtitleSize, 3),
        (RowId::SubtitleBackground, 1),
        (RowId::RememberRecent, 0),
        (RowId::ClearerDialogue, 1),
    ] {
        assert!(apply_change(&mut s, Change { row, index }));
        assert_eq!(row_for(&rows_for(&s, true), row).selected(), index);
    }
    assert_eq!(s.subtitle_scale, lanterna_core::SubtitleSize::ExtraLarge);
    assert!(s.subtitle_background && s.clearer_dialogue && !s.remember_recent);
    let rows = rows_for(&s, true);
    assert_eq!(
        rows.iter()
            .filter_map(|row| row.id.heading())
            .collect::<Vec<_>>(),
        [
            Key::MenuPlayback,
            Key::MenuAudio,
            Key::MenuSubtitles,
            Key::ShortcutsWindow
        ]
    );
}

#[test]
fn focusing_a_hidden_row_scrolls_it_into_view() {
    let mut p = SettingsPanel::new(rows_for(&Settings::default(), true), 300.0);
    let row_stops = p.stops().len() - 1;
    for _ in 0..row_stops - 1 {
        p.key(PanelKey::Down);
        let Stop::Row(i) = p.focus else {
            panic!("a row has the focus")
        };
        let r = p.control_rect(i);
        assert!(
            r.y >= theme::SETTINGS_HEADER_H && r.bottom() <= 300.0,
            "focused row {r:?} is visible"
        );
    }
}

fn hw(
    gpu_kind: Gpu,
    gpu_name: &str,
    vram: u64,
    avx2: bool,
    logical: u32,
    ram_total: u64,
) -> Arc<Hardware> {
    use crate::speech::gpu::{CpuInfo, GpuInfo};
    Arc::new(Hardware {
        gpu: GpuInfo {
            kind: gpu_kind,
            name: gpu_name.into(),
            vram,
            index: 0,
        },
        cpu: CpuInfo {
            name: "AMD Ryzen 5 3600".into(),
            logical,
            avx2,
            ram_total,
        },
    })
}

fn view_for(hardware: Arc<Hardware>, ram_available: u64, saved: Option<&CpuCheck>) -> ModelsView {
    ModelsView::from_hardware(Some(hardware), ram_available, saved)
}

#[test]
fn disabled_accessor_is_bounds_safe() {
    let empty = Control::Segmented {
        options: vec!["A".into(), "B".into()],
        selected: 0,
        disabled: Vec::new(),
        stored: None,
    };
    assert!(!empty.is_disabled(0) && !empty.is_disabled(1) && !empty.is_disabled(99));

    let partial = Control::Segmented {
        options: vec!["A".into(), "B".into(), "C".into()],
        selected: 0,
        disabled: vec![false, true],
        stored: None,
    };
    assert!(!partial.is_disabled(0));
    assert!(partial.is_disabled(1));
    assert!(!partial.is_disabled(2));
    assert!(!partial.is_disabled(50));

    assert!(!Control::Switch { on: true }.is_disabled(0));
    assert!(!Control::Info { value: "x".into() }.is_disabled(0));
}

#[test]
fn a_disabled_segment_ignores_click_keys_and_activation() {
    let s = Settings::default();
    // 6 GiB card: TranslationModel has [Auto (en), Light (en), Accurate (dis)].
    let models = view_for(
        hw(Gpu::Discrete, "RX 5600 XT", 6 * GIB, true, 12, 16 * GIB),
        8 * GIB,
        None,
    );
    let rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &models);
    let tr_i = row_index(&rows, RowId::TranslationModel);
    let mut p = SettingsPanel::new(rows, 1400.0);
    p.focus = Stop::Row(0);
    p.focus_visible = true;

    // Disabled segment is absent from clickable parts / hit testing.
    let disabled_rect = p.segment_rect(tr_i, 2).unwrap();
    let (dx, dy) = disabled_rect.center();
    assert_eq!(p.hit(dx, dy), None, "hit() ignores a disabled segment");

    // Direct click on disabled segment leaves selection, focus and focus_visible untouched.
    assert_eq!(p.click(Part::Segment(tr_i, 2)), Outcome::None);
    assert_eq!(p.rows[tr_i].selected(), 0);
    assert_eq!(p.focus, Stop::Row(0));
    assert!(p.focus_visible);

    // Moving to the row and using arrows / Activate skips disabled segment 2.
    p.focus = Stop::Row(tr_i);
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
        "Right cannot enter disabled segment 2"
    );
    assert_eq!(p.rows[tr_i].selected(), 1);
    assert_eq!(
        p.key(PanelKey::Activate),
        Outcome::Changed(Change {
            row: RowId::TranslationModel,
            index: 0
        })
    );

    // When both Light and Accurate are disabled, arrows and Activate stay on Auto.
    let unfit = view_for(hw(Gpu::None, "", 0, false, 12, 16 * GIB), 8 * GIB, None);
    let mut p2 = SettingsPanel::new(
        rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &unfit),
        1400.0,
    );
    let tr2 = row_index(&p2.rows, RowId::TranslationModel);
    p2.focus = Stop::Row(tr2);
    assert_eq!(p2.key(PanelKey::Right), Outcome::None);
    assert_eq!(p2.key(PanelKey::Left), Outcome::None);
    assert_eq!(p2.key(PanelKey::Activate), Outcome::None);
    assert_eq!(p2.click(Part::Segment(tr2, 1)), Outcome::None);
    assert_eq!(p2.click(Part::Segment(tr2, 2)), Outcome::None);
    assert_eq!(p2.rows[tr2].selected(), 0);

    // Middle segment disabled (SpeechModel on no-GPU: [Auto (en), Accurate (dis), Fast (en)]):
    // Right/Left/Activate jump over segment 1 cleanly.
    let sp = row_index(&p2.rows, RowId::SpeechModel);
    p2.focus = Stop::Row(sp);
    assert_eq!(
        p2.key(PanelKey::Right),
        Outcome::Changed(Change {
            row: RowId::SpeechModel,
            index: 2
        })
    );
    assert_eq!(
        p2.key(PanelKey::Left),
        Outcome::Changed(Change {
            row: RowId::SpeechModel,
            index: 0
        })
    );
    assert_eq!(
        p2.key(PanelKey::Activate),
        Outcome::Changed(Change {
            row: RowId::SpeechModel,
            index: 2
        })
    );
    assert_eq!(p2.click(Part::Segment(sp, 1)), Outcome::None);
}

#[test]
fn focus_skips_the_info_row() {
    let mut p = panel();
    let gpu_i = row_index(&p.rows, RowId::GraphicsCard);
    let speech_i = row_index(&p.rows, RowId::SpeechModel);
    let tr_i = row_index(&p.rows, RowId::TranslationModel);
    assert!(matches!(p.rows[gpu_i].control, Control::Info { .. }));
    assert!(!p.stops().contains(&Stop::Row(gpu_i)));
    assert!(p.parts().iter().all(|(part, _)| !matches!(
        part,
        Part::Segment(i, _) | Part::Previous(i) | Part::Next(i) | Part::Toggle(i) if *i == gpu_i
    )));
    assert_eq!(p.choose(gpu_i, 0), Outcome::None);

    p.focus = Stop::Row(speech_i);
    p.key(PanelKey::Down);
    assert_eq!(p.focus, Stop::Row(tr_i), "Down skips GraphicsCard");
    p.key(PanelKey::Up);
    assert_eq!(p.focus, Stop::Row(speech_i), "Up skips GraphicsCard");
}

#[test]
fn rows_follow_the_hardware() {
    strings::set_language(Lang::En);
    let s = Settings::default();

    // Unknown hardware: no disabled segments, GraphicsCard says "Checking PC…".
    let unknown = rows_for(&s, true);
    assert_eq!(
        row_for(&unknown, RowId::GraphicsCard).selected_label(),
        strings::text(Key::GraphicsCardReading)
    );
    assert!(!row_for(&unknown, RowId::SpeechModel).is_disabled(1));
    assert!(!row_for(&unknown, RowId::TranslationModel).is_disabled(1));
    assert!(!row_for(&unknown, RowId::TranslationModel).is_disabled(2));
    assert!(!unknown.iter().any(|r| r.id == RowId::ProcessorCheck));

    // 12 GiB discrete GPU: all enabled, no slowdown note, no ProcessorCheck.
    let v12 = view_for(
        hw(
            Gpu::Discrete,
            "AMD Radeon RX 6700 XT",
            12 * GIB,
            true,
            12,
            16 * GIB,
        ),
        8 * GIB,
        None,
    );
    let r12 = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &v12);
    assert_eq!(
        row_for(&r12, RowId::GraphicsCard).selected_label(),
        "AMD Radeon RX 6700 XT · 12 GB"
    );
    assert!(!row_for(&r12, RowId::SpeechModel).is_disabled(1));
    let tr12 = row_for(&r12, RowId::TranslationModel);
    assert!(!tr12.is_disabled(1) && !tr12.is_disabled(2));
    assert_eq!(
        tr12.hint_text(),
        Some(strings::text(Key::TranslationModelHintGpu))
    );
    assert!(!r12.iter().any(|r| r.id == RowId::ProcessorCheck));

    // 8 GiB discrete GPU (7.9 GiB reported): Accurate enabled with slowdown note, no ProcessorCheck.
    let v8 = view_for(
        hw(
            Gpu::Discrete,
            "RTX 4060",
            7 * GIB + 9 * GIB / 10,
            true,
            12,
            16 * GIB,
        ),
        8 * GIB,
        None,
    );
    let r8 = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &v8);
    assert_eq!(
        row_for(&r8, RowId::GraphicsCard).selected_label(),
        "RTX 4060 · 8 GB"
    );
    let tr8 = row_for(&r8, RowId::TranslationModel);
    assert!(!tr8.is_disabled(1) && !tr8.is_disabled(2));
    assert_eq!(
        tr8.hint_text(),
        Some(strings::text(Key::TranslationModelHint8gb))
    );
    assert!(!r8.iter().any(|r| r.id == RowId::ProcessorCheck));

    // 6 GiB discrete GPU: Light enabled (GPU), Accurate disabled with 7.5 GB reason, no ProcessorCheck.
    let v6 = view_for(
        hw(Gpu::Discrete, "GTX 1660", 6 * GIB, true, 12, 16 * GIB),
        8 * GIB,
        None,
    );
    let r6 = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &v6);
    let tr6 = row_for(&r6, RowId::TranslationModel);
    assert!(!tr6.is_disabled(1) && tr6.is_disabled(2));
    let hint6 = tr6.hint_text().unwrap();
    assert!(hint6.contains("7.5"), "{hint6}");
    assert!(!r6.iter().any(|r| r.id == RowId::ProcessorCheck));

    // No GPU + fit CPU (passed calibration): GraphicsCard none, Speech Accurate disabled,
    // Translation Light on CPU, Accurate disabled, ProcessorCheck visible with result.
    let passed = CpuCheck {
        cpu: "AMD Ryzen 5 3600".into(),
        model: TranslationModel::Light.id().into(),
        secs: 11.3,
        limit: models::CALIBRATION_MAX_SECS,
    };
    let v_cpu = view_for(
        hw(Gpu::None, "", 0, true, 12, 16 * GIB),
        8 * GIB,
        Some(&passed),
    );
    let r_cpu = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &v_cpu);
    assert_eq!(
        row_for(&r_cpu, RowId::GraphicsCard).selected_label(),
        strings::text(Key::GraphicsCardNone)
    );
    assert!(row_for(&r_cpu, RowId::SpeechModel).is_disabled(1));
    assert_eq!(
        row_for(&r_cpu, RowId::SpeechModel).hint_text(),
        Some(strings::text(Key::SpeechAccurateNeedsGpu))
    );
    let tr_cpu = row_for(&r_cpu, RowId::TranslationModel);
    assert!(!tr_cpu.is_disabled(1) && tr_cpu.is_disabled(2));
    let proc_row = row_for(&r_cpu, RowId::ProcessorCheck);
    assert!(
        proc_row.selected_label().contains("11.3") && proc_row.selected_label().contains("OK"),
        "{}",
        proc_row.selected_label()
    );

    // No GPU + unfit CPU (no AVX2): both Light and Accurate disabled with their real causes, no ProcessorCheck.
    let v_unfit = view_for(hw(Gpu::None, "", 0, false, 12, 16 * GIB), 8 * GIB, None);
    let r_unfit = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &v_unfit);
    let tr_unfit = row_for(&r_unfit, RowId::TranslationModel);
    assert!(tr_unfit.is_disabled(1) && tr_unfit.is_disabled(2));
    let hint_unfit = tr_unfit.hint_text().unwrap();
    assert!(
        hint_unfit.contains("AVX2") && hint_unfit.contains("7.5"),
        "{hint_unfit}"
    );
    assert!(!r_unfit.iter().any(|r| r.id == RowId::ProcessorCheck));
}

#[test]
fn processor_check_row_shows_that_it_is_measuring_and_disables_its_button() {
    strings::set_language(Lang::En);
    let s = Settings {
        translate_auto: false,
        ..Settings::default()
    };
    let checks = |secs: f64| CpuCheck {
        cpu: "AMD Ryzen 5 3600".into(),
        model: TranslationModel::Light.id().into(),
        secs,
        limit: models::CALIBRATION_MAX_SECS,
    };
    let passed = checks(11.3);
    let slow = checks(25.4);
    // The outcomes a calibration can end with: OK, too slow, and failed or cancelled (nothing saved).
    for saved in [None, Some(&passed), Some(&slow)] {
        let view = view_for(hw(Gpu::None, "", 0, true, 12, 16 * GIB), 8 * GIB, saved);
        let build = |calibrating: bool| {
            rows_with(
                &s,
                true,
                0,
                &UpdateCheckStatus::Idle,
                &view.clone().with_calibrating(calibrating),
            )
        };

        let rows = build(true);
        let idx = row_index(&rows, RowId::ProcessorCheck);
        assert!(
            matches!(&rows[idx].control, Control::Action { value, enabled: false, .. } if value == strings::text(Key::ProcessorCheckRunning)),
            "{:?}",
            rows[idx].control
        );
        let mut p = SettingsPanel::new(rows, 900.0);
        assert_eq!(
            p.click(Part::Next(idx)),
            Outcome::None,
            "a disabled button starts nothing"
        );
        assert!(!p.parts().iter().any(|(part, _)| *part == Part::Next(idx)));

        let rows = build(false);
        let idx = row_index(&rows, RowId::ProcessorCheck);
        assert!(
            matches!(&rows[idx].control, Control::Action { value, enabled: true, .. } if value != strings::text(Key::ProcessorCheckRunning)),
            "{:?}",
            rows[idx].control
        );
        let mut p = SettingsPanel::new(rows, 900.0);
        assert_eq!(
            p.click(Part::Next(idx)),
            Outcome::Changed(Change {
                row: RowId::ProcessorCheck,
                index: 1
            })
        );
    }
}

#[test]
fn processor_check_row_survives_a_failed_calibration_and_needs_no_film() {
    strings::set_language(Lang::En);
    let s = Settings {
        translate_auto: false,
        ..Settings::default()
    };
    let slow = CpuCheck {
        cpu: "AMD Ryzen 5 3600".into(),
        model: TranslationModel::Light.id().into(),
        secs: 25.4,
        limit: models::CALIBRATION_MAX_SECS,
    };
    let models = view_for(
        hw(Gpu::None, "", 0, true, 12, 16 * GIB),
        8 * GIB,
        Some(&slow),
    );
    assert_eq!(models.cpu, CpuState::TooSlow);
    assert!(
        models.cpu_eligible,
        "eligibility follows hardware requirements, not calibration speed"
    );

    // Even though choose() returns None after TooSlow, ProcessorCheck stays visible with Run again.
    let cap = Capacity {
        gpu: Gpu::None,
        vram: 0,
        cpu: models.cpu,
    };
    let plan = lanterna_core::speech::model_policy::choose_translation(
        s.translation_choice,
        &cap,
        models::POLICY,
    );
    assert_eq!(plan, None);

    let rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &models);
    let idx = row_index(&rows, RowId::ProcessorCheck);
    let row = &rows[idx];
    assert!(
        matches!(&row.control, Control::Action { value, button, .. } if value.contains("25.4") && value.contains("too slow") && *button == strings::text(Key::ProcessorCheckRun)),
        "{:?}",
        row.control
    );
    let mut p = SettingsPanel::new(rows, 900.0);
    assert_eq!(
        p.click(Part::Next(idx)),
        Outcome::Changed(Change {
            row: RowId::ProcessorCheck,
            index: 1
        })
    );
    let mut s_copy = s.clone();
    assert!(!apply_change(
        &mut s_copy,
        Change {
            row: RowId::ProcessorCheck,
            index: 1
        }
    ));
}

#[test]
fn row_order_in_the_subtitles_section() {
    let s = Settings::default();
    let subtitles_ids = |rows: &[Row]| -> Vec<RowId> {
        let start = row_index(rows, RowId::SpeechModel);
        let end = row_index(rows, RowId::SpeechSpace);
        rows[start..=end].iter().map(|r| r.id).collect()
    };

    let gpu_models = view_for(
        hw(Gpu::Discrete, "RX 6700 XT", 12 * GIB, true, 12, 16 * GIB),
        8 * GIB,
        None,
    );
    let gpu_rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &gpu_models);
    assert_eq!(
        subtitles_ids(&gpu_rows),
        [
            RowId::SpeechModel,
            RowId::GraphicsCard,
            RowId::TranslationModel,
            RowId::TranslateAuto,
            RowId::SaveSubtitles,
            RowId::SpeechSpace
        ]
    );

    let cpu_models = view_for(hw(Gpu::None, "", 0, true, 12, 16 * GIB), 8 * GIB, None);
    let cpu_rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &cpu_models);
    assert_eq!(
        subtitles_ids(&cpu_rows),
        [
            RowId::SpeechModel,
            RowId::GraphicsCard,
            RowId::TranslationModel,
            RowId::ProcessorCheck,
            RowId::TranslateAuto,
            RowId::SaveSubtitles,
            RowId::SpeechSpace,
        ]
    );
}

#[test]
fn removed_row_ids_are_not_reused() {
    let all = [
        RowId::AudioLanguage,
        RowId::SubtitleLanguage,
        RowId::SubtitleMode,
        RowId::RememberPosition,
        RowId::HardwareDecoding,
        RowId::WindowSize,
        RowId::SeekStep,
        RowId::VolumeStep,
        RowId::AutoUpdate,
        RowId::UiLanguage,
        RowId::CastQuality,
        RowId::SubtitleSize,
        RowId::SubtitleBackground,
        RowId::RememberRecent,
        RowId::ClearerDialogue,
        RowId::SpeechModel,
        RowId::SpeechSpace,
        RowId::UpdateCheck,
        RowId::TranslateAuto,
        RowId::TranslationModel,
        RowId::GraphicsCard,
        RowId::ProcessorCheck,
        RowId::SaveSubtitles,
        RowId::SkipIntro,
        RowId::AutoNextEpisode,
    ];
    let mut ids: Vec<usize> = all.iter().map(|r| *r as usize).collect();
    assert!(
        !ids.contains(&17) && !ids.contains(&18),
        "removed ids 17 and 18 must never be reused"
    );
    assert_eq!(RowId::TranslationModel as usize, 21);
    assert_eq!(RowId::GraphicsCard as usize, 22);
    assert_eq!(RowId::ProcessorCheck as usize, 23);
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), all.len());
}

#[test]
fn long_localized_hints_wrap_and_show_every_reason() {
    let s = Settings::default();
    let unfit = view_for(hw(Gpu::None, "", 0, false, 12, 16 * GIB), 8 * GIB, None);
    for lang in [Lang::De, Lang::Ja] {
        strings::set_language(lang);
        let rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &unfit);
        let tr_i = row_index(&rows, RowId::TranslationModel);
        let tr = &rows[tr_i];
        let hint = tr.hint_text().expect("disabled choices must explain why");
        assert!(
            hint.contains(strings::text(Key::TranslationCpuNoAvx2)),
            "{lang:?}: missing CPU reason in {hint:?}"
        );
        assert!(
            hint.contains(strings::text(Key::TranslationModelAccurate)),
            "{lang:?}: missing Accurate reason in {hint:?}"
        );
        assert!(
            hint.contains(&lanterna_core::common::messages::format_gib(
                &strings::word,
                7.5
            )),
            "{lang:?}: missing 7.5 GB threshold in {hint:?}"
        );
        assert!(
            tr.hint_height() > 18.0,
            "{lang:?}: multi-reason hint must wrap past 18 px, got {}",
            tr.hint_height()
        );

        let panel = SettingsPanel::new(rows, 900.0);
        let tr_ctrl = panel.control_rect(tr_i);
        let next_top = panel.row_top(tr_i + 1);
        assert!(
            tr_ctrl.bottom() <= next_top,
            "{lang:?}: wrapped row must not overlap the next row"
        );
    }
}

#[test]
fn a_saved_choice_that_no_longer_fits_shows_auto() {
    let s = Settings {
        translation_choice: TranslationChoice::Accurate,
        speech_model: ModelChoice::Accurate,
        ..Settings::default()
    };
    let card_6gb = view_for(
        hw(Gpu::Discrete, "GTX 1660", 6 * GIB, true, 12, 16 * GIB),
        8 * GIB,
        None,
    );
    let rows_6gb = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &card_6gb);
    let tr = row_for(&rows_6gb, RowId::TranslationModel);
    assert_eq!(tr.selected(), 0, "saved Accurate on 6 GiB displays as Auto");
    assert!(tr.is_disabled(2));
    assert_eq!(
        s.translation_choice,
        TranslationChoice::Accurate,
        "saved setting is not overwritten"
    );

    let no_gpu = view_for(hw(Gpu::None, "", 0, true, 12, 16 * GIB), 8 * GIB, None);
    let rows_no_gpu = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &no_gpu);
    let sp = row_for(&rows_no_gpu, RowId::SpeechModel);
    assert_eq!(
        sp.selected(),
        0,
        "saved speech Accurate without GPU displays as Auto"
    );
    assert!(sp.is_disabled(1));
    assert_eq!(s.speech_model, ModelChoice::Accurate);
}

#[test]
fn focus_is_restored_by_row_id_after_a_rebuild() {
    let s = Settings::default();
    let gpu_models = view_for(
        hw(Gpu::Discrete, "RX 6700 XT", 12 * GIB, true, 12, 16 * GIB),
        8 * GIB,
        None,
    );
    let cpu_models = view_for(hw(Gpu::None, "", 0, true, 12, 16 * GIB), 8 * GIB, None);

    let gpu_rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &gpu_models);
    let mut p = SettingsPanel::new(gpu_rows, 700.0);
    let auto_before = row_index(&p.rows, RowId::TranslateAuto);
    p.focus = Stop::Row(auto_before);

    // Rebuild with ProcessorCheck inserted right before TranslateAuto -> focus tracks RowId::TranslateAuto.
    let cpu_rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &cpu_models);
    let auto_after = row_index(&cpu_rows, RowId::TranslateAuto);
    assert_eq!(auto_after, auto_before + 1);
    p.set_rows(cpu_rows);
    assert_eq!(p.focus, Stop::Row(auto_after));
    assert_eq!(p.rows[auto_after].id, RowId::TranslateAuto);

    // Focus ProcessorCheck, then rebuild without it -> focus moves to a valid non-Info stop.
    let proc_i = row_index(&p.rows, RowId::ProcessorCheck);
    p.focus = Stop::Row(proc_i);
    p.set_rows(rows_with(
        &s,
        true,
        0,
        &UpdateCheckStatus::Idle,
        &gpu_models,
    ));
    assert!(
        p.stops().contains(&p.focus),
        "focus must always be a valid stop after rebuild: {:?}",
        p.focus
    );
    if let Stop::Row(i) = p.focus {
        assert!(!matches!(p.rows[i].control, Control::Info { .. }));
    }
}

#[test]
fn height_cache_measures_each_text_once_per_width_and_language() {
    let mut cache = model::HeightCache::default();
    let calls = std::cell::Cell::new(0u32);
    let ask = |cache: &mut model::HeightCache, lang, text: &str, width| {
        cache.get_or_measure(lang, text, width, || {
            calls.set(calls.get() + 1);
            20.0 + calls.get() as f32
        })
    };
    let first = ask(&mut cache, Lang::En, "a hint", 300.0);
    assert_eq!(ask(&mut cache, Lang::En, "a hint", 300.0), first);
    assert_eq!(
        calls.get(),
        1,
        "a repeated question is answered from the cache"
    );
    ask(&mut cache, Lang::En, "another hint", 300.0);
    ask(&mut cache, Lang::En, "a hint", 250.0);
    assert_eq!(calls.get(), 3, "a new text or a new width is measured");
    ask(&mut cache, Lang::Fr, "a hint", 300.0);
    assert_eq!(calls.get(), 4, "a language change drops what was measured");
    ask(&mut cache, Lang::En, "a hint", 300.0);
    assert_eq!(calls.get(), 5);
}

#[test]
fn a_rebuild_keeps_the_press_and_the_hover_on_the_same_row() {
    let s = Settings::default();
    let rows = rows_for(&s, true);
    let mut p = SettingsPanel::new(rows.clone(), 700.0);
    let toggle = rows
        .iter()
        .position(|r| matches!(r.control, Control::Switch { .. }))
        .unwrap();
    p.pressed = Some(Part::Toggle(toggle));
    p.hot = Some(Part::Toggle(toggle));
    p.set_rows(rows.clone());
    assert_eq!(p.pressed, Some(Part::Toggle(toggle)));
    assert_eq!(p.hot, Some(Part::Toggle(toggle)));

    // A row inserted before it moves the control: the press follows the row, not the index.
    let mut shifted = rows.clone();
    shifted.insert(0, shifted[toggle].clone());
    shifted[0].id = RowId::ProcessorCheck;
    p.set_rows(shifted);
    assert_eq!(p.pressed, Some(Part::Toggle(toggle + 1)));
    assert_eq!(p.hot, Some(Part::Toggle(toggle + 1)));

    // The row is gone: nothing stays pressed.
    let without: Vec<Row> = p
        .rows
        .iter()
        .filter(|r| r.id != rows[toggle].id)
        .cloned()
        .collect();
    p.set_rows(without);
    assert_eq!(p.pressed, None);
    assert_eq!(p.hot, None);
}

#[test]
fn choosing_the_shown_value_replaces_a_saved_one_that_cannot_run() {
    let mut s = Settings {
        speech_model: ModelChoice::Accurate,
        ..Settings::default()
    };
    let no_gpu = view_for(hw(Gpu::None, "", 0, true, 12, 16 * GIB), 8 * GIB, None);
    let rows = rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &no_gpu);
    let i = row_index(&rows, RowId::SpeechModel);
    let mut p = SettingsPanel::new(rows, 700.0);
    assert_eq!(p.rows[i].selected(), 0, "the saved Accurate shows as Auto");

    let outcome = p.choose(i, 0);
    let Outcome::Changed(change) = outcome else {
        panic!("choosing the shown option must report a change, got {outcome:?}");
    };
    assert!(apply_change(&mut s, change));
    assert_eq!(s.speech_model, ModelChoice::Auto);
    assert_eq!(p.choose(i, 0), Outcome::None, "now it really is unchanged");
}

#[test]
fn page_and_home_end_keys_scroll_the_rows() {
    let mut p = panel();
    p.set_height(300.0);
    assert!(p.max_scroll() > 0.0);
    p.scroll_key(Scroll::Page(1));
    assert!(p.scroll > 0.0);
    p.scroll_key(Scroll::End);
    assert_eq!(p.scroll, p.max_scroll());
    p.scroll_key(Scroll::Home);
    assert_eq!(p.scroll, 0.0);
}

#[test]
fn series_rows_default_to_ask_and_automatic_next_episode_and_round_trip() {
    let mut s = Settings::default();
    let rows = rows_for(&s, true);
    assert_eq!(row_for(&rows, RowId::SkipIntro).selected(), 0);
    assert_eq!(row_for(&rows, RowId::AutoNextEpisode).selected(), 1);
    assert!(apply_change(
        &mut s,
        Change {
            row: RowId::SkipIntro,
            index: 1
        }
    ));
    assert!(apply_change(
        &mut s,
        Change {
            row: RowId::AutoNextEpisode,
            index: 0
        }
    ));
    assert_eq!(s.skip_intro, lanterna_core::SkipMode::Auto);
    assert!(!s.auto_next_episode);
    let rows = rows_for(&s, true);
    assert_eq!(row_for(&rows, RowId::SkipIntro).selected(), 1);
    assert_eq!(row_for(&rows, RowId::AutoNextEpisode).selected(), 0);
}

#[test]
fn slideshow_interval_row_round_trips_presets_and_shows_unlisted_value_as_is() {
    strings::set_language(strings::Lang::En);
    let mut s = Settings::default();
    assert_eq!(s.slideshow_interval_secs, 5);
    let rows = rows_for(&s, true);
    let row = row_for(&rows, RowId::SlideshowInterval);
    assert_eq!(row.label, "Slideshow interval");
    assert_eq!(row.selected_label(), "5 s");

    // Round-trip every preset value.
    for (idx, &secs) in lanterna_core::settings::choices::SLIDESHOW_INTERVALS
        .iter()
        .enumerate()
    {
        let mut s = Settings::default();
        apply_change(
            &mut s,
            Change {
                row: RowId::SlideshowInterval,
                index: idx,
            },
        );
        assert_eq!(s.slideshow_interval_secs, secs);
        let rows = rows_for(&s, true);
        let row = row_for(&rows, RowId::SlideshowInterval);
        assert_eq!(row.selected(), idx);
        assert_eq!(row.selected_label(), format!("{secs} s"));
    }

    // Unlisted value (15 s) is shown as is and stepping moves to the next preset (20 s).
    s.slideshow_interval_secs = 15;
    let rows = rows_for(&s, true);
    let idx = row_index(&rows, RowId::SlideshowInterval);
    assert_eq!(rows[idx].selected_label(), "15 s");
    let mut p = SettingsPanel::new(rows, 700.0);
    let Outcome::Changed(change) = p.click(Part::Next(idx)) else {
        panic!("stepping from unlisted value must report a change");
    };
    assert!(apply_change(&mut s, change));
    assert_eq!(s.slideshow_interval_secs, 20);
}
