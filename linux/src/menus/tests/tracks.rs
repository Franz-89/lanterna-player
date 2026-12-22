//! Delays, subtitles, sync and output devices.

use super::*;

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
