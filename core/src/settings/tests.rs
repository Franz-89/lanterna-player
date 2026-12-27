use super::*;

#[test]
fn creates_file_with_defaults_when_missing() {
    let dir = tempfile::tempdir().unwrap();
    let s = Settings::load(dir.path()).unwrap();
    assert_eq!(s.volume, 100);
    assert_eq!(s.subtitle_mode, SubtitleMode::Auto);
    assert!(s.audio_languages.contains(&"en".to_string()));
    assert!(dir.path().join(SETTINGS_FILE).exists());
    assert_eq!(Settings::load(dir.path()).unwrap(), s);
}

#[test]
fn fills_missing_and_ignores_unknown_keys() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(SETTINGS_FILE),
        "volume = 80\nsubtitle_mode = \"always\"\nfuture_key = true\n",
    )
    .unwrap();
    let s = Settings::load(dir.path()).unwrap();
    assert_eq!(s.volume, 80);
    assert_eq!(s.subtitle_mode, SubtitleMode::Always);
    assert_eq!(s.window_size, WindowSize::Original);
    assert_eq!(s.seek_step_secs, 5);
    assert!(s.remember_position);
    assert_eq!(s.subtitle_scale, SubtitleSize::Normal);
    assert!(!s.subtitle_background);
    assert!(s.remember_recent);
    assert!(!s.clearer_dialogue);
    assert_eq!(s.audio_device, None);
    assert!(
        s.level_horizon,
        "the horizon is levelled unless the user turns it off"
    );
}

#[test]
fn turning_off_the_horizon_levelling_is_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let s = Settings {
        level_horizon: false,
        ..Settings::default()
    };
    s.save(dir.path()).unwrap();
    assert!(
        std::fs::read_to_string(dir.path().join(SETTINGS_FILE))
            .unwrap()
            .contains("level_horizon = false")
    );
    assert!(!Settings::load(dir.path()).unwrap().level_horizon);
}

#[test]
fn playback_preferences_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    for (subtitle_scale, name, scale) in [
        (SubtitleSize::Small, "small", 0.75),
        (SubtitleSize::Normal, "normal", 1.0),
        (SubtitleSize::Large, "large", 1.25),
        (SubtitleSize::ExtraLarge, "extralarge", 1.5),
    ] {
        let s = Settings {
            subtitle_scale,
            subtitle_background: true,
            remember_recent: false,
            clearer_dialogue: true,
            audio_device: Some("wasapi/Device name".into()),
            ..Settings::default()
        };
        assert_eq!(subtitle_scale.scale(), scale);
        s.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.contains(&format!("subtitle_scale = \"{name}\"")));
        assert_eq!(Settings::load(dir.path()).unwrap(), s);
    }
    Settings::default().save(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(!text.contains("audio_device"));
}

#[test]
fn known_tvs_round_trip_and_old_files_load() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        Settings::load(dir.path())
            .unwrap()
            .cast_known_tvs
            .is_empty()
    );
    let tv = |n: &str| KnownTv {
        location: format!("http://192.168.50.9:1819/{n}"),
        udn: format!("uuid:{n}"),
        name: n.into(),
    };
    let s = Settings {
        cast_known_tvs: vec![tv("a"), tv("b")],
        ..Settings::default()
    };
    s.save(dir.path()).unwrap();
    assert_eq!(
        Settings::load(dir.path()).unwrap().cast_known_tvs,
        vec![tv("a"), tv("b")]
    );
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 70\n").unwrap();
    assert!(
        Settings::load(dir.path())
            .unwrap()
            .cast_known_tvs
            .is_empty()
    );
}

#[test]
fn cast_quality_round_trips_and_defaults_to_auto() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        Settings::load(dir.path()).unwrap().cast_quality,
        Quality::Auto
    );
    for quality in [Quality::Auto, Quality::P1080, Quality::P720, Quality::P2160] {
        let s = Settings {
            cast_quality: quality,
            ..Settings::default()
        };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap().cast_quality, quality);
    }
    std::fs::write(dir.path().join(SETTINGS_FILE), "cast_quality = \"p720\"\n").unwrap();
    assert_eq!(
        Settings::load(dir.path()).unwrap().cast_quality,
        Quality::P720
    );
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 70\n").unwrap();
    assert_eq!(
        Settings::load(dir.path()).unwrap().cast_quality,
        Quality::Auto,
        "old files without the key"
    );
}

#[test]
fn save_roundtrip_leaves_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let s = Settings {
        volume: 42,
        audio_languages: vec!["fr".into()],
        ..Settings::default()
    };
    s.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()).unwrap(), s);
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 1);
}

#[test]
fn window_geometry_roundtrips_and_old_files_still_load() {
    let dir = tempfile::tempdir().unwrap();
    let g = WindowGeometry {
        x: -20,
        y: 40,
        width: 1280,
        height: 720,
        maximized: true,
    };
    let s = Settings {
        window: Some(g),
        volume: 70,
        ..Settings::default()
    };
    s.save(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(text.contains("[window]"));
    assert_eq!(Settings::load(dir.path()).unwrap(), s);
    // A file written before the field existed has no window.
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
    assert_eq!(Settings::load(dir.path()).unwrap().window, None);
    // Default settings do not write an empty table.
    Settings::default().save(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(!text.contains("[window]"));
}

#[test]
fn window_size_roundtrips_as_lowercase() {
    let dir = tempfile::tempdir().unwrap();
    for (window_size, name) in [
        (WindowSize::Half, "half"),
        (WindowSize::Original, "original"),
        (WindowSize::Double, "double"),
        (WindowSize::Custom, "custom"),
    ] {
        let s = Settings {
            window_size,
            ..Settings::default()
        };
        s.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.contains(&format!("window_size = \"{name}\"")));
        assert_eq!(Settings::load(dir.path()).unwrap(), s);
    }
}

#[test]
fn one_unknown_setting_value_keeps_the_other_settings() {
    for key in ["window_size", "subtitle_mode", "subtitle_scale"] {
        let dir = tempfile::tempdir().unwrap();
        let text = format!("volume = 80\n{key} = \"unknown\"\n");
        std::fs::write(dir.path().join(SETTINGS_FILE), &text).unwrap();
        let s = Settings::load(dir.path()).unwrap();
        assert_eq!(s.window_size, WindowSize::Original);
        assert_eq!(s.volume, 80, "{key}: the valid settings stay");
        assert_eq!(
            std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap(),
            text,
            "loading does not rewrite the file"
        );
        assert_eq!(Settings::load(dir.path()).unwrap().volume, 80);
    }
}

#[test]
fn values_an_older_version_did_not_understand_survive_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let text = "volume = 80\nwindow_size = \"panorama\"\nfuture_key = \"keep\"\n\n[future_table]\nx = 1\n\n[window]\nx = 5\ny = 6\nwidth = 700\nheight = 400\n";
    std::fs::write(dir.path().join(SETTINGS_FILE), text).unwrap();
    let mut s = Settings::load(dir.path()).unwrap();
    assert_eq!(s.window_size, WindowSize::Original);
    s.volume = 90;
    s.save(dir.path()).unwrap();
    let saved: toml::Table =
        toml::from_str(&std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap()).unwrap();
    assert_eq!(saved["window_size"].as_str(), Some("panorama"));
    assert_eq!(saved["future_key"].as_str(), Some("keep"));
    assert_eq!(saved["future_table"]["x"].as_integer(), Some(1));
    assert_eq!(saved["volume"].as_integer(), Some(90));
    assert_eq!(saved["window"]["width"].as_integer(), Some(700));
    // Saving again, and loading it back, changes nothing more.
    let again = Settings::load(dir.path()).unwrap();
    assert_eq!(again.volume, 90);
    again.save(dir.path()).unwrap();
    let saved2: toml::Table =
        toml::from_str(&std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap()).unwrap();
    assert_eq!(saved, saved2);
}

#[test]
fn a_key_only_a_newer_version_knows_survives_a_save_when_everything_else_parses() {
    let dir = tempfile::tempdir().unwrap();
    let text = "volume = 80\nfuture_key = \"keep\"\n\n[future_table]\nx = 1\n";
    std::fs::write(dir.path().join(SETTINGS_FILE), text).unwrap();
    let mut s = Settings::load(dir.path()).unwrap();
    s.volume = 90;
    s.save(dir.path()).unwrap();
    let saved: toml::Table =
        toml::from_str(&std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap()).unwrap();
    assert_eq!(saved["future_key"].as_str(), Some("keep"));
    assert_eq!(saved["future_table"]["x"].as_integer(), Some(1));
    assert_eq!(saved["volume"].as_integer(), Some(90));
}

#[test]
fn a_setting_changed_in_this_session_wins_over_the_preserved_value() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(SETTINGS_FILE),
        "window_size = \"panorama\"\nsubtitle_mode = \"cinema\"\n",
    )
    .unwrap();
    let mut s = Settings::load(dir.path()).unwrap();
    s.window_size = WindowSize::Double;
    s.save(dir.path()).unwrap();
    let saved: toml::Table =
        toml::from_str(&std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap()).unwrap();
    assert_eq!(saved["window_size"].as_str(), Some("double"));
    assert_eq!(saved["subtitle_mode"].as_str(), Some("cinema"));
}

#[test]
fn a_wrong_type_drops_only_that_key() {
    let (s, dropped) = Settings::parse_lenient(
        "volume = 70\nseek_step_secs = \"x\"\nremember_recent = false\n",
        None,
    )
    .unwrap();
    assert_eq!(dropped, ["seek_step_secs"]);
    assert_eq!(s.volume, 70);
    assert_eq!(s.seek_step_secs, 5);
    assert!(!s.remember_recent);
}

#[cfg(unix)]
#[test]
fn an_unreadable_settings_file_is_not_replaced_by_a_save() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(SETTINGS_FILE);
    std::fs::write(&path, "volume = 70\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&path).is_ok() {
        return; // running as root: the file stays readable
    }
    assert!(Settings::default().save(dir.path()).is_err());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "volume = 70\n");
}

#[test]
fn corrupt_file_falls_back_to_defaults() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = [[[").unwrap();
    let s = Settings::load(dir.path()).unwrap();
    assert_eq!(s.volume, 100);
    assert!(dir.path().join("settings.toml.bad").exists());
}

#[test]
fn defaults_follow_the_shell_language() {
    assert_eq!(
        Settings::for_language(Some("it")).audio_languages,
        ["it", "en"]
    );
    assert_eq!(
        Settings::for_language(Some("it-IT")).subtitle_languages,
        ["it", "en"]
    );
    assert_eq!(
        Settings::for_language(Some("ita")).audio_languages,
        ["it", "en"]
    );
    assert_eq!(
        Settings::for_language(Some("en-GB")).audio_languages,
        ["en"]
    );
    assert_eq!(
        Settings::for_language(Some("en")).subtitle_languages,
        ["en"]
    );
    // Garbage: same as no language given (environment, else English).
    assert_eq!(
        Settings::for_language(Some("!!")),
        Settings::for_language(None)
    );
    assert_eq!(
        Settings::for_language(Some("")),
        Settings::for_language(None)
    );
}

#[test]
fn load_with_language_only_affects_new_files() {
    let dir = tempfile::tempdir().unwrap();
    let s = Settings::load_with_language(dir.path(), Some("it-IT")).unwrap();
    assert_eq!(s.audio_languages, ["it", "en"]);
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(text.contains("\"it\""));
    // An existing file keeps its own values.
    std::fs::write(
        dir.path().join(SETTINGS_FILE),
        "audio_languages = [\"fr\"]\n",
    )
    .unwrap();
    let s = Settings::load_with_language(dir.path(), Some("it")).unwrap();
    assert_eq!(s.audio_languages, ["fr"]);
}

#[test]
fn locale_parsing() {
    assert_eq!(parse_locale("it_IT.UTF-8").as_deref(), Some("it"));
    assert_eq!(parse_locale("en_US").as_deref(), Some("en"));
    assert_eq!(parse_locale("C"), None);
    assert_eq!(parse_locale("POSIX"), None);
    assert_eq!(parse_locale(""), None);
}

#[test]
fn default_dirs_end_with_lanterna() {
    let d = default_dirs();
    assert!(d.config_dir.ends_with("Lanterna") || d.config_dir.ends_with(".lanterna"));
}

#[test]
fn auto_update_defaults_to_none_and_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
    let s = Settings::load(dir.path()).unwrap();
    assert_eq!(s.auto_update, None);

    let s_off = Settings {
        auto_update: Some(false),
        ..Settings::default()
    };
    s_off.save(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(text.contains("auto_update = false"));
    assert_eq!(Settings::load(dir.path()).unwrap().auto_update, Some(false));

    Settings::default().save(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(!text.contains("auto_update"));
}

#[test]
fn ui_language_defaults_to_none_and_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
    assert_eq!(Settings::load(dir.path()).unwrap().ui_language, None);

    let s = Settings {
        ui_language: Some("de".into()),
        ..Settings::default()
    };
    s.save(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(text.contains("ui_language = \"de\""));
    assert_eq!(
        Settings::load(dir.path()).unwrap().ui_language.as_deref(),
        Some("de")
    );

    Settings::default().save(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(!text.contains("ui_language"));
}

#[test]
fn automatic_translation_settings_default_and_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
    let mut s = Settings::load(dir.path()).unwrap();
    assert!(!s.translate_auto);
    assert!(!s.translate_never_ask);

    s.translate_auto = true;
    s.translate_never_ask = true;
    s.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()).unwrap(), s);
}

#[test]
fn transcript_language_is_written_only_when_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(SETTINGS_FILE);
    std::fs::write(&file, "volume = 80\n").unwrap();
    assert_eq!(
        Settings::load(dir.path()).unwrap().transcript_language,
        None
    );
    let chosen = Settings {
        transcript_language: Some("pt-BR".into()),
        ..Settings::default()
    };
    chosen.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()).unwrap(), chosen);
    Settings::default().save(dir.path()).unwrap();
    assert!(
        !std::fs::read_to_string(&file)
            .unwrap()
            .contains("transcript_language")
    );
    std::fs::write(&file, "transcript_language = 5\nvolume = 80\n").unwrap();
    let loaded = Settings::load(dir.path()).unwrap();
    assert_eq!((loaded.transcript_language, loaded.volume), (None, 80));
}

#[test]
fn speech_settings_default_and_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
    let s = Settings::load(dir.path()).unwrap();
    assert_eq!(
        (s.speech_model, s.speech_language, s.speech_turbo_rtf),
        (ModelChoice::Auto, None, None)
    );

    for model in [ModelChoice::Auto, ModelChoice::Accurate, ModelChoice::Fast] {
        let s = Settings {
            speech_model: model,
            speech_language: Some("it".into()),
            speech_turbo_rtf: Some(11.5),
            ..Settings::default()
        };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()).unwrap(), s);
    }
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(text.contains("speech_model = \"fast\"") && text.contains("speech_language = \"it\""));

    Settings::default().save(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(!text.contains("speech_language") && !text.contains("speech_turbo_rtf"));
    std::fs::write(
        dir.path().join(SETTINGS_FILE),
        "speech_model = \"nonsense\"\n",
    )
    .unwrap();
    assert_eq!(
        Settings::load(dir.path()).unwrap().speech_model,
        ModelChoice::Auto,
        "an unknown value falls back"
    );
}

#[test]
fn new_fields_default_and_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
    let loaded = Settings::load(dir.path()).unwrap();
    assert_eq!(loaded.translation_choice, TranslationChoice::Auto);
    assert_eq!(loaded.translation_cpu_check, None);
    assert!(!loaded.credentials_cleaned);

    let for_it = Settings::for_language(Some("it"));
    assert_eq!(for_it.translation_choice, TranslationChoice::Auto);
    assert_eq!(for_it.translation_cpu_check, None);
    assert!(!for_it.credentials_cleaned);

    Settings::default().save(dir.path()).unwrap();
    let default_text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(default_text.contains("translation_choice = \"auto\""));
    assert!(default_text.contains("credentials_cleaned = false"));
    assert!(!default_text.contains("translation_cpu_check"));

    let check = CpuCheck {
        cpu: "AMD Ryzen 5 3600 6-Core Processor".into(),
        model: "hy-mt3-1.8b-q4_k_m".into(),
        secs: 11.3,
        limit: 20.0,
    };
    let window = WindowGeometry {
        x: 10,
        y: 20,
        width: 1280,
        height: 720,
        maximized: false,
    };
    for (choice, name) in [
        (TranslationChoice::Auto, "auto"),
        (TranslationChoice::Light, "light"),
        (TranslationChoice::Accurate, "accurate"),
    ] {
        let s = Settings {
            translation_choice: choice,
            translation_cpu_check: Some(check.clone()),
            credentials_cleaned: true,
            window: Some(window),
            ..Settings::default()
        };
        s.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.contains(&format!("translation_choice = \"{name}\"")));
        assert!(text.contains("credentials_cleaned = true"));
        assert!(text.contains("[translation_cpu_check]"));
        assert!(text.contains("[window]"));
        assert_eq!(Settings::load(dir.path()).unwrap(), s);
    }
}

#[test]
fn an_old_file_with_the_removed_fields_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let old_toml = "\
volume = 65
audio_languages = [\"it\", \"en\"]
subtitle_languages = [\"it\", \"en\"]
speech_model = \"fast\"
translation_engine = \"online\"
translation_service = \"cloud\"
translation_address = \"https://example.com/v1\"
translation_model = \"legacy-model\"
translation_notice = [\"cloud\", \"other\"]
translate_auto = true
translate_never_ask = true

[window]
x = 120
y = 80
width = 1600
height = 900
maximized = true
";
    std::fs::write(dir.path().join(SETTINGS_FILE), old_toml).unwrap();
    let s = Settings::load(dir.path()).unwrap();
    assert!(!dir.path().join("settings.toml.bad").exists());
    assert_eq!(s.volume, 65);
    assert_eq!(s.audio_languages, ["it", "en"]);
    assert_eq!(s.subtitle_languages, ["it", "en"]);
    assert_eq!(s.speech_model, ModelChoice::Fast);
    assert!(s.translate_auto);
    assert!(s.translate_never_ask);
    assert_eq!(
        s.window,
        Some(WindowGeometry {
            x: 120,
            y: 80,
            width: 1600,
            height: 900,
            maximized: true
        })
    );
    assert_eq!(s.translation_choice, TranslationChoice::Auto);
    assert_eq!(s.translation_cpu_check, None);
    assert!(!s.credentials_cleaned);
}

#[test]
fn series_settings_default_and_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
    let loaded = Settings::load(dir.path()).unwrap();
    assert_eq!(loaded.skip_intro, SkipMode::Ask);
    assert!(loaded.auto_next_episode);
    assert_eq!(loaded.sleep_action, SleepAction::Pause);
    for (mode, action, name, action_name) in [
        (SkipMode::Auto, SleepAction::Suspend, "auto", "suspend"),
        (SkipMode::Never, SleepAction::Shutdown, "never", "shutdown"),
        (SkipMode::Ask, SleepAction::Close, "ask", "close"),
    ] {
        let s = Settings {
            skip_intro: mode,
            auto_next_episode: false,
            sleep_action: action,
            ..Settings::default()
        };
        s.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(text.contains(&format!("skip_intro = \"{name}\"")));
        assert!(text.contains(&format!("sleep_action = \"{action_name}\"")));
        assert!(text.contains("auto_next_episode = false"));
        assert_eq!(Settings::load(dir.path()).unwrap(), s);
    }
    // A choice from a newer version falls back to the default for that key only.
    std::fs::write(
        dir.path().join(SETTINGS_FILE),
        "volume = 80\nskip_intro = \"sometimes\"\nauto_next_episode = false\n",
    )
    .unwrap();
    let loaded = Settings::load(dir.path()).unwrap();
    assert_eq!(loaded.skip_intro, SkipMode::Ask);
    assert!(!loaded.auto_next_episode);
}

#[test]
fn saving_subtitles_next_to_the_video_is_on_unless_the_user_turns_it_off() {
    let dir = tempfile::tempdir().unwrap();
    // A file from before the setting existed.
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
    assert!(
        Settings::load(dir.path())
            .unwrap()
            .save_subtitles_next_to_video
    );
    let off = Settings {
        save_subtitles_next_to_video: false,
        ..Settings::default()
    };
    off.save(dir.path()).unwrap();
    assert!(
        !Settings::load(dir.path())
            .unwrap()
            .save_subtitles_next_to_video
    );
}

#[test]
fn slideshow_interval_defaults_clamps_and_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    // An older file without the key gets the default of 5 s.
    std::fs::write(dir.path().join(SETTINGS_FILE), "volume = 80\n").unwrap();
    assert_eq!(
        Settings::load(dir.path()).unwrap().slideshow_interval_secs,
        5
    );

    // Out-of-range values are clamped to 1..=3600 on load.
    std::fs::write(
        dir.path().join(SETTINGS_FILE),
        "slideshow_interval_secs = 0\n",
    )
    .unwrap();
    assert_eq!(
        Settings::load(dir.path()).unwrap().slideshow_interval_secs,
        1
    );

    std::fs::write(
        dir.path().join(SETTINGS_FILE),
        "slideshow_interval_secs = 99999\n",
    )
    .unwrap();
    assert_eq!(
        Settings::load(dir.path()).unwrap().slideshow_interval_secs,
        3600
    );

    // A wrong type drops only that key and keeps the rest.
    let (s, dropped) =
        Settings::parse_lenient("volume = 70\nslideshow_interval_secs = \"fast\"\n", None).unwrap();
    assert_eq!(dropped, ["slideshow_interval_secs"]);
    assert_eq!(s.volume, 70);
    assert_eq!(s.slideshow_interval_secs, 5);

    // Roundtrip of a valid value.
    let s = Settings {
        slideshow_interval_secs: 12,
        ..Settings::default()
    };
    s.save(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(text.contains("slideshow_interval_secs = 12"));
    assert_eq!(
        Settings::load(dir.path()).unwrap().slideshow_interval_secs,
        12
    );
    assert_eq!(
        Settings {
            slideshow_interval_secs: 0,
            ..Settings::default()
        }
        .slideshow_interval(),
        std::time::Duration::from_secs(1)
    );
    assert_eq!(
        Settings {
            slideshow_interval_secs: 9999,
            ..Settings::default()
        }
        .slideshow_interval(),
        std::time::Duration::from_secs(3600)
    );
}

#[test]
fn loading_without_writing_creates_nothing_and_flags_an_invalid_file() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, invalid) = Settings::load_without_writing(dir.path(), Some("it-IT"));
    assert!(!invalid);
    assert_eq!(settings.audio_languages, ["it", "en"]);
    assert!(!dir.path().join("settings.toml").exists());

    std::fs::write(dir.path().join("settings.toml"), "volume = 40\n").unwrap();
    let (settings, invalid) = Settings::load_without_writing(dir.path(), None);
    assert!(!invalid);
    assert_eq!(settings.volume, 40);

    std::fs::write(dir.path().join("settings.toml"), "not = [toml").unwrap();
    let (settings, invalid) = Settings::load_without_writing(dir.path(), Some("it"));
    assert!(invalid);
    assert_eq!(settings.audio_languages, ["it", "en"]);
    assert!(
        dir.path().join("settings.toml").exists(),
        "left where it is"
    );
    assert!(!dir.path().join("settings.toml.bad").exists());

    Settings::set_aside_invalid(dir.path());
    assert!(dir.path().join("settings.toml.bad").exists());
    assert!(!dir.path().join("settings.toml").exists());
}

#[test]
fn saved_choices_come_back() {
    use crate::convert::{Choice, Format, Quality, Saved};
    let dir = tempfile::tempdir().unwrap();
    let mut s = Settings::default();
    assert_eq!(s.convert_saved(), Saved::default());
    assert_eq!(
        [&s.convert_audio, &s.convert_picture, &s.convert_video],
        ["mp3:high", "jpg:high", "mp4:high"]
    );
    let mut saved = Saved::default();
    saved.choices.audio = Choice {
        format: Format::Flac,
        quality: Quality::Medium,
        size: Default::default(),
    };
    saved.choices.picture = Choice {
        format: Format::WebP,
        quality: Quality::Small,
        size: Default::default(),
    };
    saved.choices.video = Choice {
        format: Format::Opus,
        quality: Quality::High,
        size: Default::default(),
    };
    saved.folder = Some(dir.path().join("out"));
    s.keep_convert(&saved);
    s.save(dir.path()).unwrap();
    let loaded = Settings::load(dir.path()).unwrap();
    assert_eq!(loaded.convert_audio, "flac:medium");
    assert_eq!(loaded.convert_saved(), saved);
    // Back beside the originals, the folder is forgotten.
    let mut loaded = loaded;
    saved.folder = None;
    loaded.keep_convert(&saved);
    loaded.save(dir.path()).unwrap();
    assert_eq!(Settings::load(dir.path()).unwrap().convert_saved(), saved);
}

#[test]
fn an_unreadable_choice_gives_the_default_and_is_kept() {
    use crate::convert::{Quality, Saved};
    // Another kind's format, a format and a quality this version does not know, no quality at all.
    let text = "convert_audio = \"mp4:high\"\nconvert_picture = \"jxl:high\"\nconvert_video = \"mkv:best\"\n";
    let (mut s, dropped) = Settings::parse_lenient(text, None).unwrap();
    assert!(dropped.is_empty());
    assert_eq!(s.convert_saved(), Saved::default());
    // What was not changed stays as it was written, for the version that knows it.
    let mut saved = s.convert_saved();
    saved.choices.video.quality = Quality::Small;
    s.keep_convert(&saved);
    assert_eq!(s.convert_audio, "mp4:high");
    assert_eq!(s.convert_picture, "jxl:high");
    assert_eq!(s.convert_video, "mp4:small");

    // A value of the wrong type costs only itself, and is written back.
    let text = "convert_picture = \"png:small\"\nconvert_folder = 3\n";
    let (s, _) = Settings::parse_lenient(text, None).unwrap();
    assert_eq!(s.convert_saved().folder, None);
    assert_eq!(s.convert_saved().choices.picture.quality, Quality::Small);
    let dir = tempfile::tempdir().unwrap();
    s.save(dir.path()).unwrap();
    let written = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(written.contains("convert_folder = 3"), "{written}");
    assert!(
        written.contains("convert_picture = \"png:small\""),
        "{written}"
    );
}

#[cfg(any(windows, unix))]
#[test]
fn a_folder_that_is_not_text_does_not_stop_the_save() {
    #[cfg(windows)]
    let odd = {
        use std::os::windows::ffi::OsStringExt;
        std::ffi::OsString::from_wide(&[0x61, 0xD800])
    };
    #[cfg(unix)]
    let odd = {
        use std::os::unix::ffi::OsStringExt;
        std::ffi::OsString::from_vec(vec![0x61, 0xff])
    };
    let dir = tempfile::tempdir().unwrap();
    let s = Settings {
        convert_folder: Some(PathBuf::from(odd)),
        volume: 40,
        ..Settings::default()
    };
    s.save(dir.path()).unwrap();
    let loaded = Settings::load(dir.path()).unwrap();
    assert_eq!((loaded.volume, loaded.convert_folder), (40, None));
}

#[test]
fn saved_sizes_come_back() {
    use crate::convert::{Saved, Size};
    let dir = tempfile::tempdir().unwrap();
    let mut s = Settings::default();
    assert_eq!(
        [&s.convert_picture_size, &s.convert_video_size],
        ["original", "original"]
    );
    let mut saved = Saved::default();
    saved.choices.picture.size = Size::FullHd;
    saved.choices.video.size = Size::Custom(800);
    s.keep_convert(&saved);
    s.save(dir.path()).unwrap();
    let loaded = Settings::load(dir.path()).unwrap();
    assert_eq!(loaded.convert_picture_size, "1080p");
    assert_eq!(loaded.convert_video_size, "custom:800");
    assert_eq!(loaded.convert_saved(), saved);
    // The keys of an older version stay as that version reads them.
    assert_eq!(loaded.convert_picture, "jpg:high");
    assert_eq!(loaded.convert_video, "mp4:high");
}

#[test]
fn settings_with_no_sizes_keep_the_original_one() {
    use crate::convert::{Quality, Size};
    let text = "convert_picture = \"png:small\"\nconvert_video = \"mkv:medium\"\n";
    let (s, _) = Settings::parse_lenient(text, None).unwrap();
    let choices = s.convert_saved().choices;
    assert_eq!(
        [choices.audio.size, choices.picture.size, choices.video.size],
        [Size::Original; 3]
    );
    assert_eq!(choices.picture.quality, Quality::Small);
}

#[test]
fn an_unreadable_size_is_the_original_one_and_is_kept() {
    use crate::convert::{Format, Quality, Size};
    let text = "convert_picture = \"jxl:high\"\nconvert_video = \"mkv:small\"\n\
                convert_picture_size = \"custom:0\"\nconvert_video_size = \"custom:abc\"\n";
    let (mut s, _) = Settings::parse_lenient(text, None).unwrap();
    let mut saved = s.convert_saved();
    assert_eq!(saved.choices.picture.size, Size::Original);
    assert_eq!(saved.choices.video.size, Size::Original);
    assert_eq!(saved.choices.video.format, Format::Mkv);
    assert_eq!(saved.choices.video.quality, Quality::Small);
    // A size changed rewrites its own key only: not the other size, nor a format it cannot read.
    saved.choices.picture.size = Size::Hd;
    s.keep_convert(&saved);
    assert_eq!(s.convert_picture_size, "720p");
    assert_eq!(s.convert_video_size, "custom:abc");
    assert_eq!(s.convert_picture, "jxl:high");
    assert_eq!(s.convert_video, "mkv:small");
    // And a format changed leaves the sizes as they are written.
    saved.choices.video.format = Format::Mp4;
    s.keep_convert(&saved);
    assert_eq!(s.convert_video, "mp4:small");
    assert_eq!(s.convert_video_size, "custom:abc");
}
