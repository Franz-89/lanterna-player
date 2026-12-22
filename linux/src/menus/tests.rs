use super::*;
use lanterna_core::MediaKind;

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
        profile: MediaProfile::default(),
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
            i18n::menu_audio(),
            i18n::menu_subtitles(),
            i18n::menu_playback(),
            i18n::menu_video(),
            "-",
            "pip",
            i18n::text(i18n::Key::MenuCast),
            "-",
            i18n::text(i18n::Key::MenuOpen),
            i18n::menu_open_recent(),
            "settings",
            "about"
        ]
    );
}

#[test]
fn generating_subtitles_follows_the_file_and_the_state_of_the_run() {
    i18n::set_language(i18n::Lang::En);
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
    i18n::set_language(i18n::Lang::En);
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
    s.profile = MediaProfile::for_kind(MediaKind::Audio);
    assert!(
        !facts(entry(&s)).1,
        "an audio file has no subtitles to translate"
    );
    s.profile = MediaProfile::default();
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
    i18n::set_language(i18n::Lang::En);
    let mut s = state();
    let find = |s: &MenuState| {
        let menu = build(s);
        items(&menu[1])
            .iter()
            .find(|e| matches!(e, Entry::Submenu { label, .. } if label == i18n::text(Key::MenuSpeechLanguage)))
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
    assert_eq!(checked_labels(&entries[1]), vec![i18n::subtitles_none()]);
    assert_eq!(
        checked_labels(&items(&entries[2])[0]),
        vec![i18n::speed_normal()]
    );
    assert_eq!(checked_labels(&items(&entries[3])[1]), vec!["16:9"]);
}

#[test]
fn an_audio_file_has_no_aspect_360_or_picture_in_picture() {
    let disabled = |e: &Entry| match e {
        Entry::Submenu { enabled, .. } | Entry::Item { enabled, .. } => !enabled,
        Entry::Separator => false,
    };
    let mut s = state();
    let video = build(&s);
    s.profile = MediaProfile::for_kind(MediaKind::Audio);
    let audio = build(&s);
    let titles = [i18n::menu_video(), i18n::picture_in_picture()];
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
    let sphere = &items(&e[3])[4];
    assert_eq!(
        labels(sphere),
        vec![
            i18n::projection_auto(),
            i18n::projection_on(),
            i18n::projection_on_180(),
            i18n::projection_off(),
            i18n::text(i18n::Key::LevelHorizon),
            i18n::reset_view(),
        ]
    );
    assert_eq!(checked_labels(sphere), vec![i18n::projection_auto()]);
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
        checked_labels(&items(&build(&s)[3])[4]),
        vec![i18n::projection_off()]
    );
    s.projection = Some(ProjectionOverride::Equirectangular180 {
        stereo: StereoLayout::Mono,
    });
    assert_eq!(
        checked_labels(&items(&build(&s)[3])[4]),
        vec![i18n::projection_on_180()]
    );
    s.is_360 = true;
    assert!(reset(&items(&build(&s)[3])[4]));
}

#[test]
fn the_level_horizon_entry_follows_the_setting_and_needs_a_levelled_360_video() {
    let level = |s: &MenuState| {
        items(&items(&build(s)[3])[4]).iter().find_map(|i| match i {
            Entry::Item {
                action: Action::ToggleLevelHorizon,
                checked,
                enabled,
                label,
                ..
            } => {
                assert_eq!(label, i18n::text(i18n::Key::LevelHorizon));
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
        i18n::speed_normal(),
        "1,25\u{d7}",
        "1,5\u{d7}",
        "2\u{d7}",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(labels(&items(&e[2])[0]), speeds);
    assert_eq!(
        labels(&items(&e[3])[1]),
        vec![i18n::aspect_auto(), "16:9", "4:3", "21:9", "1:1"]
    );
}

#[test]
fn subtitles_submenu_ends_with_load_after_a_separator() {
    i18n::set_language(i18n::Lang::En);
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
    // The delay, appearance, second subtitle and sync entries follow it, in the order of Windows.
    let names: Vec<String> = sub[load + 1..]
        .iter()
        .map(|e| match e {
            Entry::Submenu { label, .. } => format!("submenu {label}"),
            Entry::Item { action, .. } => format!("{action:?}"),
            Entry::Separator => "separator".into(),
        })
        .collect();
    assert!(names[0].starts_with("submenu Delay: "), "{names:?}");
    assert!(names[1].starts_with("submenu "), "{names:?}");
    assert!(names[2].starts_with("submenu "), "{names:?}");
    assert_eq!(names[3], "SubtitleSync");
    // The generated subtitles come next: the entry that starts or stops them, then the language.
    assert_eq!(names[4], "SpeechToggle");
    assert!(names[5].starts_with("submenu "), "{names:?}");
    // The translation of the subtitles comes last.
    assert_eq!(names[6], "TranslateToggle");
    assert_eq!(names.len(), 7);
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
        Entry::Submenu { enabled: true, items, .. }
            if matches!(&items[0], Entry::Item { action: Action::OpenFile, enabled: true, .. })
                && matches!(&items[1], Entry::Item { action: Action::OpenAddress, enabled: true, .. })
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
        matches!(&entries[0], Entry::Item { enabled: false, label, .. } if label == i18n::text(i18n::Key::MenuCastNone))
    );
    c.searching = true;
    assert!(
        matches!(build_cast(&c).last(), Some(Entry::Item { action: Action::CastSearch, enabled: false, label, .. }) if label == i18n::text(i18n::Key::MenuCastSearching))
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
    assert_eq!(video.len(), 8);
    assert!(matches!(
        &video[0],
        Entry::Item {
            action: Action::ShowStatistics,
            enabled: true,
            accel: Some("<Control>i"),
            ..
        }
    ));
    assert!(matches!(&video[1], Entry::Submenu { label, .. } if label == i18n::menu_aspect()));
    assert!(matches!(
        &video[2],
        Entry::Item {
            action: Action::ToggleFillScreen,
            accel: Some("z"),
            ..
        }
    ));
    assert!(
        matches!(&video[3], Entry::Submenu { label, .. } if label == i18n::text(Key::MenuRotate))
    );
    assert!(matches!(&video[4], Entry::Submenu { label, .. } if label == i18n::menu_360()));
    assert!(
        matches!(&video[5], Entry::Submenu { label, .. } if label == i18n::text(Key::MenuLogColors))
    );
    assert!(matches!(video[6], Entry::Separator));
    assert!(matches!(
        &video[7],
        Entry::Item {
            action: Action::Screenshot,
            enabled: true,
            accel: Some("<Control>s"),
            ..
        }
    ));
    let playback = items(&e[2]);
    assert_eq!(playback.len(), 8);
    assert!(
        matches!(&playback[5], Entry::Submenu { label, .. } if label == i18n::text(Key::MenuIntro))
    );
    assert!(matches!(&playback[0], Entry::Submenu { label, .. } if label == i18n::menu_speed()));
    assert!(
        matches!(&playback[1], Entry::Submenu { label, .. } if label.starts_with(i18n::menu_repeat()))
    );
    let actions: Vec<&Action> = playback[2..5]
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
        profile: MediaProfile::for_kind(MediaKind::Audio),
        ..state()
    });
    assert!(matches!(&audio[3], Entry::Submenu { enabled: false, .. }));
    assert!(matches!(&audio[2], Entry::Submenu { enabled: true, .. }));
}

#[test]
fn video_preferences_are_checked_and_unavailable_for_non_flat_video() {
    i18n::set_language(i18n::Lang::En);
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
    for (profile, is_360) in [
        (MediaProfile::for_kind(MediaKind::Audio), false),
        (MediaProfile::default(), true),
    ] {
        s.profile = profile;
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
    i18n::set_language(i18n::Lang::En);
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
    i18n::set_language(i18n::Lang::En);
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
            if label == i18n::text(Key::MenuKeepSubStyle)
    ));
    s.sub_style.no_encoder = true;
    assert!(matches!(
        sub_style(&s),
        Some(Entry::Item { label, checked: false, enabled: false, .. })
            if label == i18n::text(Key::MenuKeepSubStyleNoEncoder)
    ));
}

#[test]
fn speed_labels_and_aspect_keys() {
    assert_eq!(i18n::speed_label(1.0), i18n::speed_normal());
    assert_eq!(i18n::speed_label(0.75), "0,75\u{d7}");
    assert_eq!(i18n::speed_label(1.5), "1,5\u{d7}");
    assert_eq!(i18n::speed_label(2.0), "2\u{d7}");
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

/// The submenu whose label starts with `prefix`.
fn submenu_with<'a>(entries: &'a [Entry], prefix: &str) -> &'a Entry {
    entries
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label.starts_with(prefix)))
        .unwrap_or_else(|| panic!("no submenu starting with {prefix:?} in {entries:?}"))
}

fn submenu_enabled(entries: &[Entry], prefix: &str) -> bool {
    matches!(
        submenu_with(entries, prefix),
        Entry::Submenu { enabled: true, .. }
    )
}

fn enabled(entries: &[Entry], action: &Action) -> bool {
    match entry_for(entries, action) {
        Some(Entry::Item { enabled, .. }) => *enabled,
        other => panic!("{action:?} is not an item: {other:?}"),
    }
}

#[test]
fn delays_show_their_value_and_reset_only_when_set() {
    i18n::set_language(i18n::Lang::En);
    let mut s = state();
    let e = build(&s);
    let label = |e: &[Entry], action: &Action| match entry_for(e, action) {
        Some(Entry::Item { label, .. }) => label.clone(),
        other => panic!("{other:?}"),
    };
    assert!(label(&e, &Action::DelayValue).starts_with("Delay: 0 ms"));
    submenu_with(items(&e[1]), "Delay: 0 ms  (G / H)");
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
    // The subtitle delay is a submenu whose title carries the value and the keys.
    submenu_with(items(&e[1]), "Delay: +300 ms  (G / H)");
    assert_eq!(delay_millis(0.1 + 0.2), 300);
}

#[test]
fn subtitle_size_background_and_repeat_show_the_current_choice() {
    let mut s = state();
    s.subtitle_size = SubtitleSize::Large;
    s.subtitle_background = true;
    s.repeat = Repeat::Folder;
    let e = build(&s);
    let appearance = submenu_with(items(&e[1]), i18n::text(Key::SubtitleAppearance));
    let size = submenu_with(items(appearance), i18n::subtitle_size());
    assert_eq!(checked_labels(size), vec![i18n::text(Key::SubtitleLarge)]);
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
    assert_eq!(checked_labels(repeat), vec![i18n::text(Key::RepeatFolder)]);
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
            .find(|i| matches!(i, Entry::Submenu { label, .. } if label == i18n::menu_output_device()))
            .cloned()
            .expect("device submenu")
    };
    let list = sub(&s);
    assert_eq!(
        labels(&list),
        vec![i18n::output_device_default(), "HDMI", "USB headset"]
    );
    assert_eq!(checked_labels(&list), vec![i18n::output_device_default()]);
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
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label == i18n::menu_open_recent()))
        .expect("open recent");
    assert!(matches!(recent, Entry::Submenu { enabled: true, .. }));
    let names = labels(recent);
    assert_eq!(names.len(), 11, "ten files and Clear list");
    assert_eq!(names[0], "film 0.mkv");
    assert_eq!(names[9], "film 9.mkv");
    assert_eq!(names[10], i18n::clear_recent());
    assert!(enabled(&e, &Action::ClearRecent));
    s.remember_recent = false;
    let e = build(&s);
    assert!(!enabled(&e, &Action::ClearRecent));
    let recent = e
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label == i18n::menu_open_recent()))
        .unwrap();
    assert!(matches!(recent, Entry::Submenu { enabled: false, .. }));
    assert_eq!(labels(recent), vec![i18n::clear_recent()]);
}

#[test]
fn audio_mode_disables_the_video_only_entries_like_windows() {
    i18n::set_language(i18n::Lang::En);
    let mut s = state();
    s.sub_delay = 0.1;
    s.audio_delay = 0.1;
    let video = build(&s);
    assert!(enabled(&video, &Action::LoadSubtitles));
    assert!(enabled(&video, &Action::ResetSubtitleDelay));
    assert!(submenu_enabled(items(&video[1]), "Delay: +100 ms"));
    assert!(enabled(&video, &Action::Subtitle(None)));
    s.profile = MediaProfile::for_kind(MediaKind::Audio);
    let audio = build(&s);
    assert!(!enabled(&audio, &Action::LoadSubtitles));
    assert!(!submenu_enabled(items(&audio[1]), "Delay: +100 ms"));
    assert!(!enabled(&audio, &Action::Subtitle(None)));
    // The audio delay and the output device still make sense for a song.
    assert!(enabled(&audio, &Action::ResetAudioDelay));
    assert!(enabled(&audio, &Action::OutputDevice(None)));
    assert!(enabled(&audio, &Action::ToggleClearerDialogue));
}

#[test]
fn subtitle_appearance_groups_style_controls_and_keeps_delay_at_the_top_level() {
    i18n::set_language(i18n::Lang::En);
    let mut s = state();
    s.subtitle_background = true;
    s.sub_delay = 0.1;
    let entries = build(&s);
    let subtitles = items(&entries[1]);
    let appearance = items(submenu_with(subtitles, i18n::text(Key::SubtitleAppearance)));
    submenu_with(appearance, i18n::text(Key::SubtitleSize));
    assert!(matches!(
        entry_for(appearance, &Action::ToggleSubtitleBackground),
        Some(Entry::Item { checked: true, .. })
    ));
    submenu_with(subtitles, "Delay: +100 ms  (G / H)");
    assert!(!subtitles.iter().any(|entry| matches!(
        entry,
        Entry::Item {
            action: Action::ToggleSubtitleBackground,
            ..
        }
    )));
}

#[test]
fn the_delay_submenus_step_and_reset_like_windows() {
    i18n::set_language(i18n::Lang::En);
    let mut s = state();
    s.sub_delay = 0.1;
    s.subtitles.push(TrackItem {
        id: 2,
        label: "Original".into(),
    });
    s.subtitle_current = Some(1);
    s.secondary = SecondaryMenu {
        current: Some(2),
        original: None,
        delay: 0.05,
        position: None,
    };
    let entries = build(&s);
    let subtitles = items(&entries[1]);
    let primary = items(submenu_with(subtitles, "Delay: +100 ms"));
    assert_eq!(primary.len(), 3);
    for action in [
        Action::SubtitleDelay(-100),
        Action::SubtitleDelay(100),
        Action::ResetSubtitleDelay,
    ] {
        assert!(enabled(primary, &action), "{action:?}");
    }
    let second = items(submenu_with(subtitles, i18n::text(Key::SecondSubtitle)));
    let delay = items(submenu_with(second, "Delay: +50 ms"));
    for action in [
        Action::SecondaryDelay(Some(-50)),
        Action::SecondaryDelay(Some(50)),
        Action::SecondaryDelay(None),
    ] {
        assert!(enabled(delay, &action), "{action:?}");
    }
    // The position steps by five percent and stops at its ends.
    let position = items(submenu_with(second, "Position: 82%"));
    assert!(enabled(position, &Action::SecondaryPosition(77)));
    assert!(enabled(position, &Action::SecondaryPosition(87)));
    assert!(!enabled(position, &Action::SecondaryPosition(82)));
}

#[test]
fn second_subtitle_excludes_the_primary_and_checks_the_translation_source() {
    let mut s = state();
    s.subtitle_current = Some(1);
    s.subtitles.push(TrackItem {
        id: 2,
        label: "Original".into(),
    });
    s.secondary = SecondaryMenu {
        original: Some(2),
        current: Some(2),
        delay: 0.1,
        position: Some(77),
    };
    let entries = build(&s);
    let subtitles = items(&entries[1]);
    let second = items(submenu_with(subtitles, i18n::text(Key::SecondSubtitle)));
    assert!(matches!(
        entry_for(second, &Action::SecondarySubtitle(Some(2))),
        Some(Entry::Item { checked: true, .. })
    ));
    assert!(matches!(
        entry_for(second, &Action::ShowOriginalSubtitle(2)),
        Some(Entry::Item {
            checked: true,
            radio: false,
            ..
        })
    ));
    assert!(entry_for(second, &Action::SecondarySubtitle(Some(1))).is_none());
    assert_eq!(
        second
            .iter()
            .filter(|e| matches!(e, Entry::Submenu { enabled: true, .. }))
            .count(),
        2
    );
    // With no other track the second subtitle is greyed out.
    s.subtitles.pop();
    let entries = build(&s);
    assert!(!submenu_enabled(
        items(&entries[1]),
        i18n::text(Key::SecondSubtitle)
    ));
}

#[test]
fn sync_can_be_started_cancelled_and_undone_from_subtitles() {
    let mut s = state();
    let action_enabled = |s: &MenuState| enabled(&build(s), &Action::SubtitleSync);
    assert!(!action_enabled(&s));
    s.subtitle_sync.enabled = true;
    assert!(action_enabled(&s));
    s.subtitle_sync.progress = Some(35);
    assert!(action_enabled(&s));
    assert!(matches!(
        entry_for(&build(&s), &Action::SubtitleSync),
        Some(Entry::Item { label, .. }) if label.contains("35")
    ));
    s.subtitle_sync.progress = None;
    s.subtitle_sync.undo = true;
    let entries = build(&s);
    assert!(entry_for(&entries, &Action::SubtitleSync).is_none());
    assert!(enabled(&entries, &Action::UndoSubtitleSync));
}

#[test]
fn sync_and_second_subtitle_are_off_without_a_picture() {
    let mut s = state();
    s.subtitle_sync.enabled = true;
    s.subtitle_sync.undo = true;
    s.profile = MediaProfile::for_kind(MediaKind::Audio);
    let entries = build(&s);
    assert!(!enabled(&entries, &Action::UndoSubtitleSync));
    s.subtitle_sync.undo = false;
    assert!(!enabled(&build(&s), &Action::SubtitleSync));
}

fn sleep_menu() -> SleepMenu {
    SleepMenu {
        can_suspend: true,
        can_shutdown: true,
        ..SleepMenu::default()
    }
}

fn sleep_submenu(sleep: SleepMenu) -> Entry {
    let e = build(&MenuState { sleep, ..state() });
    items(&e[2])
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label.starts_with(i18n::text(Key::MenuSleepTimer))))
        .cloned()
        .expect("sleep timer submenu")
}

#[test]
fn the_sleep_timer_submenu_offers_the_times_the_end_of_file_and_playlist_then_the_actions() {
    let sub = sleep_submenu(sleep_menu());
    let actions: Vec<&Action> = items(&sub)
        .iter()
        .filter_map(|e| match e {
            Entry::Item { action, .. } => Some(action),
            _ => None,
        })
        .collect();
    assert_eq!(
        actions,
        [
            &Action::SleepSetting(SleepSetting::Off),
            &Action::SleepSetting(SleepSetting::Minutes(15)),
            &Action::SleepSetting(SleepSetting::Minutes(30)),
            &Action::SleepSetting(SleepSetting::Minutes(60)),
            &Action::SleepSetting(SleepSetting::Minutes(90)),
            &Action::SleepSetting(SleepSetting::EndOfFile),
            &Action::SleepSetting(SleepSetting::EndOfPlaylist),
            &Action::SleepAction(SleepAction::Pause),
            &Action::SleepAction(SleepAction::Close),
            &Action::SleepAction(SleepAction::Suspend),
            &Action::SleepAction(SleepAction::Shutdown),
        ]
    );
    assert!(items(&sub).iter().any(|e| matches!(e, Entry::Separator)));
}

#[test]
fn the_sleep_timer_marks_the_setting_and_the_action_and_names_the_time_left() {
    let sub = sleep_submenu(SleepMenu {
        setting: SleepSetting::Minutes(30),
        minutes_left: Some(12),
        action: SleepAction::Close,
        ..sleep_menu()
    });
    let Entry::Submenu { label, .. } = &sub else {
        unreachable!()
    };
    assert!(label.contains("12"), "{label}");
    assert_eq!(
        checked_labels(&sub),
        [
            i18n::text_with(Key::SleepMinutes, &[("minutes", "30")]),
            i18n::text(Key::SleepThenClose).to_string()
        ]
    );
}

#[test]
fn an_action_the_system_cannot_do_is_left_out_of_the_sleep_timer() {
    let sub = sleep_submenu(SleepMenu {
        can_suspend: false,
        can_shutdown: false,
        ..sleep_menu()
    });
    let labels: Vec<&str> = items(&sub)
        .iter()
        .filter_map(|e| match e {
            Entry::Item { label, .. } => Some(label.as_str()),
            _ => None,
        })
        .collect();
    assert!(labels.contains(&i18n::text(Key::SleepThenPause)));
    assert!(labels.contains(&i18n::text(Key::SleepThenClose)));
    assert!(!labels.contains(&i18n::text(Key::SleepThenSuspend)));
    assert!(!labels.contains(&i18n::text(Key::SleepThenShutdown)));
}

#[test]
fn the_sleep_choices_have_stable_keys() {
    for setting in crate::series::sleep::LADDER {
        assert_eq!(
            sleep_setting_from_key(&sleep_setting_key(setting)),
            Some(setting)
        );
    }
    for action in SleepAction::ALL {
        assert_eq!(
            sleep_action_from_key(sleep_action_key(action)),
            Some(action)
        );
    }
    assert_eq!(sleep_setting_from_key("7"), None);
    assert_eq!(sleep_action_from_key("hibernate"), None);
}

#[test]
fn the_intro_submenu_marks_the_end_only_after_a_start_and_forgets_only_a_mark() {
    let mut s = state();
    let actions = [
        Action::MarkIntroStart,
        Action::MarkIntroEnd,
        Action::ClearIntro,
    ];
    let order: Vec<_> = {
        let entries = build(&s);
        let Entry::Submenu { items, .. } = entries
            .iter()
            .find_map(|top| {
                match top {
                Entry::Submenu { items, .. } => items.iter().find(|e| {
                    matches!(e, Entry::Submenu { label, .. } if label == i18n::text(Key::MenuIntro))
                }),
                _ => None,
            }
            })
            .expect("intro submenu in Playback")
        else {
            unreachable!()
        };
        assert!(matches!(items[2], Entry::Separator));
        items
            .iter()
            .filter_map(|e| match e {
                Entry::Item { action, .. } => Some(action.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(order, actions);
    let state_of = |s: &MenuState| actions.clone().map(|a| enabled(&build(s), &a));
    assert_eq!(state_of(&s), [false, false, false]);
    s.intro.can_mark = true;
    assert_eq!(state_of(&s), [true, false, false]);
    s.intro.start_at = Some(65.0);
    s.intro.has_mark = true;
    assert_eq!(state_of(&s), [true, true, true]);
    assert!(matches!(
        entry_for(&build(&s), &Action::MarkIntroEnd),
        Some(Entry::Item { label, .. }) if label.contains("01:05")
    ));
    // A mark can be forgotten from a file that cannot be fingerprinted.
    s.intro = IntroMenu {
        has_mark: true,
        ..IntroMenu::default()
    };
    assert_eq!(state_of(&s), [false, false, true]);
}

#[test]
fn open_holds_the_file_and_the_address_and_statistics_need_a_file() {
    let mut s = state();
    let e = build(&s);
    let open = submenu_with(&e, i18n::text(Key::MenuOpen));
    assert!(matches!(
        &items(open)[0],
        Entry::Item {
            action: Action::OpenFile,
            accel: Some("<Control>o"),
            ..
        }
    ));
    assert!(matches!(
        &items(open)[1],
        Entry::Item {
            action: Action::OpenAddress,
            enabled: true,
            accel: Some("<Control>l"),
            ..
        }
    ));
    assert!(enabled(
        items(submenu_with(&e, i18n::menu_video())),
        &Action::ShowStatistics
    ));
    s.has_media = false;
    let e = build(&s);
    assert!(!enabled(
        items(submenu_with(&e, i18n::menu_video())),
        &Action::ShowStatistics
    ));
    s.has_media = true;
    s.pip = true;
    let e = build(&s);
    assert!(!enabled(
        items(submenu_with(&e, i18n::menu_video())),
        &Action::ShowStatistics
    ));
}

#[test]
fn the_audio_menu_says_the_receiver_sets_the_volume_only_while_it_does() {
    let mut s = state();
    let has = |s: &MenuState| {
        let e = build(s);
        entry_for(
            items(submenu_with(&e, i18n::menu_audio())),
            &Action::VolumePassthrough,
        )
        .cloned()
    };
    assert!(has(&s).is_none());
    s.audio_passthrough = true;
    match has(&s) {
        Some(Entry::Item { label, enabled, .. }) => {
            assert_eq!(label, i18n::text(Key::VolumePassthrough));
            assert!(!enabled, "a line to read, not a choice");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_playback_menu_ends_with_the_phone_remote_check_item() {
    let state = |remote_on: bool, pip: bool| MenuState {
        remote_on,
        pip,
        ..MenuState::default()
    };
    let e = build(&state(false, false));
    assert!(matches!(
        items(&e[2]).last(),
        Some(Entry::Item { action: Action::PhoneRemote, checked: false, enabled: true, label, .. })
            if label == i18n::text(Key::RemoteMenu)
    ));
    let e = build(&state(true, false));
    assert!(matches!(
        items(&e[2]).last(),
        Some(Entry::Item {
            checked: true,
            enabled: true,
            ..
        })
    ));
    // The compact window has no panels.
    let e = build(&state(true, true));
    assert!(matches!(
        items(&e[2]).last(),
        Some(Entry::Item { enabled: false, .. })
    ));
}

#[test]
fn each_picture_menu_entry_follows_its_own_profile_capability() {
    let mut s = state();
    s.profile = MediaProfile {
        rotate: true,
        fill_screen: true,
        ..MediaProfile::for_kind(MediaKind::Audio)
    };
    let e = build(&s);
    assert!(matches!(&e[3], Entry::Submenu { enabled: true, .. }));
    let video = items(&e[3]);
    assert!(!submenu_enabled(video, i18n::menu_aspect()));
    assert!(enabled(&e, &Action::ToggleFillScreen));
    assert!(submenu_enabled(video, i18n::text(Key::MenuRotate)));
    assert!(enabled(&e, &Action::Rotate(90)));
    assert!(!submenu_enabled(video, i18n::menu_360()));
    assert!(!enabled(&e, &Action::Screenshot));
    assert!(!enabled(&e, &Action::TogglePip));
    assert!(!enabled(&e, &Action::LoadSubtitles));
}

fn picture_state() -> MenuState {
    MenuState {
        profile: MediaProfile::for_kind(MediaKind::Image),
        has_previous: true,
        has_next: true,
        playlist_count: 3,
        ..state()
    }
}

#[test]
fn a_picture_menu_leads_the_playback_submenu_with_the_folder_and_the_slideshow() {
    i18n::set_language(i18n::Lang::En);
    let e = build(&picture_state());
    let playback = items(&e[2]);
    let actions: Vec<&Action> = playback
        .iter()
        .filter_map(|e| match e {
            Entry::Item { action, .. } => Some(action),
            _ => None,
        })
        .collect();
    assert_eq!(
        actions[..3],
        [
            &Action::PreviousFile,
            &Action::NextFile,
            &Action::ToggleSlideshow
        ]
    );
    assert!(matches!(&playback[3], Entry::Separator));
    // The keys of the picture scope.
    assert!(matches!(
        &playback[0],
        Entry::Item { label, .. } if label.contains('\u{2190}')
    ));
    assert!(matches!(
        &playback[2],
        Entry::Item { label, enabled: true, checked: false, .. } if label.contains("Space")
    ));
    // Speed is off, and so are the series and the sleep timer.
    assert!(!submenu_enabled(playback, i18n::menu_speed()));
    assert!(
        playback.iter().all(|e| !matches!(
            e,
            Entry::Submenu { label, .. } if label == i18n::text(Key::MenuIntro)
                || label.starts_with(i18n::text(Key::MenuSleepTimer))
        )),
        "{playback:?}"
    );
}

#[test]
fn the_slideshow_needs_a_folder_and_shows_when_it_runs() {
    i18n::set_language(i18n::Lang::En);
    let mut s = picture_state();
    s.playlist_count = 1;
    let alone = build(&s);
    assert!(!enabled(&alone, &Action::ToggleSlideshow));
    s.slideshow = true;
    let running = build(&s);
    assert!(enabled(&running, &Action::ToggleSlideshow));
    assert!(matches!(
        entry_for(&running, &Action::ToggleSlideshow),
        Some(Entry::Item { checked: true, .. })
    ));
    s.has_previous = false;
    assert!(!enabled(&build(&s), &Action::PreviousFile));
}

#[test]
fn a_picture_has_no_audio_subtitles_or_speed_and_a_video_has_no_picture_items() {
    let picture = build(&picture_state());
    assert!(matches!(&picture[0], Entry::Submenu { enabled: false, .. }));
    assert!(matches!(&picture[1], Entry::Submenu { enabled: false, .. }));
    let video = build(&state());
    assert!(matches!(&video[0], Entry::Submenu { enabled: true, .. }));
    assert!(matches!(&video[1], Entry::Submenu { enabled: true, .. }));
    for action in [
        Action::PreviousFile,
        Action::ToggleSlideshow,
        Action::ImageZoomIn,
    ] {
        assert!(entry_for(&video, &action).is_none(), "{action:?}");
    }
}

#[test]
fn the_zoom_submenu_checks_fit_or_actual_size_and_the_rotation_shows_its_key() {
    i18n::set_language(i18n::Lang::En);
    let mut s = picture_state();
    s.rotation = 90;
    let e = build(&s);
    let video = items(&e[3]);
    let zoom = video
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label == i18n::text(Key::MenuZoom)))
        .unwrap();
    assert!(matches!(zoom, Entry::Submenu { enabled: true, .. }));
    assert_eq!(checked_labels(zoom).len(), 1);
    assert!(checked_labels(zoom)[0].starts_with(i18n::text(Key::ZoomFit)));
    // Zoomed to 1:1: the actual size is the checked one.
    s.image_view = Some(lanterna_core::ImageViewState {
        scale: 1.0,
        fit: false,
        pannable: true,
    });
    let e = build(&s);
    let zoom = items(&e[3])
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label == i18n::text(Key::MenuZoom)))
        .unwrap();
    assert!(checked_labels(zoom)[0].starts_with(i18n::text(Key::ZoomActual)));
    // The turn has its key in the picture scope, and every angle is offered.
    let rotate = video
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label.starts_with(i18n::text(Key::MenuRotate))))
        .unwrap();
    assert!(matches!(rotate, Entry::Submenu { label, .. } if label.contains("(R)")));
    assert_eq!(items(rotate).len(), ROTATIONS.len());
    assert_eq!(checked_labels(rotate), ["90\u{b0}"]);
    // A 360 view has no zoom of its own to offer.
    s.is_360 = true;
    let e = build(&s);
    let zoom = items(&e[3])
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label == i18n::text(Key::MenuZoom)))
        .unwrap();
    assert!(matches!(zoom, Entry::Submenu { enabled: false, .. }));
}

#[test]
fn the_interval_choices_check_the_current_one_and_keep_an_unlisted_one() {
    i18n::set_language(i18n::Lang::En);
    let values = |current| -> Vec<(Action, bool)> {
        slideshow_interval_entries(current)
            .into_iter()
            .filter_map(|e| match e {
                Entry::Item {
                    action, checked, ..
                } => Some((action, checked)),
                _ => None,
            })
            .collect()
    };
    let listed = values(5);
    assert_eq!(listed.len(), 7);
    assert_eq!(listed.iter().filter(|(_, on)| *on).count(), 1);
    assert_eq!(listed[2], (Action::SlideshowInterval(5), true));
    let unlisted = values(15);
    assert_eq!(unlisted.len(), 8);
    assert_eq!(unlisted[4], (Action::SlideshowInterval(15), true));
}
