//! The video, picture and slideshow entries.

use super::*;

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
    // Sound has no picture, but Statistics lives in this submenu and stays reachable.
    assert!(matches!(&audio[3], Entry::Submenu { enabled: true, .. }));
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
fn the_motion_entry_follows_the_slideshow_only_for_a_picture_with_a_clip() {
    i18n::set_language(i18n::Lang::En);
    let mut s = picture_state();
    assert!(entry_for(&build(&s), &Action::ToggleMotion).is_none());
    s.can_motion = true;
    let e = build(&s);
    let playback = items(&e[2]);
    let actions: Vec<&Action> = playback
        .iter()
        .filter_map(|e| match e {
            Entry::Item { action, .. } => Some(action),
            _ => None,
        })
        .collect();
    assert_eq!(
        actions[..4],
        [
            &Action::PreviousFile,
            &Action::NextFile,
            &Action::ToggleSlideshow,
            &Action::ToggleMotion
        ]
    );
    assert!(matches!(&playback[4], Entry::Separator));
    // It says what it does now, with the key of the picture scope, and carries no check.
    assert!(matches!(
        &playback[3],
        Entry::Item { label, enabled: true, checked: false, radio: false, .. }
            if label.starts_with(i18n::text(Key::MotionPlay)) && label.contains("(L)")
    ));
    s.motion = true;
    assert!(matches!(
        entry_for(&build(&s), &Action::ToggleMotion),
        Some(Entry::Item { label, checked: false, .. })
            if label.starts_with(i18n::text(Key::MotionStop)) && label.contains("(L)")
    ));
    // Not offered (a sphere, no file): not listed. A video never has it.
    s.can_motion = false;
    assert!(entry_for(&build(&s), &Action::ToggleMotion).is_none());
    let video = MenuState {
        can_motion: true,
        ..state()
    };
    assert!(entry_for(&build(&video), &Action::ToggleMotion).is_none());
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
    // R resets the view there, so Rotate is off and shows no key.
    let rotate = items(&e[3])
        .iter()
        .find(|e| matches!(e, Entry::Submenu { label, .. } if label.starts_with(i18n::text(Key::MenuRotate))))
        .unwrap();
    assert!(
        matches!(rotate, Entry::Submenu { label, enabled: false, .. } if label == i18n::text(Key::MenuRotate))
    );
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

#[test]
fn the_picture_information_entry_follows_zoom_is_never_checked_and_is_absent_for_a_video() {
    i18n::set_language(i18n::Lang::En);
    let mut s = picture_state();
    let e = build(&s);
    let video = items(&e[3]);
    let zoom = video
        .iter()
        .position(
            |e| matches!(e, Entry::Submenu { label, .. } if label == i18n::text(Key::MenuZoom)),
        )
        .unwrap();
    assert!(matches!(
        &video[zoom + 1],
        Entry::Item { action: Action::ShowImageInfo, label, enabled: true, checked: false, radio: false, .. }
            if label.starts_with(i18n::text(Key::ImageInfo)) && label.contains("(I)")
    ));
    // Picture-in-Picture has no room for a panel.
    s.pip = true;
    assert!(!enabled(&build(&s), &Action::ShowImageInfo));
    // A picture shown as 360 keeps the keys of a picture.
    s.pip = false;
    s.is_360 = true;
    assert!(matches!(
        entry_for(&build(&s), &Action::ShowImageInfo),
        Some(Entry::Item { label, enabled: true, .. }) if label.contains("(I)")
    ));
    assert!(entry_for(&build(&state()), &Action::ShowImageInfo).is_none());
}

fn model_state() -> MenuState {
    MenuState {
        profile: MediaProfile::for_kind(MediaKind::Model),
        has_previous: true,
        has_next: true,
        playlist_count: 3,
        model: Some(ModelViewState {
            wireframe: true,
            auto_rotate: false,
        }),
        ..state()
    }
}

#[test]
fn a_model_menu_leads_the_playback_submenu_with_the_folder_and_the_model_group() {
    i18n::set_language(i18n::Lang::En);
    let e = build(&model_state());
    let playback = items(&e[2]);
    let actions: Vec<&Action> = playback
        .iter()
        .filter_map(|e| match e {
            Entry::Item { action, .. } => Some(action),
            _ => None,
        })
        .collect();
    assert_eq!(
        actions[..5],
        [
            &Action::PreviousFile,
            &Action::NextFile,
            &Action::ModelResetView,
            &Action::ToggleModelAutoRotate,
            &Action::ToggleModelWireframe,
        ]
    );
    assert!(matches!(&playback[2], Entry::Separator));
    assert!(matches!(
        &playback[6],
        Entry::Item {
            action: Action::ShowImageInfo,
            ..
        }
    ));
    assert!(matches!(&playback[7], Entry::Separator));
    // The keys of the model scope.
    assert!(matches!(
        &playback[0],
        Entry::Item { label, .. } if label.contains('\u{2190}')
    ));
    assert!(matches!(
        &playback[3],
        Entry::Item { label, .. } if label.contains("Ctrl+0")
    ));
    assert!(matches!(
        &playback[4],
        Entry::Item { label, .. } if label.contains("Space")
    ));
    assert!(matches!(
        &playback[5],
        Entry::Item { label, .. } if label.starts_with("Wireframe")
    ));
}

#[test]
fn the_model_menu_has_the_information_entry_with_its_key_and_off_in_picture_in_picture() {
    i18n::set_language(i18n::Lang::En);
    let mut s = model_state();
    assert!(matches!(
        entry_for(&build(&s), &Action::ShowImageInfo),
        Some(Entry::Item { label, enabled: true, checked: false, .. })
            if label.starts_with(i18n::text(Key::ImageInfo)) && label.contains("(I)")
    ));
    s.pip = true;
    assert!(!enabled(&build(&s), &Action::ShowImageInfo));
}

#[test]
fn the_model_switches_show_what_is_on_and_follow_the_open_model() {
    i18n::set_language(i18n::Lang::En);
    let e = build(&model_state());
    assert!(matches!(
        entry_for(&e, &Action::ToggleModelWireframe),
        Some(Entry::Item {
            checked: true,
            enabled: true,
            ..
        })
    ));
    assert!(matches!(
        entry_for(&e, &Action::ToggleModelAutoRotate),
        Some(Entry::Item {
            checked: false,
            enabled: true,
            ..
        })
    ));
    assert!(enabled(&e, &Action::ModelResetView));
    // Nothing open: the group is there and off.
    let none = build(&MenuState {
        model: None,
        ..model_state()
    });
    for action in [
        Action::ModelResetView,
        Action::ToggleModelAutoRotate,
        Action::ToggleModelWireframe,
    ] {
        assert!(!enabled(&none, &action), "{action:?}");
    }
}

#[test]
fn a_model_menu_has_no_entry_for_what_a_model_does_not_have() {
    i18n::set_language(i18n::Lang::En);
    let e = build(&model_state());
    let playback = items(&e[2]);
    assert!(!submenu_enabled(&e, i18n::menu_audio()));
    assert!(!submenu_enabled(&e, i18n::menu_subtitles()));
    assert!(!submenu_enabled(playback, i18n::menu_speed()));
    assert!(!submenu_enabled(playback, i18n::menu_repeat()));
    assert!(!enabled(&e, &Action::RepeatAb));
    assert!(!enabled(&e, &Action::ShowStatistics));
    assert!(!enabled(&e, &Action::Screenshot));
    assert!(!enabled(&e, &Action::TogglePip));
    assert!(!enabled(&e, &Action::LoadSubtitles));
    // The folder and the playlist stay.
    assert!(enabled(&e, &Action::PreviousFile));
    assert!(enabled(&e, &Action::OpenPlaylist));
}
