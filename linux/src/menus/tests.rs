mod cast;
mod chapters;
mod timers;
mod tracks;
mod video;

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
        vec![i18n::text(i18n::Key::SpeedNormal)]
    );
    assert_eq!(checked_labels(&items(&entries[3])[1]), vec!["16:9"]);
}

#[test]
fn an_audio_file_has_no_picture_in_picture_and_only_statistics_in_video() {
    let enabled = |e: &Entry| match e {
        Entry::Submenu { enabled, .. } | Entry::Item { enabled, .. } => *enabled,
        Entry::Separator => false,
    };
    let mut s = state();
    s.profile = MediaProfile::for_kind(MediaKind::Audio);
    let entries = build(&s);
    let pip = entries
        .iter()
        .find(|e| {
            matches!(
                e,
                Entry::Item {
                    action: Action::TogglePip,
                    ..
                }
            )
        })
        .expect("picture in picture entry");
    assert!(!enabled(pip));
    let video = entries
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label == i18n::menu_video()))
        .expect("video submenu");
    // Statistics must stay reachable; everything that has no meaning for sound stays off.
    assert!(enabled(video));
    let on: Vec<&Entry> = items(video).iter().filter(|e| enabled(e)).collect();
    assert_eq!(on.len(), 1);
    assert!(matches!(
        on[0],
        Entry::Item {
            action: Action::ShowStatistics,
            ..
        }
    ));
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
        i18n::text(i18n::Key::SpeedNormal),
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
    assert!(matches!(&entries[3], Entry::Submenu { enabled: false, .. }));
    // Playback holds preferences that can be set before a file is open, as on Windows.
    assert!(matches!(&entries[2], Entry::Submenu { enabled: true, .. }));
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

#[test]
fn speed_labels_and_aspect_keys() {
    assert_eq!(i18n::speed_label(1.0), i18n::text(i18n::Key::SpeedNormal));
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
