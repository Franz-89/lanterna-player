use super::*;

fn state() -> MenuState {
    MenuState {
        has_media: true,
        audio: vec![
            TrackItem {
                id: 1,
                label: "Italiano".into(),
            },
            TrackItem {
                id: 2,
                label: "Inglese".into(),
            },
        ],
        audio_current: Some(2),
        subtitles: vec![TrackItem {
            id: 1,
            label: "Italiano".into(),
        }],
        subtitle_current: None,
        speed: 1.0,
        aspect: Aspect::Wide16x9,
        projection: None,
        is_360: false,
        level_horizon: false,
        can_level: false,
        pip: false,
        audio_file: false,
        cast: CastMenu::default(),
        ..MenuState::default()
    }
}

fn items(e: &Entry) -> &[Entry] {
    match e {
        Entry::Submenu { items, .. } => items,
        _ => &[],
    }
}

fn checked_labels(e: &Entry) -> Vec<String> {
    items(e)
        .iter()
        .filter_map(|i| match i {
            Entry::Item {
                label,
                checked: true,
                ..
            } => Some(label.clone()),
            _ => None,
        })
        .collect()
}

fn labels(e: &Entry) -> Vec<String> {
    items(e)
        .iter()
        .filter_map(|i| match i {
            Entry::Item { label, .. } => Some(label.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn order_and_separators_follow_windows() {
    let e = build(&state());
    let shape: Vec<&str> = e
        .iter()
        .map(|e| match e {
            Entry::Submenu { label, .. } => label.as_str(),
            Entry::Separator => "-",
            Entry::Item {
                action: Action::OpenFile,
                ..
            } => "open",
            Entry::Item {
                action: Action::OpenSettings,
                ..
            } => "settings",
            Entry::Item {
                action: Action::OpenAbout,
                ..
            } => "about",
            Entry::Item {
                action: Action::TogglePip,
                ..
            } => "pip",
            _ => "?",
        })
        .collect();
    assert_eq!(
        shape,
        [
            strings::menu_audio(),
            strings::menu_subtitles(),
            strings::menu_playback(),
            strings::menu_video(),
            "-",
            "pip",
            strings::text(strings::Key::MenuCast),
            "-",
            "open",
            strings::menu_open_recent(),
            "settings",
            "about"
        ]
    );
}

#[test]
fn generating_subtitles_follows_the_file_and_the_state_of_the_run() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    let entry = |s: &MenuState| {
        let menu = build(s);
        items(&menu[1])
            .iter()
            .find(|e| {
                matches!(
                    e,
                    Entry::Item {
                        action: Action::SpeechToggle,
                        ..
                    }
                )
            })
            .cloned()
            .unwrap()
    };
    // Not usable (a stream, a file without sound, casting): shown, never hidden, but disabled.
    assert!(
        matches!(entry(&s), Entry::Item { enabled: false, label, .. } if label == "Generate subtitles…")
    );
    s.can_generate = true;
    assert!(
        matches!(entry(&s), Entry::Item { enabled: true, label, .. } if label == "Generate subtitles…")
    );
    // While something runs the same entry stops it, with the progress; it stays usable even
    // when the file would not allow starting (the user must always be able to stop).
    s.can_generate = false;
    s.speech.run = SpeechRun::Downloading(42);
    assert!(
        matches!(entry(&s), Entry::Item { enabled: true, label, .. } if label == "Cancel download (42%)")
    );
    s.speech.run = SpeechRun::Generating(7);
    assert!(
        matches!(entry(&s), Entry::Item { enabled: true, label, .. } if label == "Stop generating subtitles (7%)")
    );
}

#[test]
fn translating_subtitles_follows_what_the_selected_subtitle_allows() {
    use crate::speech::logic::TranslateAvail;
    strings::set_language(strings::Lang::En);
    let mut s = state();
    s.translate.language = "Italian".into();
    let entry = |s: &MenuState| {
        let menu = build(s);
        items(&menu[1])
            .iter()
            .find(|e| {
                matches!(
                    e,
                    Entry::Item {
                        action: Action::TranslateToggle,
                        ..
                    }
                )
            })
            .cloned()
            .unwrap()
    };
    let facts = |e: Entry| match e {
        Entry::Item { label, enabled, .. } => (label, enabled),
        other => panic!("{other:?}"),
    };
    // Shown, never hidden, but greyed when it cannot work, and it says why.
    assert_eq!(
        facts(entry(&s)),
        ("Translate into Italian".to_string(), false),
        "no subtitle chosen"
    );
    s.translate.avail = TranslateAvail::Ready;
    assert_eq!(
        facts(entry(&s)),
        ("Translate into Italian".to_string(), true)
    );
    s.audio_file = true;
    assert!(
        !facts(entry(&s)).1,
        "an audio file has no subtitles to translate"
    );
    s.audio_file = false;
    s.translate.avail = TranslateAvail::SameLanguage;
    assert_eq!(
        facts(entry(&s)),
        ("Translate into Italian (same language)".to_string(), false)
    );
    s.translate.avail = TranslateAvail::Pictures;
    assert_eq!(
        facts(entry(&s)),
        (
            "Translate into Italian (subtitles are pictures)".to_string(),
            false
        )
    );
    // While something runs the same entry stops it, whatever the subtitle says.
    s.translate.avail = TranslateAvail::NoSubtitle;
    s.translate.run = TranslateRun::Downloading(42);
    assert_eq!(
        facts(entry(&s)),
        ("Cancel download (42%)".to_string(), true)
    );
    s.translate.run = TranslateRun::Translating(7);
    assert_eq!(
        facts(entry(&s)),
        ("Stop translating (7%)".to_string(), true)
    );
}

#[test]
fn the_spoken_language_is_automatic_or_one_of_the_ten() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    let find = |s: &MenuState| {
        let menu = build(s);
        items(&menu[1])
            .iter()
            .find(|e| matches!(e, Entry::Submenu { label, .. } if label == strings::text(Key::MenuSpeechLanguage)))
            .cloned()
            .unwrap()
    };
    assert_eq!(checked_labels(&find(&s)), ["Automatic"]);
    let language = find(&s);
    assert_eq!(items(&language).len(), 11);
    assert!(items(&language).iter().all(|e| matches!(
        e,
        Entry::Item {
            radio: true,
            enabled: true,
            ..
        }
    )));
    s.speech.language = Some("de".into());
    assert_eq!(checked_labels(&find(&s)), ["German"]);
}

#[test]
fn current_choices_are_checked() {
    let entries = build(&state());
    assert_eq!(checked_labels(&entries[0]), vec!["Inglese"]);
    assert_eq!(checked_labels(&entries[1]), vec![strings::subtitles_none()]);
    assert_eq!(
        checked_labels(&items(&entries[2])[0]),
        vec![strings::speed_normal()]
    );
    assert_eq!(checked_labels(&items(&entries[3])[0]), vec!["16:9"]);
}

#[test]
fn an_audio_file_has_no_aspect_360_or_picture_in_picture() {
    let disabled = |e: &Entry| match e {
        Entry::Submenu { enabled, .. } | Entry::Item { enabled, .. } => !enabled,
        Entry::Separator => false,
    };
    let mut s = state();
    let video = build(&s);
    s.audio_file = true;
    let audio = build(&s);
    let titles = [strings::menu_video(), strings::picture_in_picture()];
    let named = |entries: &[Entry]| -> Vec<bool> {
        entries
            .iter()
            .filter(|e| match e {
                Entry::Submenu { label, .. } => titles.contains(&label.as_str()),
                Entry::Item {
                    action: Action::TogglePip,
                    ..
                } => true,
                _ => false,
            })
            .map(disabled)
            .collect()
    };
    assert_eq!(named(&video), vec![false; 2]);
    assert_eq!(named(&audio), vec![true; 2]);
}

#[test]
fn the_360_submenu_checks_the_current_choice_and_resets_only_when_active() {
    let mut s = state();
    let e = build(&s);
    let sphere = &items(&e[3])[3];
    assert_eq!(
        labels(sphere),
        vec![
            strings::projection_auto(),
            strings::projection_on(),
            strings::projection_on_180(),
            strings::projection_off(),
            strings::text(strings::Key::LevelHorizon),
            strings::reset_view(),
        ]
    );
    assert_eq!(checked_labels(sphere), vec![strings::projection_auto()]);
    let reset = |e: &Entry| {
        matches!(
            items(e).last(),
            Some(Entry::Item {
                action: Action::ResetView,
                enabled: true,
                accel: Some("r"),
                ..
            })
        )
    };
    assert!(!reset(sphere), "reset is disabled while the video is flat");
    s.projection = Some(ProjectionOverride::Flat);
    assert_eq!(
        checked_labels(&items(&build(&s)[3])[3]),
        vec![strings::projection_off()]
    );
    s.projection = Some(ProjectionOverride::Equirectangular180 {
        stereo: StereoLayout::Mono,
    });
    assert_eq!(
        checked_labels(&items(&build(&s)[3])[3]),
        vec![strings::projection_on_180()]
    );
    s.is_360 = true;
    assert!(reset(&items(&build(&s)[3])[3]));
}

#[test]
fn the_level_horizon_entry_follows_the_setting_and_needs_a_levelled_360_video() {
    let level = |s: &MenuState| {
        items(&items(&build(s)[3])[3]).iter().find_map(|i| match i {
            Entry::Item {
                action: Action::ToggleLevelHorizon,
                checked,
                enabled,
                label,
                ..
            } => {
                assert_eq!(label, strings::text(strings::Key::LevelHorizon));
                Some((*checked, *enabled))
            }
            _ => None,
        })
    };
    let mut s = state();
    s.level_horizon = true;
    assert_eq!(level(&s), Some((true, false)), "not a 360 video");
    s.is_360 = true;
    assert_eq!(level(&s), Some((true, false)), "no motion data");
    s.can_level = true;
    assert_eq!(level(&s), Some((true, true)));
    s.level_horizon = false;
    assert_eq!(level(&s), Some((false, true)));
}

#[test]
fn projection_keys_round_trip() {
    for (choice, key, _) in projection_choices() {
        assert_eq!(projection_key(choice), key);
        assert_eq!(projection_from_key(key), Some(choice));
    }
    assert_eq!(projection_from_key("nope"), None);
}

#[test]
fn subtitle_track_replaces_the_off_choice() {
    let mut s = state();
    s.subtitle_current = Some(1);
    assert_eq!(checked_labels(&build(&s)[1]), vec!["Italiano"]);
}

#[test]
fn speeds_and_aspects_are_the_windows_lists() {
    let e = build(&state());
    let speeds: Vec<String> = [
        "0,5\u{d7}",
        "0,75\u{d7}",
        strings::speed_normal(),
        "1,25\u{d7}",
        "1,5\u{d7}",
        "2\u{d7}",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(labels(&items(&e[2])[0]), speeds);
    assert_eq!(
        labels(&items(&e[3])[0]),
        vec![strings::aspect_auto(), "16:9", "4:3", "21:9", "1:1"]
    );
}

#[test]
fn subtitles_submenu_ends_with_load_after_a_separator() {
    let e = build(&state());
    let sub = items(&e[1]);
    let load = sub
        .iter()
        .position(|i| {
            matches!(
                i,
                Entry::Item {
                    action: Action::LoadSubtitles,
                    enabled: true,
                    ..
                }
            )
        })
        .expect("load subtitles");
    assert!(matches!(sub[load - 1], Entry::Separator));
    // The delay, size and background settings follow it.
    assert!(matches!(
        &sub[load + 1],
        Entry::Item {
            action: Action::DelayValue,
            ..
        }
    ));
    let tail = &sub[sub.len() - 4..];
    assert!(matches!(
        &tail[0],
        Entry::Item {
            action: Action::ToggleSubtitleBackground,
            ..
        }
    ));
    // The generated subtitles come last: the entry that starts or stops them, then the language.
    assert!(matches!(
        &tail[1],
        Entry::Item {
            action: Action::SpeechToggle,
            ..
        }
    ));
    assert!(matches!(&tail[2], Entry::Submenu { .. }));
    // The translation of the subtitles follows the generation.
    assert!(matches!(
        &tail[3],
        Entry::Item {
            action: Action::TranslateToggle,
            ..
        }
    ));
}

#[test]
fn pip_entry_is_after_the_submenus_and_panels_are_off_in_pip() {
    let entries = build(&state());
    assert!(matches!(
        &entries[5],
        Entry::Item {
            action: Action::TogglePip,
            enabled: true,
            accel: Some("i"),
            ..
        }
    ));
    let entries = build(&MenuState {
        pip: true,
        ..state()
    });
    for action in [Action::OpenSettings, Action::OpenAbout] {
        assert!(entries.iter().any(|e| matches!(
            e,
            Entry::Item { action: a, enabled: false, .. } if *a == action
        )));
    }
}

#[test]
fn menu_without_media_disables_what_needs_a_file() {
    let entries = build(&MenuState {
        speed: 1.0,
        ..MenuState::default()
    });
    for e in &entries[2..4] {
        assert!(matches!(e, Entry::Submenu { enabled: false, .. }));
    }
    // Audio and subtitles keep their settings reachable without a file, as on Windows.
    for e in &entries[..2] {
        assert!(matches!(e, Entry::Submenu { enabled: true, .. }));
    }
    assert!(matches!(
        &entries[5],
        Entry::Item {
            action: Action::TogglePip,
            enabled: false,
            ..
        }
    ));
    assert!(
        matches!(&entries[6], Entry::Submenu { enabled: false, .. }),
        "the cast list needs a file"
    );
    assert!(matches!(
        &entries[8],
        Entry::Item {
            action: Action::OpenFile,
            enabled: true,
            ..
        }
    ));
    assert!(
        matches!(
            entries.last(),
            Some(Entry::Item {
                action: Action::OpenAbout,
                enabled: true,
                ..
            })
        ),
        "About is the last entry"
    );
    let audio = items(&entries[0]);
    assert!(
        matches!(&audio[0], Entry::Item { enabled: false, .. }),
        "an empty audio list shows a disabled placeholder"
    );
}

fn cast_menu(devices: &[(u64, &str, &str)]) -> CastMenu {
    CastMenu {
        devices: devices
            .iter()
            .map(|(id, name, model)| CastDeviceItem {
                id: *id,
                name: (*name).into(),
                model: (*model).into(),
            })
            .collect(),
        ..CastMenu::default()
    }
}

#[test]
fn the_cast_list_shows_tvs_with_their_model_then_the_search() {
    let entries = build_cast(&cast_menu(&[
        (7, "Salotto", "OLED55C31LA"),
        (9, "Camera", ""),
    ]));
    assert_eq!(entries.len(), 4);
    let Entry::Item {
        action: Action::CastTo(7),
        label,
        enabled: true,
        ..
    } = &entries[0]
    else {
        panic!("{:?}", entries[0])
    };
    assert_eq!(label, "Salotto \u{b7} OLED55C31LA");
    assert!(
        matches!(&entries[1], Entry::Item { action: Action::CastTo(9), label, .. } if label == "Camera")
    );
    assert_eq!(entries[2], Entry::Separator);
    assert!(matches!(
        &entries[3],
        Entry::Item {
            action: Action::CastSearch,
            enabled: true,
            ..
        }
    ));
}

#[test]
fn the_cast_list_says_when_nothing_was_found_or_it_is_searching() {
    let mut c = cast_menu(&[]);
    let entries = build_cast(&c);
    assert!(
        matches!(&entries[0], Entry::Item { enabled: false, label, .. } if label == strings::text(strings::Key::MenuCastNone))
    );
    c.searching = true;
    assert!(
        matches!(build_cast(&c).last(), Some(Entry::Item { action: Action::CastSearch, enabled: false, label, .. }) if label == strings::text(strings::Key::MenuCastSearching))
    );
}

#[test]
fn while_casting_the_list_offers_to_stop() {
    let mut c = cast_menu(&[(1, "TV", "")]);
    c.casting = true;
    let entries = build_cast(&c);
    assert!(matches!(
        &entries[0],
        Entry::Item {
            action: Action::CastStop,
            enabled: true,
            ..
        }
    ));
    assert!(!entries.iter().any(|e| matches!(
        e,
        Entry::Item {
            action: Action::CastTo(_),
            ..
        }
    )));
}

#[test]
fn the_context_menu_has_the_cast_list_after_picture_in_picture() {
    let mut s = state();
    s.cast = cast_menu(&[(1, "TV", "")]);
    let entries = build(&s);
    assert!(matches!(
        &entries[5],
        Entry::Item {
            action: Action::TogglePip,
            ..
        }
    ));
    let Entry::Submenu {
        enabled: true,
        items,
        ..
    } = &entries[6]
    else {
        panic!("{:?}", entries[6])
    };
    assert!(matches!(
        &items[0],
        Entry::Item {
            action: Action::CastTo(1),
            ..
        }
    ));
}

#[test]
fn the_video_submenu_holds_aspect_fill_rotation_360_and_the_screenshot() {
    let e = build(&state());
    let video = items(&e[3]);
    assert_eq!(video.len(), 6);
    assert!(matches!(&video[0], Entry::Submenu { label, .. } if label == strings::menu_aspect()));
    assert!(matches!(
        &video[1],
        Entry::Item {
            action: Action::ToggleFillScreen,
            accel: Some("z"),
            ..
        }
    ));
    assert!(
        matches!(&video[2], Entry::Submenu { label, .. } if label == strings::text(Key::MenuRotate))
    );
    assert!(matches!(&video[3], Entry::Submenu { label, .. } if label == strings::menu_360()));
    assert!(matches!(video[4], Entry::Separator));
    assert!(matches!(
        &video[5],
        Entry::Item {
            action: Action::Screenshot,
            enabled: true,
            accel: Some("<Control>s"),
            ..
        }
    ));
    let playback = items(&e[2]);
    assert_eq!(playback.len(), 5);
    assert!(matches!(&playback[0], Entry::Submenu { label, .. } if label == strings::menu_speed()));
    assert!(
        matches!(&playback[1], Entry::Submenu { label, .. } if label.starts_with(strings::menu_repeat()))
    );
    let actions: Vec<&Action> = playback[2..]
        .iter()
        .filter_map(|e| match e {
            Entry::Item { action, .. } => Some(action),
            _ => None,
        })
        .collect();
    assert_eq!(
        actions,
        [
            &Action::RepeatAb,
            &Action::ToggleShuffle,
            &Action::OpenPlaylist
        ]
    );
    let audio = build(&MenuState {
        audio_file: true,
        ..state()
    });
    assert!(matches!(&audio[3], Entry::Submenu { enabled: false, .. }));
    assert!(matches!(&audio[2], Entry::Submenu { enabled: true, .. }));
}

#[test]
fn video_preferences_are_checked_and_unavailable_for_non_flat_video() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    s.fill_screen = true;
    s.rotation = 90;
    let e = build(&s);
    assert!(matches!(
        entry_for(&e, &Action::ToggleFillScreen),
        Some(Entry::Item {
            enabled: true,
            checked: true,
            ..
        })
    ));
    let rotate = items(&e[3])
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label == "Rotate"))
        .expect("rotate submenu");
    assert_eq!(checked_labels(rotate), ["90\u{b0}"]);
    assert_eq!(labels(rotate).len(), 4);
    for (audio_file, is_360) in [(true, false), (false, true)] {
        s.audio_file = audio_file;
        s.is_360 = is_360;
        let e = build(&s);
        assert!(!enabled(&e, &Action::ToggleFillScreen));
        assert!(!enabled(&e, &Action::Rotate(90)));
    }
}

#[test]
fn what_needs_the_open_file_waits_while_another_loads() {
    let mut s = state();
    s.can_repeat_ab = true;
    s.playlist_count = 3;
    let e = build(&s);
    assert!(enabled(&e, &Action::ToggleFillScreen));
    assert!(enabled(&e, &Action::Rotate(90)));
    assert!(enabled(&e, &Action::ToggleShuffle));
    assert!(enabled(&e, &Action::OpenPlaylist));
    s.loading = true;
    let e = build(&s);
    assert!(!enabled(&e, &Action::ToggleFillScreen));
    assert!(!enabled(&e, &Action::Rotate(90)));
    assert!(!enabled(&e, &Action::ToggleShuffle));
    assert!(!enabled(&e, &Action::OpenPlaylist));
}

#[test]
fn playback_preferences_show_the_loop_state_and_playlist_availability() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    s.can_repeat_ab = true;
    s.playlist_count = 1;
    for (ab, expected, checked) in [
        (AbLoop::Off, "Repeat A-B", false),
        (AbLoop::Point(1.0), "Set point B", true),
        (AbLoop::Range(1.0, 2.0), "Clear A-B", true),
    ] {
        s.ab_loop = ab;
        let e = build(&s);
        assert!(matches!(
            entry_for(&e, &Action::RepeatAb),
            Some(Entry::Item { enabled: true, checked: c, label, .. })
                if *c == checked && label == expected
        ));
        assert!(!enabled(&e, &Action::ToggleShuffle));
        assert!(enabled(&e, &Action::OpenPlaylist));
    }
    s.playlist_count = 3;
    s.shuffled = true;
    s.pip = true;
    s.can_repeat_ab = false;
    let e = build(&s);
    assert!(matches!(
        entry_for(&e, &Action::ToggleShuffle),
        Some(Entry::Item {
            enabled: true,
            checked: true,
            ..
        })
    ));
    assert!(!enabled(&e, &Action::OpenPlaylist));
    assert!(!enabled(&e, &Action::RepeatAb));
}

#[test]
fn the_subtitle_style_entry_follows_the_selected_track_and_the_encoders() {
    strings::set_language(strings::Lang::En);
    let sub_style = |s: &MenuState| {
        let e = build(s);
        entry_for(&e, &Action::ToggleKeepSubStyle).cloned()
    };
    let mut s = state();
    assert_eq!(sub_style(&s), None, "hidden unless the track is ASS");
    s.sub_style = SubStyleMenu {
        shown: true,
        on: true,
        no_encoder: false,
    };
    assert!(matches!(
        sub_style(&s),
        Some(Entry::Item { label, checked: true, enabled: true, .. })
            if label == strings::text(Key::MenuKeepSubStyle)
    ));
    s.sub_style.no_encoder = true;
    assert!(matches!(
        sub_style(&s),
        Some(Entry::Item { label, checked: false, enabled: false, .. })
            if label == strings::text(Key::MenuKeepSubStyleNoEncoder)
    ));
}

#[test]
fn speed_labels_and_aspect_keys() {
    assert_eq!(strings::speed_label(1.0), strings::speed_normal());
    assert_eq!(strings::speed_label(0.75), "0,75\u{d7}");
    assert_eq!(strings::speed_label(1.5), "1,5\u{d7}");
    assert_eq!(strings::speed_label(2.0), "2\u{d7}");
    assert_eq!(Aspect::Cinema21x9.ratio(), Some(21.0 / 9.0));
    assert_eq!(Aspect::Auto.ratio(), None);
    for a in Aspect::ALL {
        assert_eq!(Aspect::from_key(a.key()), Some(a));
    }
}

fn entry_for<'a>(entries: &'a [Entry], action: &Action) -> Option<&'a Entry> {
    entries.iter().find_map(|e| match e {
        Entry::Item { action: a, .. } if a == action => Some(e),
        Entry::Submenu { items, .. } => entry_for(items, action),
        _ => None,
    })
}

fn enabled(entries: &[Entry], action: &Action) -> bool {
    match entry_for(entries, action) {
        Some(Entry::Item { enabled, .. }) => *enabled,
        other => panic!("{action:?} is not an item: {other:?}"),
    }
}

#[test]
fn delays_show_their_value_and_reset_only_when_set() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    let e = build(&s);
    let label = |e: &[Entry], action: &Action| match entry_for(e, action) {
        Some(Entry::Item { label, .. }) => label.clone(),
        other => panic!("{other:?}"),
    };
    assert!(label(&e, &Action::DelayValue).starts_with("Delay: 0 ms"));
    assert!(!enabled(&e, &Action::ResetSubtitleDelay));
    assert!(!enabled(&e, &Action::ResetAudioDelay));
    s.sub_delay = 0.3;
    s.audio_delay = -0.05;
    let e = build(&s);
    assert!(enabled(&e, &Action::ResetSubtitleDelay));
    assert!(enabled(&e, &Action::ResetAudioDelay));
    let audio = items(&e[0]);
    let line = label(audio, &Action::DelayValue);
    assert_eq!(line, "Delay: \u{2212}50 ms  (Shift+G / Shift+H)");
    let line = label(items(&e[1]), &Action::DelayValue);
    assert_eq!(line, "Delay: +300 ms  (G / H)");
    assert_eq!(delay_millis(0.1 + 0.2), 300);
}

#[test]
fn subtitle_size_background_and_repeat_show_the_current_choice() {
    let mut s = state();
    s.subtitle_size = SubtitleSize::Large;
    s.subtitle_background = true;
    s.repeat = Repeat::Folder;
    let e = build(&s);
    let size = items(&e[1])
        .iter()
        .find(|i| matches!(i, Entry::Submenu { label, .. } if label == strings::subtitle_size()))
        .expect("size submenu");
    assert_eq!(
        checked_labels(size),
        vec![strings::text(Key::SubtitleLarge)]
    );
    assert_eq!(items(size).len(), 4);
    assert!(matches!(
        entry_for(&e, &Action::ToggleSubtitleBackground),
        Some(Entry::Item {
            checked: true,
            radio: false,
            enabled: true,
            ..
        })
    ));
    let repeat = &items(&e[2])[1];
    assert_eq!(
        checked_labels(repeat),
        vec![strings::text(Key::RepeatFolder)]
    );
    assert_eq!(items(repeat).len(), 3);
}

#[test]
fn repeat_and_size_keys_round_trip() {
    for (mode, _) in REPEAT_MODES {
        assert_eq!(repeat_from_key(repeat_key(mode)), Some(mode));
    }
    for (size, _) in SUBTITLE_SIZES {
        assert_eq!(subtitle_size_from_key(subtitle_size_key(size)), Some(size));
    }
    assert_eq!(repeat_from_key("sideways"), None);
    assert_eq!(subtitle_size_from_key("huge"), None);
}

#[test]
fn the_output_device_list_starts_with_the_default_and_checks_the_chosen_one() {
    let device = |name: &str, description: &str| AudioDevice {
        name: name.into(),
        description: description.into(),
    };
    let mut s = state();
    s.audio_devices = vec![
        device("auto", "Autoselect device"),
        device("pipewire/alsa_output.hdmi", "HDMI"),
        device("pulse/alsa_output.usb", "USB headset"),
    ];
    let sub = |s: &MenuState| {
        let e = build(s);
        items(&e[0])
            .iter()
            .find(|i| matches!(i, Entry::Submenu { label, .. } if label == strings::menu_output_device()))
            .cloned()
            .expect("device submenu")
    };
    let list = sub(&s);
    assert_eq!(
        labels(&list),
        vec![strings::output_device_default(), "HDMI", "USB headset"]
    );
    assert_eq!(
        checked_labels(&list),
        vec![strings::output_device_default()]
    );
    s.audio_device = Some("pulse/alsa_output.usb".into());
    assert_eq!(checked_labels(&sub(&s)), vec!["USB headset"]);
    // A remembered device that is not listed any more leaves nothing checked.
    s.audio_device = Some("pulse/gone".into());
    assert!(checked_labels(&sub(&s)).is_empty());
}

#[test]
fn open_recent_lists_ten_names_and_clears() {
    let mut s = state();
    s.remember_recent = true;
    s.recent = (0..12)
        .map(|i| PathBuf::from(format!("/media/film {i}.mkv")))
        .collect();
    let e = build(&s);
    let recent = e
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label == strings::menu_open_recent()))
        .expect("open recent");
    assert!(matches!(recent, Entry::Submenu { enabled: true, .. }));
    let names = labels(recent);
    assert_eq!(names.len(), 11, "ten files and Clear list");
    assert_eq!(names[0], "film 0.mkv");
    assert_eq!(names[9], "film 9.mkv");
    assert_eq!(names[10], strings::clear_recent());
    assert!(enabled(&e, &Action::ClearRecent));
    s.remember_recent = false;
    let e = build(&s);
    assert!(!enabled(&e, &Action::ClearRecent));
    let recent = e
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label == strings::menu_open_recent()))
        .unwrap();
    assert!(matches!(recent, Entry::Submenu { enabled: false, .. }));
    assert_eq!(labels(recent), vec![strings::clear_recent()]);
}

#[test]
fn audio_mode_disables_the_video_only_entries_like_windows() {
    let mut s = state();
    s.sub_delay = 0.1;
    s.audio_delay = 0.1;
    let video = build(&s);
    assert!(enabled(&video, &Action::LoadSubtitles));
    assert!(enabled(&video, &Action::ResetSubtitleDelay));
    assert!(enabled(&video, &Action::Subtitle(None)));
    s.audio_file = true;
    let audio = build(&s);
    assert!(!enabled(&audio, &Action::LoadSubtitles));
    assert!(!enabled(&audio, &Action::ResetSubtitleDelay));
    assert!(!enabled(&audio, &Action::Subtitle(None)));
    // The audio delay and the output device still make sense for a song.
    assert!(enabled(&audio, &Action::ResetAudioDelay));
    assert!(enabled(&audio, &Action::OutputDevice(None)));
    assert!(enabled(&audio, &Action::ToggleClearerDialogue));
}
