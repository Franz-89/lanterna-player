//! The sleep timer, intro marks and the playback menu.

use super::*;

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
    for setting in lanterna_core::media::sleep::LADDER {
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
