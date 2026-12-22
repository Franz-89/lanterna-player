use super::*;

use super::build::recent_menu;
use super::popup::menu_text;
use crate::panels::settings::preferences::AbLoop;
use crate::strings;
use crate::strings::Key;
use lanterna_core::MediaKind;
use lanterna_core::MediaProfile;
use lanterna_core::ProjectionOverride;
use lanterna_core::Repeat;
use lanterna_core::StereoLayout;
use lanterna_core::SubtitleSize;
use std::path::PathBuf;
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
        ..MenuState::default()
    }
}

fn checked_labels(e: &Entry) -> Vec<String> {
    match e {
        Entry::Submenu { items, .. } => items
            .iter()
            .filter_map(|i| match i {
                Entry::Item {
                    label,
                    checked: true,
                    ..
                } => Some(label.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The items of the submenu at `entries[index]`.
fn items(entries: &[Entry], index: usize) -> &[Entry] {
    match &entries[index] {
        Entry::Submenu { items, .. } => items,
        other => panic!("not a submenu: {other:?}"),
    }
}

fn submenu_with<'a>(items: &'a [Entry], label: &str) -> &'a Entry {
    items
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label: l, .. } if l == label))
        .expect("submenu present")
}

/// The 360 submenu of the Video submenu.
fn spherical(entries: &[Entry]) -> Entry {
    submenu_with(items(entries, 3), strings::menu_360()).clone()
}

fn item_with(items: &[Entry], action: Action) -> &Entry {
    items
        .iter()
        .find(|e| matches!(e, Entry::Item { action: a, .. } if *a == action))
        .expect("item present")
}

#[test]
fn video_preferences_are_checked_and_unavailable_for_non_flat_video() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    s.fill_screen = true;
    s.prefs.rotation = Some(90);
    let menu = build(&s);
    let video = items(&menu, 3);
    assert!(matches!(item_with(video, Action::ToggleFillScreen),
        Entry::Item { enabled: true, checked: true, label, .. } if label == "Fill screen\tZ"));
    let rotate = submenu_with(video, strings::text(Key::MenuRotate));
    assert_eq!(checked_labels(rotate), ["90°"]);
    assert!(matches!(rotate, Entry::Submenu { enabled: true, items, .. }
        if items.len() == 4 && items.iter().all(|e| matches!(e, Entry::Item { radio: true, enabled: true, .. }))));
    for (profile, is_360) in [
        (MediaProfile::for_kind(MediaKind::Audio), false),
        (MediaProfile::default(), true),
    ] {
        s.profile = profile;
        s.is_360 = is_360;
        let menu = build(&s);
        let video = items(&menu, 3);
        assert!(matches!(
            item_with(video, Action::ToggleFillScreen),
            Entry::Item { enabled: false, .. }
        ));
        assert!(matches!(
            submenu_with(video, strings::text(Key::MenuRotate)),
            Entry::Submenu { enabled: false, .. }
        ));
    }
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
        let menu = build(&s);
        let playback = items(&menu, 2);
        assert!(
            matches!(item_with(playback, Action::RepeatAb), Entry::Item { enabled: true, checked: c, label, .. }
            if *c == checked && *label == format!("{expected}\tB"))
        );
        assert!(matches!(
            item_with(playback, Action::ToggleShuffle),
            Entry::Item { enabled: false, .. }
        ));
        assert!(
            matches!(item_with(playback, Action::OpenPlaylist), Entry::Item { enabled: true, label, .. }
            if label == "Playlist\tCtrl+P")
        );
        assert_eq!(playback.len(), 8);
        assert!(items(&menu, 3).len() <= 8);
    }
    s.playlist_count = 3;
    s.shuffled = true;
    s.pip = true;
    s.can_repeat_ab = false;
    let menu = build(&s);
    let playback = items(&menu, 2);
    assert!(matches!(
        item_with(playback, Action::ToggleShuffle),
        Entry::Item {
            enabled: true,
            checked: true,
            ..
        }
    ));
    assert!(matches!(
        item_with(playback, Action::OpenPlaylist),
        Entry::Item { enabled: false, .. }
    ));
    assert!(matches!(
        item_with(playback, Action::RepeatAb),
        Entry::Item { enabled: false, .. }
    ));
}

#[test]
fn generating_subtitles_follows_the_file_and_the_state_of_the_run() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    let entry = |s: &MenuState| item_with(items(&build(s), 1), Action::SpeechToggle).clone();
    // Not usable (a stream, a file without sound, casting): shown, never hidden, but disabled.
    assert!(
        matches!(entry(&s), Entry::Item { enabled: false, checked: false, label, .. } if label == "Generate subtitles…")
    );
    s.can_generate = true;
    assert!(
        matches!(entry(&s), Entry::Item { enabled: true, checked: false, label, .. } if label == "Generate subtitles…")
    );
    // While something runs the same entry stops it, with the progress; it stays usable even
    // when the file would not allow starting (the user must always be able to stop).
    s.can_generate = false;
    s.speech.run = SpeechRun::Downloading(42);
    assert!(
        matches!(entry(&s), Entry::Item { enabled: true, checked: true, label, .. } if label == "Cancel download (42%)")
    );
    s.speech.run = SpeechRun::Generating(7);
    assert!(
        matches!(entry(&s), Entry::Item { enabled: true, checked: true, label, .. } if label == "Stop generating subtitles (7%)")
    );
}

#[test]
fn translating_follows_the_subtitle_and_the_state_of_the_run() {
    use crate::speech::logic::TranslateAvail;
    strings::set_language(strings::Lang::En);
    let mut s = state();
    s.has_media = true;
    s.translate.language = "Italian".into();
    let entry = |s: &MenuState| item_with(items(&build(s), 1), Action::TranslateToggle).clone();
    let label_enabled = |s: &MenuState| match entry(s) {
        Entry::Item {
            label,
            enabled,
            checked,
            ..
        } => (label, enabled, checked),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        label_enabled(&s),
        ("Translate into Italian".to_string(), false, false),
        "no subtitle chosen"
    );
    s.translate.avail = TranslateAvail::Ready;
    s.profile = MediaProfile::default();
    assert_eq!(
        label_enabled(&s),
        ("Translate into Italian".to_string(), true, false)
    );
    s.translate.avail = TranslateAvail::SameLanguage;
    assert_eq!(
        label_enabled(&s),
        (
            "Translate into Italian (same language)".to_string(),
            false,
            false
        )
    );
    s.translate.avail = TranslateAvail::Pictures;
    assert!(!label_enabled(&s).1 && label_enabled(&s).0.contains("pictures"));
    s.translate.run = TranslateRun::Translating(12);
    assert_eq!(
        label_enabled(&s),
        ("Stop translating (12%)".to_string(), true, true),
        "stopping stays possible whatever the subtitle"
    );
    s.translate.run = TranslateRun::Downloading(3);
    assert_eq!(
        label_enabled(&s),
        ("Cancel download (3%)".to_string(), true, true)
    );
}

#[test]
fn the_spoken_language_is_automatic_or_one_of_the_ten_and_the_submenu_stays_small() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    let menu = build(&s);
    let language = submenu_with(items(&menu, 1), strings::text(Key::MenuSpeechLanguage)).clone();
    assert_eq!(checked_labels(&language), ["Automatic"]);
    let Entry::Submenu { items: choices, .. } = &language else {
        panic!("a submenu")
    };
    assert_eq!(choices.len(), 11);
    assert!(choices.iter().all(|e| matches!(
        e,
        Entry::Item {
            radio: true,
            enabled: true,
            ..
        }
    )));
    s.speech.language = Some("de".into());
    let menu = build(&s);
    assert_eq!(
        checked_labels(submenu_with(
            items(&menu, 1),
            strings::text(Key::MenuSpeechLanguage)
        )),
        ["German"]
    );
    // 3.O: at most 8 entries besides the track list, the translation included.
    let subtitles = items(&menu, 1);
    let besides_tracks = subtitles
        .iter()
        .filter(|e| !matches!(e, Entry::Separator))
        .count()
        - 2;
    assert!(
        besides_tracks <= 8,
        "{besides_tracks} entries: 3.O allows 8 besides the tracks"
    );
}

#[test]
fn the_top_level_has_eleven_entries_in_order() {
    let entries = build(&state());
    assert_eq!(
        entries
            .iter()
            .filter(|e| !matches!(e, Entry::Separator))
            .count(),
        11
    );
    let labels: Vec<&str> = entries
        .iter()
        .take(4)
        .map(|e| match e {
            Entry::Submenu { label, .. } => label.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        labels,
        vec![
            strings::menu_audio(),
            strings::menu_subtitles(),
            strings::menu_playback(),
            strings::menu_video()
        ]
    );
    assert_eq!(entries[4], Entry::Separator);
    assert!(matches!(
        &entries[5],
        Entry::Item {
            action: Action::ToggleTopmost,
            ..
        }
    ));
    assert!(matches!(
        &entries[6],
        Entry::Item {
            action: Action::TogglePip,
            ..
        }
    ));
    assert!(
        matches!(&entries[7], Entry::Submenu { label, .. } if label == strings::text(strings::Key::MenuCast))
    );
    assert_eq!(entries[8], Entry::Separator);
    let Entry::Submenu {
        label,
        items,
        enabled: true,
    } = &entries[9]
    else {
        panic!("Open submenu");
    };
    assert_eq!(label, strings::text(Key::MenuOpen));
    assert!(matches!(
        &items[0],
        Entry::Item {
            action: Action::OpenFile,
            ..
        }
    ));
    assert!(matches!(
        &items[1],
        Entry::Item {
            action: Action::OpenAddress,
            ..
        }
    ));
    assert!(matches!(
        &entries[10],
        Entry::Submenu { label, .. } if label == strings::text(Key::MenuOpenRecent)
    ));
    assert!(matches!(
        &entries[11],
        Entry::Item {
            action: Action::OpenSettings,
            ..
        }
    ));
    assert!(matches!(
        &entries[12],
        Entry::Item {
            action: Action::OpenAbout,
            ..
        }
    ));
}

#[test]
fn playback_holds_the_speed_with_the_current_one_checked() {
    let entries = build(&state());
    let speed = submenu_with(items(&entries, 2), strings::menu_speed());
    assert_eq!(checked_labels(speed), vec![strings::speed_normal()]);
    let Entry::Submenu { enabled, items, .. } = speed else {
        unreachable!()
    };
    assert!(*enabled);
    assert_eq!(items.len(), SPEEDS.len());
}

#[test]
fn video_holds_aspect_360_and_the_screenshot() {
    let entries = build(&state());
    let video = items(&entries, 3);
    assert_eq!(
        checked_labels(submenu_with(video, strings::menu_aspect())),
        vec!["16:9"]
    );
    submenu_with(video, strings::menu_360());
    assert!(matches!(
        video.last(),
        Some(Entry::Item {
            action: Action::Screenshot,
            enabled: true,
            ..
        })
    ));
    assert!(video.len() <= 8);
    assert!(
        !entries.iter().any(|e| matches!(
            e,
            Entry::Item {
                action: Action::Screenshot,
                ..
            }
        )),
        "no screenshot at the top level"
    );
}

#[test]
fn log_colors_offer_each_format_and_a_lut_for_video_only() {
    use lanterna_core::media::log_video::{LogColors, LogProfile};
    let mut s = state();
    s.profile = MediaProfile::for_kind(MediaKind::Video);
    s.log_colors = LogColors::Profile(LogProfile::VLog);
    let entries = build(&s);
    let video = items(&entries, 3);
    let log = submenu_with(video, strings::text(Key::MenuLogColors));
    assert!(matches!(log, Entry::Submenu { enabled: true, .. }));
    assert_eq!(checked_labels(log), vec!["Panasonic V-Log"]);
    let Entry::Submenu { items: choices, .. } = log else {
        unreachable!()
    };
    // Off, the five formats, a separator, the file picker.
    assert_eq!(choices.len(), 8);
    item_with(choices, Action::LoadLut);

    s.profile = MediaProfile::for_kind(MediaKind::Audio);
    let entries = build(&s);
    let log = submenu_with(items(&entries, 3), strings::text(Key::MenuLogColors));
    assert!(matches!(log, Entry::Submenu { enabled: false, .. }));
}

#[test]
fn current_choices_are_checked() {
    let entries = build(&state());
    assert_eq!(checked_labels(&entries[0]), vec!["Inglese"]);
    assert_eq!(checked_labels(&entries[1]), vec![strings::subtitles_none()]);
}

#[test]
fn the_360_submenu_checks_the_current_choice_and_resets_only_when_active() {
    let mut s = state();
    assert_eq!(
        checked_labels(&spherical(&build(&s))),
        vec![strings::projection_auto()]
    );
    s.projection = Some(ProjectionOverride::Flat);
    assert_eq!(
        checked_labels(&spherical(&build(&s))),
        vec![strings::projection_off()]
    );
    s.projection = Some(ProjectionOverride::Equirectangular180 {
        stereo: StereoLayout::Mono,
    });
    assert_eq!(
        checked_labels(&spherical(&build(&s))),
        vec![strings::projection_on_180()]
    );
    let reset_enabled = |s: &MenuState| match &spherical(&build(s)) {
        Entry::Submenu { items, .. } => items.iter().any(|i| {
            matches!(
                i,
                Entry::Item {
                    action: Action::ResetView,
                    enabled: true,
                    ..
                }
            )
        }),
        _ => false,
    };
    assert!(!reset_enabled(&s));
    s.is_360 = true;
    assert!(reset_enabled(&s));
}

#[test]
fn the_level_horizon_entry_follows_the_setting_and_needs_a_levelled_360_video() {
    let level = |s: &MenuState| match &spherical(&build(s)) {
        Entry::Submenu { items, .. } => items.iter().find_map(|i| match i {
            Entry::Item {
                action: Action::ToggleLevelHorizon,
                checked,
                enabled,
                label,
                ..
            } => {
                assert_eq!(label, strings::text(Key::LevelHorizon));
                Some((*checked, *enabled))
            }
            _ => None,
        }),
        _ => None,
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
fn subtitle_track_replaces_the_off_choice() {
    let mut s = state();
    s.subtitle_current = Some(1);
    assert_eq!(checked_labels(&build(&s)[1]), vec!["Italiano"]);
}

#[test]
fn menu_without_media_disables_what_needs_a_file() {
    let entries = build(&MenuState {
        speed: 1.0,
        ..MenuState::default()
    });
    assert!(matches!(&entries[3], Entry::Submenu { enabled: false, .. }));
    assert!(matches!(&entries[2], Entry::Submenu { enabled: true, .. }));
    assert!(matches!(
        &items(&entries, 2)[0],
        Entry::Submenu { enabled: false, .. }
    ));
    assert!(matches!(
        item_with(items(&entries, 2), Action::PhoneRemote),
        Entry::Item {
            enabled: true,
            checked: false,
            ..
        }
    ));
    assert!(
        entries[..2]
            .iter()
            .all(|e| matches!(e, Entry::Submenu { enabled: true, .. }))
    );
    assert!(items(&entries, 1).iter().any(|e| matches!(
        e,
        Entry::Item {
            action: Action::LoadSubtitles,
            enabled: false,
            ..
        }
    )));
    assert!(matches!(
        &entries[6],
        Entry::Item {
            action: Action::TogglePip,
            enabled: false,
            ..
        }
    ));
    assert!(matches!(
        &entries[11],
        Entry::Item {
            action: Action::OpenSettings,
            enabled: true,
            ..
        }
    ));
    assert!(
        matches!(&entries[7], Entry::Submenu { enabled: false, .. }),
        "the cast list needs a file"
    );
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
}

#[test]
fn delays_show_signed_values_shortcuts_and_reset_only_when_needed() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    s.prefs.sub_delay = Some(0.30000000000000004);
    s.prefs.audio_delay = Some(-0.05);
    let entries = build(&s);
    let audio = items(&entries, 0);
    let subs = items(&entries, 1);
    assert!(audio.iter().any(
        |e| matches!(e, Entry::Item { action: Action::DelayValue, enabled: false, label, .. }
        if label == "Delay: \u{2212}50 ms\tShift+G / Shift+H")
    ));
    let Entry::Submenu { items: delay, .. } = submenu_with(subs, "Delay: +300 ms\tG / H") else {
        unreachable!()
    };
    assert!(matches!(
        item_with(delay, Action::ResetSubtitleDelay),
        Entry::Item { enabled: true, .. }
    ));
    s.prefs.sub_delay = None;
    let updated = build(&s);
    let Entry::Submenu { items: delay, .. } =
        submenu_with(items(&updated, 1), "Delay: 0 ms\tG / H")
    else {
        unreachable!()
    };
    assert!(matches!(
        item_with(delay, Action::ResetSubtitleDelay),
        Entry::Item { enabled: false, .. }
    ));
}

#[test]
fn repeat_size_and_audio_device_show_current_radio_choices() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    s.repeat = Repeat::Folder;
    s.subtitle_size = SubtitleSize::ExtraLarge;
    s.subtitle_background = true;
    s.clearer_dialogue = true;
    s.audio_device = Some("wasapi/abc".into());
    s.audio_devices = vec![
        AudioDevice {
            name: "auto".into(),
            description: "Ignored".into(),
        },
        AudioDevice {
            name: "wasapi/abc".into(),
            description: "Speakers".into(),
        },
    ];
    let entries = build(&s);
    let audio = items(&entries, 0);
    let subs = items(&entries, 1);
    let Entry::Submenu { items: devices, .. } = submenu_with(audio, "Output device") else {
        unreachable!()
    };
    assert_eq!(devices.len(), 2);
    assert!(
        matches!(&devices[0], Entry::Item { action: Action::OutputDevice(None), label, .. } if label == "Windows default")
    );
    assert_eq!(
        checked_labels(submenu_with(audio, "Output device")),
        ["Speakers"]
    );
    let appearance = submenu_with(subs, "Appearance");
    let Entry::Submenu { items: style, .. } = appearance else {
        unreachable!()
    };
    assert_eq!(checked_labels(submenu_with(style, "Size")), ["Extra large"]);
    assert_eq!(
        checked_labels(submenu_with(items(&entries, 2), "Repeat\tCtrl+R")),
        ["Folder"]
    );
    assert!(checked_labels(&entries[0]).contains(&"Clearer dialogue\tD".to_string()));
    assert!(checked_labels(appearance).contains(&"Dark background".to_string()));
}

#[test]
fn recent_menu_limits_entries_and_respects_the_setting() {
    let mut s = state();
    s.recent = (0..15)
        .map(|i| PathBuf::from(format!("folder/{i} & file.mp4")))
        .collect();
    assert!(matches!(
        recent_menu(&s),
        Entry::Submenu { enabled: false, .. }
    ));
    s.remember_recent = true;
    let Entry::Submenu {
        enabled: true,
        items,
        ..
    } = recent_menu(&s)
    else {
        panic!("no recent menu")
    };
    assert_eq!(items.len(), 12);
    assert!(
        matches!(&items[0], Entry::Item { action: Action::OpenRecent(path), label, .. }
        if path == &s.recent[0] && menu_text(label) == "0 && file.mp4")
    );
    assert_eq!(items[10], Entry::Separator);
    assert!(matches!(
        &items[11],
        Entry::Item {
            action: Action::ClearRecent,
            enabled: true,
            ..
        }
    ));
    s.recent.clear();
    assert!(matches!(
        recent_menu(&s),
        Entry::Submenu { enabled: false, .. }
    ));
}

#[test]
fn audio_only_media_keeps_statistics_and_disables_video_controls() {
    let mut s = state();
    s.profile = MediaProfile::for_kind(MediaKind::Audio);
    let entries = build(&s);
    assert!(matches!(&entries[2], Entry::Submenu { enabled: true, .. }));
    assert!(matches!(&entries[3], Entry::Submenu { enabled: true, .. }));
    assert!(matches!(
        items(&entries, 3).first(),
        Some(Entry::Item {
            action: Action::ShowStatistics,
            enabled: true,
            ..
        })
    ));
    assert!(matches!(
        items(&entries, 3).last(),
        Some(Entry::Item {
            action: Action::Screenshot,
            enabled: false,
            ..
        })
    ));
}

#[test]
fn profile_fields_gate_their_own_menu_entries() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    s.profile = MediaProfile {
        rotate: true,
        screenshot: true,
        ..MediaProfile::for_kind(MediaKind::Audio)
    };
    let entries = build(&s);
    let subtitles = items(&entries, 1);
    assert!(matches!(
        item_with(subtitles, Action::LoadSubtitles),
        Entry::Item { enabled: false, .. }
    ));
    let video = items(&entries, 3);
    assert!(matches!(
        submenu_with(video, strings::menu_aspect()),
        Entry::Submenu { enabled: false, .. }
    ));
    assert!(matches!(
        item_with(video, Action::ToggleFillScreen),
        Entry::Item { enabled: false, .. }
    ));
    assert!(matches!(
        submenu_with(video, strings::text(Key::MenuRotate)),
        Entry::Submenu { enabled: true, .. }
    ));
    assert!(matches!(
        submenu_with(video, strings::menu_360()),
        Entry::Submenu { enabled: false, .. }
    ));
    assert!(matches!(
        item_with(video, Action::Screenshot),
        Entry::Item { enabled: true, .. }
    ));
    assert!(matches!(
        &entries[6],
        Entry::Item {
            action: Action::TogglePip,
            enabled: false,
            ..
        }
    ));
}

#[test]
fn picture_in_picture_forces_always_on_top() {
    let mut s = state();
    s.pip = true;
    let entries = build(&s);
    assert!(matches!(
        &entries[5],
        Entry::Item {
            action: Action::ToggleTopmost,
            checked: true,
            enabled: false,
            ..
        }
    ));
    assert!(matches!(
        &entries[6],
        Entry::Item {
            action: Action::TogglePip,
            checked: true,
            ..
        }
    ));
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
    assert_eq!(label, &strings::menu_shortcut("Salotto", "OLED55C31LA"));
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

fn keep_style_entry(s: &MenuState) -> Option<Entry> {
    let entries = build(s);
    let Entry::Submenu { items, .. } =
        submenu_with(items(&entries, 1), strings::text(Key::SubtitleAppearance))
    else {
        panic!("subtitle appearance")
    };
    items
        .iter()
        .find(|e| {
            matches!(
                e,
                Entry::Item {
                    action: Action::ToggleKeepSubStyle,
                    ..
                }
            )
        })
        .cloned()
}

#[test]
fn subtitle_appearance_groups_style_controls_and_keeps_delay_at_the_top_level() {
    strings::set_language(strings::Lang::En);
    let mut s = state();
    s.subtitle_background = true;
    s.prefs.sub_delay = Some(0.1);
    let entries = build(&s);
    let subtitles = items(&entries, 1);
    let Entry::Submenu {
        items: appearance, ..
    } = submenu_with(subtitles, strings::text(Key::SubtitleAppearance))
    else {
        unreachable!()
    };
    submenu_with(appearance, strings::text(Key::SubtitleSize));
    assert!(matches!(
        item_with(appearance, Action::ToggleSubtitleBackground),
        Entry::Item { checked: true, .. }
    ));
    submenu_with(subtitles, "Delay: +100 ms\tG / H");
    assert!(!subtitles.iter().any(|entry| matches!(
        entry,
        Entry::Item {
            action: Action::ToggleSubtitleBackground,
            ..
        }
    )));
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
    let subtitles = items(&entries, 1);
    let second = submenu_with(subtitles, strings::text(Key::SecondSubtitle));
    let Entry::Submenu { items, .. } = second else {
        unreachable!()
    };
    assert!(matches!(
        item_with(items, Action::SecondarySubtitle(Some(2))),
        Entry::Item { checked: true, .. }
    ));
    assert!(matches!(
        item_with(items, Action::ShowOriginalSubtitle(2)),
        Entry::Item { checked: true, .. }
    ));
    assert!(!items.iter().any(|e| matches!(
        e,
        Entry::Item {
            action: Action::SecondarySubtitle(Some(1)),
            ..
        }
    )));
    assert!(
        items
            .iter()
            .filter(|e| matches!(e, Entry::Submenu { enabled: true, .. }))
            .count()
            == 2
    );
}

#[test]
fn sync_can_be_started_cancelled_and_undone_from_subtitles() {
    let mut s = state();
    let action_enabled = |s: &MenuState| {
        matches!(
            item_with(items(&build(s), 1), Action::SubtitleSync),
            Entry::Item { enabled: true, .. }
        )
    };
    assert!(!action_enabled(&s));
    s.subtitle_sync.enabled = true;
    assert!(action_enabled(&s));
    s.subtitle_sync.progress = Some(35);
    assert!(
        matches!(item_with(items(&build(&s), 1), Action::SubtitleSync),
        Entry::Item { label, enabled: true, .. } if label.contains("35"))
    );
    s.subtitle_sync.progress = None;
    s.subtitle_sync.undo = true;
    assert!(!items(&build(&s), 1).iter().any(|entry| matches!(
        entry,
        Entry::Item {
            action: Action::SubtitleSync,
            ..
        }
    )));
    assert!(matches!(
        item_with(items(&build(&s), 1), Action::UndoSubtitleSync),
        Entry::Item { enabled: true, .. }
    ));
}

#[test]
fn the_keep_style_entry_shows_only_for_ass_subtitles_and_follows_the_choice() {
    let mut s = state();
    assert_eq!(keep_style_entry(&s), None);
    s.sub_style = SubStyleMenu {
        shown: true,
        on: false,
        no_encoder: false,
    };
    let Some(Entry::Item {
        label,
        checked: false,
        radio: false,
        enabled: true,
        ..
    }) = keep_style_entry(&s)
    else {
        panic!("{:?}", keep_style_entry(&s))
    };
    assert_eq!(label, strings::text(Key::MenuKeepSubStyle));
    s.sub_style.on = true;
    assert!(matches!(
        keep_style_entry(&s),
        Some(Entry::Item {
            checked: true,
            enabled: true,
            ..
        })
    ));
    // No encoder: greyed, unchecked, with its own reason.
    s.sub_style.no_encoder = true;
    let Some(Entry::Item {
        label,
        checked: false,
        enabled: false,
        ..
    }) = keep_style_entry(&s)
    else {
        panic!("{:?}", keep_style_entry(&s))
    };
    assert_eq!(label, strings::text(Key::MenuKeepSubStyleNoEncoder));
}

#[test]
fn the_context_menu_has_the_cast_list_after_picture_in_picture() {
    let mut s = state();
    s.cast = cast_menu(&[(1, "TV", "")]);
    let entries = build(&s);
    assert!(matches!(
        &entries[6],
        Entry::Item {
            action: Action::TogglePip,
            ..
        }
    ));
    let Entry::Submenu {
        enabled: true,
        items,
        ..
    } = &entries[7]
    else {
        panic!("{:?}", entries[7])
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
fn speed_labels_and_mnemonics() {
    assert_eq!(strings::speed_label(1.0), strings::speed_normal());
    assert_eq!(strings::speed_label(0.75), "0,75\u{d7}");
    assert_eq!(strings::speed_label(1.5), "1,5\u{d7}");
    assert_eq!(strings::speed_label(2.0), "2\u{d7}");
    assert_eq!(menu_text("Rock & Roll"), "Rock && Roll");
    assert_eq!(Aspect::Cinema21x9.ratio(), Some(21.0 / 9.0));
    assert_eq!(Aspect::Auto.ratio(), None);
}

#[test]
fn the_sleep_submenu_checks_the_setting_and_the_action_and_shows_the_time_left() {
    use lanterna_core::media::sleep::{SleepAction, SleepSetting};
    let mut s = state();
    let menu = build(&s);
    let sleep = |menu: &[Entry]| match items(menu, 2).iter().find(|entry| {
        matches!(entry, Entry::Submenu { items, .. } if items.iter().any(|e|
            matches!(e, Entry::Item { action: Action::SleepSetting(_), .. })))
    }) {
        Some(Entry::Submenu { label, items, .. }) => (label.clone(), items.clone()),
        other => panic!("sleep submenu expected: {other:?}"),
    };
    let (label, entries) = sleep(&menu);
    assert!(label.ends_with("\tT"), "{label}");
    assert!(matches!(
        item_with(&entries, Action::SleepSetting(SleepSetting::Off)),
        Entry::Item { checked: true, .. }
    ));
    assert!(matches!(
        item_with(&entries, Action::SleepAction(SleepAction::Pause)),
        Entry::Item { checked: true, .. }
    ));
    s.sleep.setting = SleepSetting::Minutes(30);
    s.sleep.minutes_left = Some(12);
    s.sleep.action = SleepAction::Shutdown;
    let (label, entries) = sleep(&build(&s));
    assert!(label.contains("12"), "{label}");
    assert!(matches!(
        item_with(&entries, Action::SleepSetting(SleepSetting::Minutes(30))),
        Entry::Item { checked: true, .. }
    ));
    assert!(matches!(
        item_with(&entries, Action::SleepAction(SleepAction::Shutdown)),
        Entry::Item { checked: true, .. }
    ));
}

#[test]
fn phone_remote_is_checked_while_active_and_disabled_in_pip() {
    let mut s = state();
    s.remote_on = true;
    for pip in [false, true] {
        s.pip = pip;
        assert!(
            matches!(item_with(items(&build(&s), 2), Action::PhoneRemote),
            Entry::Item { checked: true, enabled, .. } if *enabled != pip)
        );
    }
}

#[test]
fn the_intro_submenu_marks_the_end_only_after_a_start_and_forgets_only_a_mark() {
    let mut s = state();
    let intro = |menu: &[Entry]| {
        items(menu, 2)
            .iter()
            .find_map(|e| match e {
                Entry::Submenu { items, .. }
                    if items.iter().any(
                        |i| matches!(i, Entry::Item { action, .. } if *action == Action::MarkIntroStart),
                    ) =>
                {
                    Some(items.clone())
                }
                _ => None,
            })
            .expect("intro submenu")
    };
    let enabled = |entries: &[Entry], action: Action| {
        matches!(
            item_with(entries, action),
            Entry::Item { enabled: true, .. }
        )
    };
    let entries = intro(&build(&s));
    assert!(!enabled(&entries, Action::MarkIntroStart));
    s.intro.can_mark = true;
    let entries = intro(&build(&s));
    assert!(enabled(&entries, Action::MarkIntroStart));
    assert!(!enabled(&entries, Action::MarkIntroEnd));
    assert!(!enabled(&entries, Action::ClearIntro));
    s.intro.start_at = Some(65.0);
    s.intro.has_mark = true;
    let entries = intro(&build(&s));
    assert!(enabled(&entries, Action::MarkIntroEnd));
    assert!(enabled(&entries, Action::ClearIntro));
    assert!(matches!(
        item_with(&entries, Action::MarkIntroEnd),
        Entry::Item { label, .. } if label.contains("01:05")
    ));
}

#[test]
fn chapters_menu_checks_the_current_chapter_and_binds_load() {
    strings::set_language(strings::Lang::En);
    let load = std::time::Instant::now();
    let chapters = vec![
        (0, "Opening".to_string(), 0.0),
        (1, String::new(), 90.0),
        (2, "00:13:19.000".to_string(), 799.0),
        (3, "Capitolo 4".to_string(), 900.0),
    ];
    let chapter_state = MenuState {
        loaded_at: Some(load),
        chapters,
        chapter_current: Some(1),
        ..MenuState::default()
    };
    let entries = chapter_entries(&chapter_state, true);
    assert_eq!(entries.len(), 4);
    assert!(matches!(
        &entries[0],
        Entry::Item {
            action: Action::Chapter { load: l, index: 0 },
            checked: false,
            radio: true,
            label,
            ..
        } if *l == load && label == "Chapter 1: Opening\t00:00"
    ));
    assert!(matches!(
        &entries[1],
        Entry::Item {
            action: Action::Chapter { load: l, index: 1 },
            checked: true,
            radio: true,
            label,
            ..
        } if *l == load && label == "Chapter 2\t01:30"
    ));
    assert!(matches!(
        &entries[2],
        Entry::Item {
            action: Action::Chapter { load: l, index: 2 },
            checked: false,
            radio: true,
            label,
            ..
        } if *l == load && label == "Chapter 3\t13:19"
    ));
    assert!(matches!(
        &entries[3],
        Entry::Item {
            action: Action::Chapter { load: l, index: 3 },
            checked: false,
            radio: true,
            label,
            ..
        } if *l == load && label == "Chapter 4\t15:00"
    ));

    let mut s = state();
    s.loaded_at = Some(load);
    s.chapters = chapter_state.chapters;
    s.chapter_current = Some(0);
    let menu = build(&s);
    let playback = items(&menu, 2);
    let chap = submenu_with(playback, strings::text(Key::AccChapters));
    assert_eq!(checked_labels(chap).len(), 1);
}

#[test]
fn bar_menu_anchor_sits_above_the_whole_bar() {
    let bar = crate::platform::util::Rect::new(160.0, 624.0, 960.0, 80.0);
    let gear = crate::platform::util::Rect::new(826.0, 32.0, 40.0, 40.0);
    let (ax, ay, excl) = super::super::menu_ui::bar_menu_anchor_rect(bar, gear, 1.0, true);
    assert_eq!(ax, 160 + 826 + 40);
    assert_eq!(ay, 624);
    assert_eq!(excl, bar);

    let chapter = crate::platform::util::Rect::new(260.0, 36.0, 120.0, 32.0);
    let (cx, cy, cexcl) = super::super::menu_ui::bar_menu_anchor_rect(bar, chapter, 1.5, false);
    assert_eq!(cx, (160.0 + 260.0 * 1.5) as i32);
    assert_eq!(cy, 624);
    assert_eq!(cexcl, bar);
}

#[test]
fn image_menu_has_navigation_slideshow_zoom_rotate_360_screenshot_and_disables_sound_subtitles_speed()
 {
    strings::set_language(strings::Lang::En);
    let mut s = MenuState {
        has_media: true,
        profile: MediaProfile::for_kind(MediaKind::Image),
        playlist_count: 3,
        has_previous: true,
        has_next: true,
        slideshow: true,
        image_view: Some(lanterna_core::ImageViewState {
            scale: 0.5,
            fit: true,
            pannable: false,
        }),
        ..MenuState::default()
    };
    let menu = build(&s);

    // Audio and Subtitles submenus are disabled; Cast and PiP disabled.
    assert!(matches!(&menu[0], Entry::Submenu { enabled: false, .. }));
    assert!(matches!(&menu[1], Entry::Submenu { enabled: false, .. }));
    let subs = items(&menu, 1);
    assert!(matches!(
        item_with(subs, Action::LoadSubtitles),
        Entry::Item { enabled: false, .. }
    ));
    assert!(matches!(
        item_with(&menu, Action::TogglePip),
        Entry::Item { enabled: false, .. }
    ));
    assert!(matches!(
        submenu_with(&menu, strings::text(Key::MenuCast)),
        Entry::Submenu { enabled: false, .. }
    ));

    // Playback submenu has Previous, Next, Slideshow (checked) with image-scope shortcuts, Speed disabled.
    let playback = items(&menu, 2);
    assert!(matches!(
        item_with(playback, Action::PreviousFile),
        Entry::Item { enabled: true, label, .. } if label == "Previous file\t\u{2190}"
    ));
    assert!(matches!(
        item_with(playback, Action::NextFile),
        Entry::Item { enabled: true, label, .. } if label == "Next file\t\u{2192}"
    ));
    assert!(matches!(
        item_with(playback, Action::ToggleSlideshow),
        Entry::Item { enabled: true, checked: true, label, .. } if label == "Slideshow\tSpace"
    ));
    assert!(matches!(
        submenu_with(playback, strings::menu_speed()),
        Entry::Submenu { enabled: false, .. }
    ));

    // Video submenu has Zoom (Fit checked, Actual size, Zoom in, Zoom out), Rotate (R), 360, Screenshot.
    let video = items(&menu, 3);
    let Entry::Submenu {
        enabled: zoom_en,
        items: zoom_items,
        ..
    } = submenu_with(video, strings::text(Key::MenuZoom))
    else {
        unreachable!()
    };
    assert!(*zoom_en);
    assert!(matches!(
        item_with(zoom_items, Action::ImageFit),
        Entry::Item { enabled: true, checked: true, label, .. } if label == "Fit\tCtrl+0"
    ));
    assert!(matches!(
        item_with(zoom_items, Action::ImageActualSize),
        Entry::Item { enabled: true, checked: false, label, .. } if label == "Actual size\tZ"
    ));
    assert!(matches!(
        item_with(zoom_items, Action::ImageZoomIn),
        Entry::Item { enabled: true, label, .. } if label == "Zoom in\tCtrl++"
    ));
    assert!(matches!(
        item_with(zoom_items, Action::ImageZoomOut),
        Entry::Item { enabled: true, label, .. } if label == "Zoom out\tCtrl+-"
    ));
    assert!(matches!(
        submenu_with(video, "Rotate\tR"),
        Entry::Submenu { enabled: true, .. }
    ));
    assert!(matches!(
        submenu_with(video, strings::menu_360()),
        Entry::Submenu { enabled: true, .. }
    ));
    assert!(matches!(
        item_with(video, Action::Screenshot),
        Entry::Item { enabled: true, .. }
    ));

    // With 360 active on an image: Zoom and Rotate are disabled, and it keeps the keys of a picture
    // (Previous/Next on the arrows, Information on I).
    s.is_360 = true;
    let menu360 = build(&s);
    let playback360 = items(&menu360, 2);
    assert!(matches!(
        item_with(playback360, Action::PreviousFile),
        Entry::Item { label, .. } if label == "Previous file\t\u{2190}"
    ));
    let video360 = items(&menu360, 3);
    assert!(matches!(
        item_with(video360, Action::ShowImageInfo),
        Entry::Item { enabled: true, label, .. } if label == "Information\tI"
    ));
    assert!(matches!(
        submenu_with(video360, strings::text(Key::MenuZoom)),
        Entry::Submenu { enabled: false, .. }
    ));
    assert!(matches!(
        submenu_with(video360, strings::text(Key::MenuRotate)),
        Entry::Submenu { enabled: false, .. }
    ));
}

#[test]
fn picture_information_entry_is_offered_for_a_picture_and_not_for_a_video() {
    strings::set_language(strings::Lang::En);
    let mut s = MenuState {
        has_media: true,
        profile: MediaProfile::for_kind(MediaKind::Image),
        ..MenuState::default()
    };
    let menu = build(&s);
    assert!(matches!(
        item_with(items(&menu, 3), Action::ShowImageInfo),
        Entry::Item { enabled: true, checked: false, label, .. } if label == "Information\tI"
    ));
    // It sits right after Zoom, with the other picture entries.
    let video = items(&menu, 3);
    let at = |pred: &dyn Fn(&Entry) -> bool| video.iter().position(pred).unwrap();
    let zoom =
        at(&|e| matches!(e, Entry::Submenu { label, .. } if label == strings::text(Key::MenuZoom)));
    let info = at(&|e| {
        matches!(
            e,
            Entry::Item {
                action: Action::ShowImageInfo,
                ..
            }
        )
    });
    assert_eq!(info, zoom + 1);

    s.profile = MediaProfile::for_kind(MediaKind::Video);
    let menu = build(&s);
    assert!(!items(&menu, 3).iter().any(|e| matches!(
        e,
        Entry::Item {
            action: Action::ShowImageInfo,
            ..
        }
    )));
}

#[test]
fn the_motion_entry_follows_slideshow_only_for_a_picture_with_a_clip() {
    let image = |can_motion: bool, motion: bool| MenuState {
        has_media: true,
        profile: MediaProfile::for_kind(MediaKind::Image),
        can_motion,
        motion,
        ..MenuState::default()
    };
    let items = |s: &MenuState| -> Vec<Action> {
        build(s)
            .into_iter()
            .flat_map(|e| match e {
                Entry::Submenu { items, .. } => items,
                other => vec![other],
            })
            .filter_map(|e| match e {
                Entry::Item { action, .. } => Some(action),
                _ => None,
            })
            .collect()
    };
    assert!(!items(&image(false, false)).contains(&Action::ToggleMotion));
    let with = items(&image(true, false));
    let at = |a: Action| with.iter().position(|x| *x == a).unwrap();
    assert_eq!(at(Action::ToggleMotion), at(Action::ToggleSlideshow) + 1);
}

fn model_state() -> MenuState {
    MenuState {
        has_media: true,
        has_previous: true,
        has_next: true,
        profile: MediaProfile::for_kind(MediaKind::Model),
        ..MenuState::default()
    }
}

fn flat_actions(entries: Vec<Entry>) -> Vec<Action> {
    entries
        .into_iter()
        .flat_map(|e| match e {
            Entry::Submenu { items, .. } => items,
            other => vec![other],
        })
        .filter_map(|e| match e {
            Entry::Item { action, .. } => Some(action),
            _ => None,
        })
        .collect()
}

#[test]
fn the_menu_of_a_model_has_the_files_and_the_view_and_nothing_of_sound_or_video() {
    let actions = flat_actions(build(&model_state()));
    for wanted in [
        Action::PreviousFile,
        Action::NextFile,
        Action::OpenPlaylist,
        Action::ModelReset,
        Action::ToggleTurntable,
        Action::ToggleWireframe,
        Action::ShowImageInfo,
        Action::OpenFile,
        Action::OpenSettings,
    ] {
        assert!(actions.contains(&wanted), "{wanted:?} missing");
    }
    for unwanted in [
        Action::Screenshot,
        Action::ToggleFillScreen,
        Action::TogglePip,
        Action::RepeatAb,
        Action::ShowStatistics,
        Action::ToggleSlideshow,
        Action::PhoneRemote,
    ] {
        assert!(!actions.contains(&unwanted), "{unwanted:?} present");
    }
    assert!(!actions.iter().any(|a| matches!(
        a,
        Action::Audio(_) | Action::Subtitle(_) | Action::Aspect(_)
    )));
    // No submenu of sound, subtitles, speed, repeat, TV or video either.
    let labels: Vec<String> = build(&model_state())
        .into_iter()
        .filter_map(|e| match e {
            Entry::Submenu { label, .. } => Some(label),
            _ => None,
        })
        .collect();
    for gone in [Key::MenuCast, Key::MenuVideo] {
        assert!(!labels.iter().any(|l| l == strings::text(gone)), "{gone:?}");
    }
    assert!(labels.iter().any(|l| l == strings::text(Key::ModelFiles)));
}

#[test]
fn the_view_entries_of_a_model_are_checked_when_on() {
    let on = MenuState {
        model_wireframe: true,
        model_turntable: true,
        ..model_state()
    };
    let checked = |s: &MenuState| -> Vec<Action> {
        build(s)
            .into_iter()
            .flat_map(|e| match e {
                Entry::Submenu { items, .. } => items,
                other => vec![other],
            })
            .filter_map(|e| match e {
                Entry::Item {
                    action,
                    checked: true,
                    ..
                } => Some(action),
                _ => None,
            })
            .collect()
    };
    let got = checked(&on);
    assert!(got.contains(&Action::ToggleWireframe));
    assert!(got.contains(&Action::ToggleTurntable));
    let off = checked(&model_state());
    assert!(!off.contains(&Action::ToggleWireframe));
    assert!(!off.contains(&Action::ToggleTurntable));
}
