use super::*;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lanterna-clean-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cleaned(dir: &Path) -> bool {
    lc::Settings::load(dir)
        .map(|s| s.credentials_cleaned)
        .unwrap_or(false)
}

#[test]
fn the_real_cleanup_is_remembered_and_runs_only_once() {
    let dir = scratch("once");
    let real = speech::keychain::LEGACY_SERVICE;
    assert_eq!(clean_saved_keys_with(&dir, real, |_| Ok(3)), 3);
    assert!(cleaned(&dir));
    assert_eq!(
        clean_saved_keys_with(&dir, real, |_| panic!("must not run twice")),
        0
    );
}

#[test]
fn a_failed_cleanup_is_not_remembered_so_it_runs_again() {
    let dir = scratch("failed");
    let real = speech::keychain::LEGACY_SERVICE;
    assert_eq!(
        clean_saved_keys_with(&dir, real, |_| Err("locked".into())),
        0
    );
    assert!(!cleaned(&dir));
    assert_eq!(clean_saved_keys_with(&dir, real, |_| Ok(1)), 1);
    assert!(cleaned(&dir));
}

#[test]
fn a_test_prefix_never_marks_the_real_cleanup_as_done() {
    let dir = scratch("test-prefix");
    assert_eq!(clean_saved_keys_with(&dir, "Lanterna/test", |_| Ok(2)), 2);
    assert!(!cleaned(&dir));
}

#[test]
fn an_empty_prefix_touches_nothing() {
    let dir = scratch("empty");
    assert_eq!(
        clean_saved_keys_with(&dir, "", |_| panic!("must not run")),
        0
    );
    assert!(!cleaned(&dir));
}

#[test]
fn track_cycling_and_language_choices_reach_the_core_rules() {
    assert_eq!(next_track_id(vec![1, 2, 3], Some(3), true), None);
    assert_eq!(next_track_id(vec![1, 2, 3], Some(3), false), Some(1));
    assert_eq!(next_track_id(vec![4, 5], Some(99), false), Some(4));
    assert_eq!(preferred_languages().len(), 10);
    let sv = preferred_language_options(Some("sv".into()));
    assert_eq!(
        (sv.selected, sv.codes[0].as_str(), sv.codes.len()),
        (0, "sv", 11)
    );
    assert_eq!(preferred_language_options(None).selected, 10);
    assert_eq!(
        apply_preferred_language(vec!["it".into(), "en".into()], 1),
        vec!["en", "it"]
    );
}

#[test]
fn screenshot_names_follow_the_rule_of_the_core() {
    assert_eq!(
        screenshot_file_name(
            "a/b:c".into(),
            "Lanterna".into(),
            "2026-01-02 03-04-05".into()
        ),
        "a_b_c 2026-01-02 03-04-05.png"
    );
    assert_eq!(
        screenshot_file_name("  ".into(), "Lanterna".into(), "t".into()),
        "Lanterna t.png"
    );
    let hidden = screenshot_file_name(".hidden".into(), "Lanterna".into(), "t".into());
    assert_eq!(hidden, "hidden t.png");
    let long = screenshot_file_name("x".repeat(500), "Lanterna".into(), "t".into());
    assert!(long.len() <= 255);
}

#[test]
fn a_second_screenshot_of_the_same_second_gets_a_counter() {
    let dir = std::env::temp_dir().join(format!("lanterna-shot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |t: &str| {
        screenshot_file_path(
            dir.to_string_lossy().into_owned(),
            t.into(),
            "Lanterna".into(),
            "2026-01-02 03-04-05".into(),
        )
    };
    let first = path("Film");
    let second = path("Film");
    assert!(first.ends_with("Film 2026-01-02 03-04-05.png"));
    assert!(second.ends_with("Film 2026-01-02 03-04-05 (2).png"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_bridged_rules_follow_core() {
    assert_eq!(repeat_next(Repeat::Folder), Repeat::Off);
    assert!(can_step_in_folder(2, 3, true, Repeat::Folder));
    assert!(!can_step_in_folder(2, 3, true, Repeat::Off));
    let entry = RecentEntry {
        path: "/v/a.mkv".into(),
        position: 94.99999999,
        duration: 100.0,
        opened_at: 1,
    };
    assert!(
        recent_is_finished(entry.clone(), 0.0),
        "the fraction is compared in single precision, like the Rust apps"
    );
    assert_eq!(recent_continue_position(entry.clone(), 0.0), None);
    assert!(recent_continue_entries(vec![entry], 0.0).is_empty());
    assert_eq!(
        prepare_open_files(vec![
            "/v/b.mp4".into(),
            "/v/notes.txt".into(),
            "/v/a.mkv".into()
        ]),
        OpenSelection::Playlist {
            paths: vec!["/v/b.mp4".into(), "/v/a.mkv".into()]
        }
    );
    assert_eq!(
        prepare_open_files(vec!["/v/notes.txt".into()]),
        OpenSelection::Single {
            path: "/v/notes.txt".into()
        }
    );
}

#[cfg(unix)]
#[test]
fn settings_that_cannot_be_written_load_as_defaults() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
    // A user that can write anyway (root) cannot show the failure: nothing to check then.
    let writable = std::fs::write(dir.path().join("probe"), b"").is_ok();
    let loaded = load_settings(
        dir.path().to_string_lossy().into_owned(),
        Some("it-IT".into()),
    );
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    if !writable {
        let settings = loaded.expect("a read-only settings folder must not stop the app");
        assert_eq!(
            settings.audio_languages.first().map(String::as_str),
            Some("it")
        );
    }
}

#[test]
fn the_subtitle_picker_offers_the_core_list() {
    let list = subtitle_extensions();
    assert!(list.iter().any(|e| e == "smi"));
    assert_eq!(list.len(), lc::media::formats::SUBTITLE_EXTENSIONS.len());
}

#[test]
fn an_lrv_preview_offers_its_complete_original_only() {
    let dir = scratch("lrv-offer");
    let preview = dir.join("LRV_20220625_140410_11_008.lrv");
    let primary = dir.join("VID_20220625_140410_00_008.insv");
    let twin = dir.join("VID_20220625_140410_10_008.insv");
    let text = |p: &std::path::Path| p.to_string_lossy().into_owned();
    std::fs::write(&preview, []).unwrap();
    // The name alone makes the preview a candidate; the disk decides whether there is an offer.
    assert_eq!(insta360_preview_entry(vec![text(&preview)]), Some(0));
    assert_eq!(insta360_full_resolution_offer(vec![text(&preview)]), None);
    std::fs::write(&primary, []).unwrap();
    assert_eq!(insta360_full_resolution_offer(vec![text(&preview)]), None);
    std::fs::write(&twin, []).unwrap();
    assert_eq!(
        insta360_full_resolution_offer(vec![text(&preview)]),
        Some(FullResolutionOffer {
            index: 0,
            path: text(&primary)
        })
    );
    assert_eq!(insta360_preview_entry(vec![text(&primary)]), None);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_open_is_checked_by_the_core_rules() {
    let dir = scratch("check-open");
    let file = dir.join("a.mkv");
    std::fs::write(&file, []).unwrap();
    assert!(check_open(file.to_string_lossy().into_owned()).is_ok());
    assert!(matches!(
        check_open(dir.to_string_lossy().into_owned()),
        Err(LanternaError::OpenRefused { .. })
    ));
    assert!(check_open_files(vec![file.to_string_lossy().into_owned()]).is_ok());
    assert!(check_open_files(vec![]).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_offered_choices_are_the_cores() {
    assert_eq!(offered_speeds(), lc::media::commands::SPEEDS.to_vec());
    assert_eq!(offered_rotations(), vec![0, 90, 180, 270]);
}

#[test]
fn media_profiles_and_command_capabilities_follow_core() {
    let video = media_profile(MediaKind::Video, 0.0, None);
    let audio = media_profile(MediaKind::Audio, 0.0, None);
    let still = media_profile(MediaKind::Image, 0.0, None);
    let anim = media_profile(
        MediaKind::Image,
        12.0,
        Some(ImageDetails {
            format: Some(ImageFormat::Gif),
            animated: true,
            frame_count: Some(10),
            loop_count: Some(0),
            converted: false,
            motion: false,
            hdr: false,
        }),
    );
    assert_eq!(default_media_profile(), video);
    assert!(video.subtitles && video.view360 && video.speech && video.series && video.auto_hide);
    assert!(
        video.play_pause && video.timeline && video.volume && !video.zoom_pan && !video.slideshow
    );
    assert!(
        !audio.subtitles && !audio.view360 && !audio.speech && !audio.series && !audio.auto_hide
    );
    assert!(
        audio.play_pause && audio.timeline && audio.volume && !audio.zoom_pan && !audio.slideshow
    );
    assert!(
        still.rotate
            && still.view360
            && still.screenshot
            && still.auto_hide
            && still.zoom_pan
            && still.slideshow
    );
    assert!(!still.play_pause && !still.timeline && !still.volume && !still.speed);
    assert!(anim.play_pause && anim.click_to_pause && anim.frame_step && anim.timeline);

    let ctx = CommandContext {
        has_media: true,
        profile: video,
        is_360: false,
        loading: false,
        pip: false,
        playlist_count: 3,
    };
    let caps = command_capabilities(ctx);
    assert!(caps.subtitles && caps.aspect && caps.view360 && caps.pip && caps.screenshot);
    assert!(caps.fill_screen && caps.rotate && caps.shuffle && caps.playlist);

    let audio_caps = command_capabilities(CommandContext {
        profile: audio,
        ..ctx
    });
    assert!(!audio_caps.subtitles && !audio_caps.aspect && !audio_caps.view360);
    assert!(
        !audio_caps.pip && !audio_caps.screenshot && !audio_caps.fill_screen && !audio_caps.rotate
    );
    assert!(audio_caps.shuffle && audio_caps.playlist);

    let sphere_caps = command_capabilities(CommandContext {
        is_360: true,
        ..ctx
    });
    assert!(
        sphere_caps.view360
            && sphere_caps.aspect
            && !sphere_caps.fill_screen
            && !sphere_caps.rotate
    );

    let pip_caps = command_capabilities(CommandContext { pip: true, ..ctx });
    assert!(!pip_caps.playlist && pip_caps.shuffle);
}

#[test]
fn key_scope_and_keep_awake_follow_core() {
    let video = media_profile(MediaKind::Video, 0.0, None);
    let still = media_profile(MediaKind::Image, 0.0, None);
    // A picture is in the Image scope whether or not it is shown as a 360 view: the view is not an input.
    assert_eq!(key_scope_for_state(true, still), KeyScope::Image);
    assert_eq!(key_scope_for_state(false, still), KeyScope::Timed);
    assert_eq!(key_scope_for_state(true, video), KeyScope::Timed);

    assert!(key_scope_matches(KeyScope::Any, KeyScope::Image));
    assert!(key_scope_matches(KeyScope::Image, KeyScope::Image));
    assert!(!key_scope_matches(KeyScope::Image, KeyScope::Timed));
    assert!(key_scope_overlaps(KeyScope::Any, KeyScope::Timed));
    assert!(!key_scope_overlaps(KeyScope::Timed, KeyScope::Image));

    // A still lets the Mac sleep unless a slideshow runs; a video keeps the display on while it plays.
    assert_eq!(keep_awake(true, still, false, false, false), None);
    assert_eq!(
        keep_awake(true, still, false, false, true),
        Some(KeepAwake::Display)
    );
    assert_eq!(
        keep_awake(true, video, false, false, false),
        Some(KeepAwake::Display)
    );
    assert_eq!(keep_awake(true, video, true, false, false), None);
    assert_eq!(keep_awake(false, video, false, false, false), None);
    let audio = media_profile(MediaKind::Audio, 0.0, None);
    assert_eq!(
        keep_awake(true, audio, false, false, false),
        Some(KeepAwake::System)
    );
}

#[test]
fn motion_crosses_the_bridge_in_the_image_details_and_the_playback_state() {
    let details = ImageDetails {
        format: None,
        animated: false,
        frame_count: None,
        loop_count: None,
        converted: false,
        motion: true,
        hdr: true,
    };
    let core: lc::ImageDetails = details.clone().into();
    assert!(core.motion && core.hdr);
    assert_eq!(ImageDetails::from(core), details);
    let state = lc::PlaybackState {
        motion: true,
        ..lc::PlaybackState::default()
    };
    assert!(PlaybackState::from(state).motion);
}

#[test]
fn the_hdr_screen_crosses_the_bridge_unrounded() {
    let screen = HdrScreen {
        white_nits: 203.0,
        peak_nits: 1049.0,
    };
    let core: lc::HdrScreen = screen.into();
    assert_eq!((core.white_nits, core.peak_nits), (203.0, 1049.0));
}

#[test]
fn media_profile_kind_fields_round_trip_through_the_mirror() {
    for kind in media_kinds() {
        let profile = media_profile(kind, 0.0, None);
        let core = lc::MediaProfile::for_kind(kind.into());
        assert_eq!(lc::MediaProfile::from(profile), core);
        assert_eq!(MediaProfile::from(core), profile);
    }
    let audio = media_profile(MediaKind::Audio, 0.0, None);
    assert_eq!(audio.layout, WindowLayout::Compact);
    assert_eq!(audio.bar, BarSet::Compact);
    assert_eq!(audio.artwork, Artwork::Cover);
    assert_eq!(audio.session, SessionKind::Music);
    assert_eq!(audio.resume, ResumePolicy::LongOnly);
    assert!(!audio.gear && !audio.full_screen && !audio.display_awake);
    let still = media_profile(MediaKind::Image, 0.0, None);
    assert_eq!(still.keys, KeyScope::Image);
    assert_eq!(still.resume, ResumePolicy::Never);
    assert!(!still.history && still.image_pipeline && still.picture);
    assert!(audio.sleep_timer && audio.intro_menu && !still.sleep_timer && !still.intro_menu);
}

#[test]
fn bar_set_shown_follows_core() {
    assert_eq!(bar_set_shown(BarSet::Compact, true), BarSet::Compact);
    assert_eq!(bar_set_shown(BarSet::Compact, false), BarSet::Timeline);
    assert_eq!(bar_set_shown(BarSet::Picture, false), BarSet::Picture);
}

#[test]
fn open_dialog_formats_and_grouping_follow_core() {
    assert_eq!(
        media_kinds(),
        [
            MediaKind::Video,
            MediaKind::Audio,
            MediaKind::Image,
            MediaKind::Model
        ]
    );
    let formats = openable_formats();
    assert_eq!(formats.len(), media_kinds().len());
    for (kind, f) in media_kinds().into_iter().zip(&formats) {
        assert_eq!(f.kind, kind);
        assert_eq!(f.extensions, lc::MediaKind::from(kind).extensions());
        assert!(!f.extensions.is_empty() && f.label_key.ends_with("_files"));
    }
}
