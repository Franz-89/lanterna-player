use super::*;

#[test]
fn the_speed_watch_waits_for_the_first_frame() {
    let w = SpeedWatch::new(3);
    assert!(
        !w.started,
        "readings before the first frame measure loading, not playback"
    );
    assert_eq!(w.generation, 3);
}

fn levelled_view(track: Option<(u64, Arc<UpTrack>)>) -> V360 {
    let lenses = crate::video360::projection::DualFisheye::nominal(190.0).with_level(
        Some("Insta360 X5"),
        (10752, 5376),
        [-1.0, 0.0, 0.0],
    );
    let projection = Projection::dual_fisheye(lenses);
    V360 {
        override_: None,
        detected: Some(projection),
        picture: false,
        redraws: 0,
        projection,
        view: ViewState::initial(&projection),
        active: true,
        saved: Vec::new(),
        level: true,
        track,
        dynamic: None,
    }
}

/// The `eq_lv_*` values of shader options.
fn level_in(opts: &str) -> Vec<f64> {
    (0..9)
        .map(|i| {
            opts.split(',')
                .find_map(|kv| kv.strip_prefix(&format!("eq_lv_{}{}=", i / 3, i % 3)))
                .expect("param")
                .parse()
                .expect("number")
        })
        .collect()
}

fn rows(r: &Rotation) -> Vec<f64> {
    r.iter().flatten().copied().collect()
}

#[test]
fn the_time_hook_levels_by_the_track_of_the_file_that_plays_only() {
    let tilt = 30f64.to_radians();
    let track = Arc::new(
        UpTrack::new(
            0.0,
            1.0,
            vec![[0.0, 1.0, 0.0], [tilt.sin(), tilt.cos(), 0.0]],
        )
        .expect("track"),
    );
    // Until the track arrives the fixed level is shown.
    let mut v = levelled_view(None);
    let fixed = v
        .projection
        .lenses
        .and_then(|l| l.level)
        .expect("fixed level");
    assert!(!v.follow_track(7, 0.5));
    assert_eq!(level_in(&v.opts()), rows(&fixed));
    // A track built for another file is never applied.
    let mut v = levelled_view(Some((6, Arc::clone(&track))));
    assert!(!v.follow_track(7, 0.5));
    assert_eq!(v.dynamic, None);
    assert_eq!(level_in(&v.opts()), rows(&fixed));
    // The file's own track: the level of the up at that moment replaces the fixed one.
    let mut v = levelled_view(Some((7, Arc::clone(&track))));
    assert!(v.follow_track(7, 0.5));
    let want = level_rotation(track.at(0.5)).expect("level");
    assert_eq!(v.dynamic, Some(want));
    assert!(
        level_in(&v.opts())
            .iter()
            .zip(rows(&want))
            .all(|(a, b)| (a - b).abs() < 1e-6)
    );
    // A move of less than LEVEL_PUSH_DEGREES is not pushed; a larger one is.
    assert!(!v.follow_track(7, 0.5 + 0.001));
    assert_eq!(v.dynamic, Some(want));
    assert!(v.follow_track(7, 0.6));
    // Seeking back to the start follows the track there.
    assert!(v.follow_track(7, 0.0));
    assert!(
        turn_degrees(
            &v.dynamic.expect("level"),
            &crate::video360::projection::IDENTITY
        ) < 1e-6
    );
    // With levelling off nothing is pushed, but the level stays current for when it comes back.
    v.level = false;
    assert!(!v.follow_track(7, 1.0));
    assert!(
        (turn_degrees(
            &v.dynamic.expect("level"),
            &crate::video360::projection::IDENTITY
        ) - 30.0)
            .abs()
            < 1e-6
    );
    assert_eq!(
        level_in(&v.opts()),
        rows(&crate::video360::projection::IDENTITY)
    );
    // A projection chosen by hand (not a dual fisheye) is not levelled either.
    v.level = true;
    v.projection = ProjectionOverride::Equirectangular {
        stereo: crate::video360::projection::StereoLayout::Mono,
    }
    .to_projection();
    assert!(!v.follow_track(7, 0.0));
    assert_eq!(
        level_in(&v.opts()),
        rows(&crate::video360::projection::IDENTITY)
    );
}

#[test]
fn the_render_api_gets_the_level_the_shader_gets() {
    let tilt = 30f64.to_radians();
    let track = Arc::new(
        UpTrack::new(
            0.0,
            1.0,
            vec![[0.0, 1.0, 0.0], [tilt.sin(), tilt.cos(), 0.0]],
        )
        .expect("track"),
    );
    let same = |v: &V360| {
        let host = rows(
            &v.render_level()
                .unwrap_or(crate::video360::projection::IDENTITY),
        );
        let shader = level_in(&v.opts());
        assert!(
            host.iter().zip(&shader).all(|(a, b)| (a - b).abs() < 1e-6),
            "{host:?} {shader:?}"
        );
    };
    // The fixed level, before the track arrives.
    let v = levelled_view(None);
    assert!(v.render_level().is_some());
    same(&v);
    // The continuous level, as it moves.
    let mut v = levelled_view(Some((7, track)));
    for t in [0.5, 1.0, 0.0] {
        v.follow_track(7, t);
        same(&v);
    }
    v.follow_track(7, 1.0);
    let fixed = v
        .projection
        .lenses
        .and_then(|l| l.level)
        .expect("fixed level");
    assert!(
        turn_degrees(&v.render_level().expect("level"), &fixed) > 1.0,
        "the track's level, not the fixed one"
    );
    // Levelling off: none.
    v.level = false;
    assert_eq!(v.render_level(), None);
    same(&v);
}

/// A dual fisheye whose first seconds were not still: no fixed level.
fn unlevelled_view(track: Option<(u64, Arc<UpTrack>)>) -> V360 {
    let mut v = levelled_view(track);
    for p in [v.detected.as_mut(), Some(&mut v.projection)]
        .into_iter()
        .flatten()
    {
        if let Some(l) = p.lenses.as_mut() {
            l.level = None;
        }
    }
    v
}

fn tilted_track() -> Arc<UpTrack> {
    let tilt = 30f64.to_radians();
    Arc::new(
        UpTrack::new(
            0.0,
            1.0,
            vec![[0.0, 1.0, 0.0], [tilt.sin(), tilt.cos(), 0.0]],
        )
        .expect("track"),
    )
}

#[test]
fn a_track_arriving_for_a_file_without_a_fixed_level_levels_it_and_reports_the_projection() {
    let track = tilted_track();
    let want = level_rotation(track.at(1.0)).expect("level");
    // Built for a file that no longer plays: nothing changes, nothing is reported.
    let mut v = unlevelled_view(None);
    assert_eq!(v.adopt_track(8, 7, Arc::clone(&track), 1.0), Adopted::Stale);
    assert!(v.track.is_none() && v.dynamic.is_none());
    assert!(
        v.detected
            .and_then(|p| p.lenses)
            .is_some_and(|l| l.level.is_none())
    );
    assert!(v.projection.lenses.is_some_and(|l| l.level.is_none()));
    // The playing file's track: the file now has a level, and the projection is reported with it.
    let Adopted::Levelled(reported) = v.adopt_track(7, 7, Arc::clone(&track), 1.0) else {
        panic!("a level to report")
    };
    assert_eq!(reported.lenses.and_then(|l| l.level), Some(want));
    assert_eq!(v.projection, *reported);
    assert_eq!(
        v.detected.and_then(|p| p.lenses).and_then(|l| l.level),
        Some(want)
    );
    assert!(
        level_in(&v.opts())
            .iter()
            .zip(rows(&want))
            .all(|(a, b)| (a - b).abs() < 1e-6)
    );
    // A file with a fixed level keeps it in its metadata: nothing to report, the track is shown.
    let mut v = levelled_view(None);
    let fixed = v.detected.and_then(|p| p.lenses).and_then(|l| l.level);
    assert_eq!(v.adopt_track(7, 7, Arc::clone(&track), 1.0), Adopted::Kept);
    assert_eq!(
        v.detected.and_then(|p| p.lenses).and_then(|l| l.level),
        fixed
    );
    assert!(
        level_in(&v.opts())
            .iter()
            .zip(rows(&want))
            .all(|(a, b)| (a - b).abs() < 1e-6)
    );
}

#[test]
fn a_preview_carrying_the_track_of_an_original_without_a_fixed_level_is_levelled() {
    // What switch_to_preview leaves: the original's track under the preview's generation and
    // its current level, with the metadata cleared by the load.
    let track = tilted_track();
    let mut v = unlevelled_view(Some((9, Arc::clone(&track))));
    v.detected = None;
    v.dynamic = None;
    v.follow_track(9, 1.0);
    let want = level_rotation(track.at(1.0)).expect("level");
    // The preview's metadata is read: a dual fisheye without a fixed level of its own.
    let preview = unlevelled_view(None).detected;
    v.set_detected(preview);
    assert_eq!(
        v.detected.and_then(|p| p.lenses).and_then(|l| l.level),
        Some(want)
    );
    // The projection in effect (what MediaInfo reports and the level toggle reads) has it.
    let effective = v.effective();
    assert_eq!(effective.lenses.and_then(|l| l.level), Some(want));
    // Without a track the metadata is taken as it is.
    let mut v = unlevelled_view(None);
    v.set_detected(preview);
    assert!(v.effective().lenses.is_some_and(|l| l.level.is_none()));
}

#[test]
fn a_failed_load_keeps_the_state_of_the_file_still_playing() {
    let playing = InstaFile {
        merged: true,
        default_audio: None,
        eac: None,
        missing_twin: true,
        missing_lens: false,
        size: Some((10, 5)),
    };
    let kept = InstaFile::after_load(playing, InstaFile::default(), false);
    assert!(kept.merged && kept.missing_twin && kept.size == Some((10, 5)));
    assert!(!InstaFile::after_load(playing, InstaFile::default(), true).merged);
}

#[test]
fn a_file_without_an_insta360_plan_has_no_merged_state() {
    let none = InstaFile::from_plan(None);
    assert!(!none.merged && !none.missing_twin && none.size.is_none());
}

fn map(items: Vec<(&str, MpvNode)>) -> MpvNode {
    MpvNode::Map(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

#[test]
fn the_preview_carries_the_added_subtitle_files_in_track_order() {
    let sub = |id: i64, external: bool, file: &str, title: &str, selected: bool| {
        map(vec![
            ("type", MpvNode::String("sub".into())),
            ("id", MpvNode::Int(id)),
            ("external", MpvNode::Flag(external)),
            ("external-filename", MpvNode::String(file.into())),
            ("title", MpvNode::String(title.into())),
            ("selected", MpvNode::Flag(selected)),
        ])
    };
    let list = MpvNode::Array(vec![
        map(vec![
            ("type", MpvNode::String("video".into())),
            ("id", MpvNode::Int(1)),
        ]),
        sub(1, false, "", "embedded", false),
        sub(2, true, "C:/a b/speech.srt", "Speech", false),
        sub(3, true, "C:/x.ass", "", true),
        sub(4, true, "", "no file", false),
    ]);
    assert_eq!(
        external_subtitles(&list),
        vec![
            CarriedSubtitle {
                path: "C:/a b/speech.srt".into(),
                title: Some("Speech".into()),
                selected: false
            },
            CarriedSubtitle {
                path: "C:/x.ass".into(),
                title: None,
                selected: true
            },
        ]
    );
    assert!(external_subtitles(&MpvNode::None).is_empty());
}

#[test]
fn rotation_adds_source_and_user_modulo_a_turn() {
    assert_eq!(combined_rotation(0, 0), 0);
    assert_eq!(combined_rotation(90, 0), 90);
    assert_eq!(combined_rotation(90, 90), 180);
    assert_eq!(combined_rotation(270, 180), 90);
}

#[test]
fn container_rotation_comes_from_the_first_real_video_track() {
    let video = |rot: i64, cover: bool| {
        map(vec![
            ("type", MpvNode::String("video".into())),
            ("albumart", MpvNode::Flag(cover)),
            ("demux-rotation", MpvNode::Int(rot)),
        ])
    };
    assert_eq!(
        rotation_from_tracks(&MpvNode::Array(vec![video(90, true), video(270, false)])),
        270
    );
    assert_eq!(
        rotation_from_tracks(&MpvNode::Array(vec![video(-90, false)])),
        270
    );
    assert_eq!(
        rotation_from_tracks(&MpvNode::Array(vec![map(vec![(
            "type",
            MpvNode::String("video".into())
        )])])),
        0
    );
    assert_eq!(rotation_from_tracks(&MpvNode::None), 0);
}

#[test]
fn parses_track_list_and_ignores_garbage() {
    let list = MpvNode::Array(vec![
        map(vec![
            ("type", MpvNode::String("audio".into())),
            ("id", MpvNode::Int(2)),
            ("lang", MpvNode::String("ita".into())),
            ("default", MpvNode::Flag(true)),
        ]),
        map(vec![
            ("type", MpvNode::String("sub".into())),
            ("id", MpvNode::Int(1)),
            ("forced", MpvNode::Flag(true)),
            ("external", MpvNode::Flag(true)),
        ]),
        map(vec![
            ("type", MpvNode::String("weird".into())),
            ("id", MpvNode::Int(9)),
        ]),
        map(vec![("type", MpvNode::String("audio".into()))]),
        MpvNode::None,
    ]);
    let t = parse_tracks(&list);
    assert_eq!(t.len(), 2);
    assert_eq!(t[0].kind, TrackKind::Audio);
    assert_eq!(t[0].lang.as_deref(), Some("ita"));
    assert!(t[0].default);
    assert!(t[1].forced && t[1].external);
    assert_eq!(parse_tracks(&MpvNode::None), vec![]);
}

#[test]
fn an_added_file_left_with_its_extension_as_title_shows_its_file_name() {
    // mpv titles an added file with its name minus the name of the video.
    let title = |external: bool, title: &str, file: &str| {
        let list = MpvNode::Array(vec![map(vec![
            ("type", MpvNode::String("sub".into())),
            ("id", MpvNode::Int(1)),
            ("external", MpvNode::Flag(external)),
            ("title", MpvNode::String(title.into())),
            ("external-filename", MpvNode::String(file.into())),
        ])]);
        parse_tracks(&list).remove(0).title.unwrap()
    };
    assert_eq!(title(true, "srt", "/films/clip.srt"), "clip.srt");
    assert_eq!(title(true, "SRT", "/films/clip.SRT"), "clip.SRT");
    // What still tells the file apart stays, and so does a title of its own.
    assert_eq!(title(true, "en.srt", "/films/clip.en.srt"), "en.srt");
    assert_eq!(
        title(true, "Italiano (AI)", "/films/a.srt"),
        "Italiano (AI)"
    );
    assert_eq!(title(false, "srt", ""), "srt");
}

#[test]
fn only_a_real_video_track_makes_media_video() {
    let list = MpvNode::Array(vec![
        map(vec![
            ("type", MpvNode::String("audio".into())),
            ("id", MpvNode::Int(1)),
        ]),
        map(vec![
            ("type", MpvNode::String("video".into())),
            ("id", MpvNode::Int(1)),
            ("albumart", MpvNode::Flag(true)),
        ]),
        map(vec![
            ("type", MpvNode::String("video".into())),
            ("id", MpvNode::Int(2)),
        ]),
    ]);
    let tracks = parse_tracks(&list);
    assert!(tracks[1].albumart);
    assert!(!tracks[2].albumart);
    assert_eq!(media_kind_from_tracks(&[], None), MediaKind::Audio);
    assert_eq!(media_kind_from_tracks(&tracks[..1], None), MediaKind::Audio);
    assert_eq!(media_kind_from_tracks(&tracks[..2], None), MediaKind::Audio);
    assert_eq!(media_kind_from_tracks(&tracks, None), MediaKind::Video);
}

#[test]
fn image_kind_follows_sniffed_and_track_image_flag() {
    let image_only = parse_tracks(&MpvNode::Array(vec![map(vec![
        ("type", MpvNode::String("video".into())),
        ("id", MpvNode::Int(1)),
        ("image", MpvNode::Flag(true)),
    ])]));
    assert!(image_only[0].image);
    assert_eq!(media_kind_from_tracks(&image_only, None), MediaKind::Image);

    // Still image track + audio track stays Video.
    let still_with_audio = parse_tracks(&MpvNode::Array(vec![
        map(vec![
            ("type", MpvNode::String("video".into())),
            ("id", MpvNode::Int(1)),
            ("image", MpvNode::Flag(true)),
        ]),
        map(vec![
            ("type", MpvNode::String("audio".into())),
            ("id", MpvNode::Int(1)),
        ]),
    ]));
    assert_eq!(
        media_kind_from_tracks(&still_with_audio, None),
        MediaKind::Video
    );

    // Cover art on an audio track stays Audio even when mpv sets image=true on it.
    let audio_with_cover = parse_tracks(&MpvNode::Array(vec![
        map(vec![
            ("type", MpvNode::String("audio".into())),
            ("id", MpvNode::Int(1)),
        ]),
        map(vec![
            ("type", MpvNode::String("video".into())),
            ("id", MpvNode::Int(1)),
            ("albumart", MpvNode::Flag(true)),
            ("image", MpvNode::Flag(true)),
        ]),
    ]));
    assert_eq!(
        media_kind_from_tracks(&audio_with_cover, None),
        MediaKind::Audio
    );

    // Sniffed animated image (mpv reports image=false) is still Image.
    let anim_tracks = parse_tracks(&MpvNode::Array(vec![map(vec![
        ("type", MpvNode::String("video".into())),
        ("id", MpvNode::Int(1)),
        ("image", MpvNode::Flag(false)),
    ])]));
    let sniffed = crate::image::Sniffed {
        format: crate::image::ImageFormat::Gif,
        animated: true,
        frame_count: Some(4),
        loop_count: Some(0),
        duration: Some(0.4),
        orientation: 1,
        tiles: None,
    };
    assert_eq!(
        media_kind_from_tracks(&anim_tracks, Some(&sniffed)),
        MediaKind::Image
    );
}

#[test]
fn loadfile_options_leaves_ordinary_video_and_audio_unchanged() {
    use super::load::loadfile_options;
    assert_eq!(loadfile_options(None, None, None, false), None);
    // Multilayer HEVC opens with software decoding, for that file only.
    assert_eq!(
        loadfile_options(None, None, None, true).as_deref(),
        Some("hwdec=no")
    );
    let sniffed = crate::image::Sniffed {
        format: crate::image::ImageFormat::Png,
        animated: false,
        frame_count: None,
        loop_count: None,
        duration: None,
        orientation: 1,
        tiles: None,
    };
    assert_eq!(
        loadfile_options(None, Some(&sniffed), None, false).as_deref(),
        Some(crate::image::playback::load_options(&sniffed).as_str())
    );
}

#[test]
fn metadata_prefers_artist_then_album_artist_and_ignores_empty_tags() {
    let tags = [
        ("ALBUM_ARTIST", "Various"),
        ("ARTIST", "Lanterna"),
        ("Album", "Samples"),
    ];
    assert_eq!(artist_and_album(&tags), (Some("Lanterna"), Some("Samples")));
    let tags = [
        ("Artist", ""),
        ("Album Artist", "Compilation"),
        ("ALBUM", ""),
    ];
    assert_eq!(artist_and_album(&tags), (Some("Compilation"), None));
    let tags = [("album artist", "Other"), ("ALBUM_ARTIST", "Various")];
    assert_eq!(artist_and_album(&tags), (Some("Various"), None));
    assert_eq!(artist_and_album(&[("title", "Test Tone")]), (None, None));
}

#[test]
fn parses_chapters() {
    let list = MpvNode::Array(vec![
        map(vec![
            ("title", MpvNode::String("Intro".into())),
            ("time", MpvNode::Double(0.0)),
        ]),
        map(vec![("time", MpvNode::Int(60))]),
    ]);
    let c = parse_chapters(&list);
    assert_eq!(c.len(), 2);
    assert_eq!(c[0].title, "Intro");
    assert_eq!(c[1].start, 60.0);
}

#[test]
fn subtitle_pos_lifts_by_the_inset() {
    assert_eq!(subtitle_pos_for_inset(None, 1080), 100);
    assert_eq!(subtitle_pos_for_inset(Some(0), 1080), 100);
    assert_eq!(subtitle_pos_for_inset(Some(30), 1080), 100);
    // 150 px - 33 px default margin = 117 px of 1080 = 10.8 % -> 11 %
    assert_eq!(subtitle_pos_for_inset(Some(150), 1080), 89);
    assert_eq!(subtitle_pos_for_inset(Some(100), 0), 100);
    assert_eq!(subtitle_pos_for_inset(Some(5000), 720), 0);
}

#[test]
fn aid_values() {
    assert_eq!(track_id(&MpvNode::String("no".into())), None);
    assert_eq!(track_id(&MpvNode::String("3".into())), Some(3));
    assert_eq!(track_id(&MpvNode::None), None);
}

#[test]
fn clearer_dialogue_downmix_requires_a_multichannel_source_and_stereo_output() {
    assert_eq!(dialogue_filter(false, Some(6), Some(2)), None);
    for (source, output) in [
        (None, None),
        (Some(1), Some(2)),
        (Some(2), Some(2)),
        (Some(6), Some(6)),
        (Some(6), None),
    ] {
        assert_eq!(
            dialogue_filter(true, source, output),
            Some(DIALOGUE_COMPRESSOR)
        );
    }
    assert_eq!(
        dialogue_filter(true, Some(6), Some(2)),
        Some(DIALOGUE_STEREO_DOWNMIX)
    );
}

mod display_size {
    use super::super::media_info::{display_size, video_size_from_tracks};
    use crate::engine::mpv::MpvNode;

    fn video_track(w: i64, h: i64, par: Option<f64>) -> MpvNode {
        let mut pairs = vec![
            ("type".to_string(), MpvNode::String("video".into())),
            ("demux-w".to_string(), MpvNode::Int(w)),
            ("demux-h".to_string(), MpvNode::Int(h)),
        ];
        if let Some(p) = par {
            pairs.push(("demux-par".to_string(), MpvNode::Double(p)));
        }
        MpvNode::Map(pairs)
    }

    #[test]
    fn square_pixels_keep_the_encoded_size() {
        assert_eq!(display_size(1920, 1080, Some(1.0)), (1920, 1080));
    }

    #[test]
    fn dvd_16_9_widens_to_1024x576() {
        assert_eq!(display_size(720, 576, Some(64.0 / 45.0)), (1024, 576));
    }

    #[test]
    fn hdv_widens_to_1920x1080() {
        assert_eq!(display_size(1440, 1080, Some(4.0 / 3.0)), (1920, 1080));
    }

    #[test]
    fn missing_or_invalid_par_falls_back_to_square_pixels() {
        for par in [
            None,
            Some(0.0),
            Some(-1.0),
            Some(f64::NAN),
            Some(f64::INFINITY),
        ] {
            assert_eq!(display_size(720, 576, par), (720, 576), "{par:?}");
        }
    }

    #[test]
    fn the_track_list_gives_the_display_size_and_rotation_stays_separate() {
        let list = MpvNode::Array(vec![video_track(720, 576, Some(64.0 / 45.0))]);
        assert_eq!(video_size_from_tracks(&list), (1024, 576));
        // Rotation by 90 or 270 swaps the result afterwards: PAR is applied to the unrotated width.
        let (w, h) = video_size_from_tracks(&list);
        assert_eq!((h, w), (576, 1024));
        let no_par = MpvNode::Array(vec![video_track(720, 576, None)]);
        assert_eq!(video_size_from_tracks(&no_par), (720, 576));
    }

    /// A phone lists the thumbnail of a photo before the photo.
    #[test]
    fn the_size_is_the_one_of_the_track_mpv_shows() {
        let default = |track: MpvNode| {
            let MpvNode::Map(mut pairs) = track else {
                unreachable!()
            };
            pairs.push(("default".to_string(), MpvNode::Flag(true)));
            MpvNode::Map(pairs)
        };
        let thumbnail = video_track(320, 240, None);
        let photo = video_track(4032, 3024, None);
        let list = MpvNode::Array(vec![thumbnail.clone(), default(photo.clone())]);
        assert_eq!(video_size_from_tracks(&list), (4032, 3024));
        // No track is marked: the first one.
        let list = MpvNode::Array(vec![thumbnail.clone(), photo]);
        assert_eq!(video_size_from_tracks(&list), (320, 240));
        // The marked one has no size.
        let list = MpvNode::Array(vec![thumbnail, default(video_track(0, 0, None))]);
        assert_eq!(video_size_from_tracks(&list), (320, 240));
    }
}

#[test]
fn an_equirectangular_choice_keeps_the_projection_of_a_camera_picture() {
    use crate::video360::projection::{ProjectionKind, ProjectionOverride, StereoLayout};
    let mono = StereoLayout::Mono;
    for camera in [
        unlevelled_view(None).detected.unwrap(),
        Projection::eac(crate::video360::gopro::EacLayout::max_5k()),
    ] {
        let mut v = unlevelled_view(None);
        v.detected = Some(camera);
        for choice in [
            ProjectionOverride::Equirectangular { stereo: mono },
            ProjectionOverride::Equirectangular180 { stereo: mono },
        ] {
            v.override_ = Some(choice);
            assert_eq!(v.effective().kind, camera.kind);
        }
        // "Off" shows the picture as it is.
        v.override_ = Some(ProjectionOverride::Flat);
        assert_eq!(v.effective().kind, ProjectionKind::Flat);
    }
    // A plain equirectangular file follows the choice as before.
    let mut v = unlevelled_view(None);
    v.detected = Some(Projection::flat());
    v.override_ = Some(ProjectionOverride::Equirectangular { stereo: mono });
    assert_eq!(v.effective().kind, ProjectionKind::Equirectangular);
}

/// A panorama picture of `coverage_h` degrees across, off the middle of the sphere, with a pose.
fn panorama(coverage_h: f64) -> Projection {
    use crate::video360::projection::{ProjectionKind, ProjectionSource};
    Projection {
        kind: ProjectionKind::Equirectangular,
        source: ProjectionSource::Metadata,
        coverage_h,
        coverage_v: 90.0,
        center_h: 40.0,
        center_v: 10.0,
        yaw: 40.0,
        pitch: 10.0,
        level: Some([[1.0, 0.0, 0.0], [0.0, 0.9, -0.4], [0.0, 0.4, 0.9]]),
        ..Projection::flat()
    }
}

fn file_view(picture: bool, detected: Option<Projection>) -> V360 {
    let mut v = unlevelled_view(None);
    v.picture = picture;
    v.detected = detected;
    v
}

#[test]
fn a_picture_opens_as_a_sphere_only_when_it_covers_one() {
    use crate::video360::projection::ProjectionKind;
    let whole = panorama(360.0);
    let half = panorama(180.0);
    // A picture that covers the sphere opens in it; a narrower one opens flat.
    assert_eq!(file_view(true, Some(whole)).effective(), whole);
    assert_eq!(
        file_view(true, Some(panorama(358.9))).effective(),
        Projection::flat()
    );
    assert_eq!(file_view(true, Some(half)).effective(), Projection::flat());
    assert_eq!(file_view(true, None).effective(), Projection::flat());
    // A video takes what its metadata says, as before.
    assert_eq!(file_view(false, Some(half)).effective(), half);
    // The camera's two circles are a whole sphere.
    let dual = unlevelled_view(None).detected.unwrap();
    assert_eq!(
        file_view(true, Some(dual)).effective().kind,
        ProjectionKind::DualFisheye
    );
}

#[test]
fn on_uses_the_coverage_the_place_and_the_pose_of_the_picture() {
    use crate::video360::projection::{
        ProjectionKind, ProjectionOverride, ProjectionSource, StereoLayout,
    };
    let half = panorama(180.0);
    let mut v = file_view(true, Some(half));
    v.override_ = Some(ProjectionOverride::Equirectangular {
        stereo: StereoLayout::Mono,
    });
    let on = v.effective();
    assert_eq!(on.kind, ProjectionKind::Equirectangular);
    assert_eq!(
        (
            on.coverage_h,
            on.coverage_v,
            on.center_h,
            on.center_v,
            on.level
        ),
        (180.0, 90.0, 40.0, 10.0, half.level)
    );
    // The first view is the middle of the picture; the choice is the user's.
    assert_eq!((on.yaw, on.pitch), (40.0, 10.0));
    assert_eq!(on.source, ProjectionSource::Override);
    // The stereo layout is the one chosen.
    v.override_ = Some(ProjectionOverride::Equirectangular {
        stereo: StereoLayout::TopBottom,
    });
    assert_eq!(v.effective().stereo, StereoLayout::TopBottom);
    // "On (180)" is the plain half sphere, and "Off" flat.
    v.override_ = Some(ProjectionOverride::Equirectangular180 {
        stereo: StereoLayout::Mono,
    });
    let plain = v.effective();
    assert_eq!(
        (plain.coverage_h, plain.center_h, plain.level),
        (180.0, 0.0, None)
    );
    v.override_ = Some(ProjectionOverride::Flat);
    assert_eq!(v.effective().kind, ProjectionKind::Flat);
    // Without metadata "On" is the whole sphere, for a picture as for a video.
    for picture in [true, false] {
        let mut v = file_view(picture, None);
        v.override_ = Some(ProjectionOverride::Equirectangular {
            stereo: StereoLayout::Mono,
        });
        let on = v.effective();
        assert_eq!(
            (on.kind, on.coverage_h, on.coverage_v, on.center_h, on.level),
            (ProjectionKind::Equirectangular, 360.0, 180.0, 0.0, None)
        );
    }
}

#[test]
fn an_open_is_checked_without_opening_anything() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("clip.mkv");
    std::fs::write(&file, []).unwrap();
    let refused = |r: Result<()>| match r {
        Err(CoreError::OpenRefused(message)) => Some(message),
        _ => None,
    };
    assert!(check_open(&file).is_ok());
    // A folder that is not AVCHD, and a path that vanished, are refused with the reason `open` gives.
    assert!(
        refused(check_open(dir.path()))
            .unwrap()
            .starts_with("not a file")
    );
    assert!(
        refused(check_open(&dir.path().join("gone.mkv")))
            .unwrap()
            .starts_with("not a file")
    );
    // A network address has no file to check.
    assert!(check_open(Path::new("https://host/clip.mp4")).is_ok());
    // A selection starts with its first file: if that one is gone, the open is refused.
    assert!(check_open_files([file.clone(), dir.path().join("gone.mkv")]).is_ok());
    assert!(
        refused(check_open_files([
            dir.path().join("gone.mkv"),
            file.clone()
        ]))
        .is_some()
    );
    let notes = dir.path().join("notes.txt");
    std::fs::write(&notes, []).unwrap();
    assert_eq!(
        refused(check_open_files([notes])).as_deref(),
        Some("no supported media files")
    );
    assert!(check_open_files(Vec::<PathBuf>::new()).is_err());
}

#[test]
fn the_choice_of_layers_is_read_after_the_model_is_parsed_and_only_for_a_model() {
    use crate::model3d::{ModelLayer, ModelLayers};
    let dir = tempfile::tempdir().unwrap();
    let obj = dir.path().join("t.obj");
    std::fs::write(&obj, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    let asked = std::cell::Cell::new(0);
    let ask = || {
        asked.set(asked.get() + 1);
        ModelLayers::only(ModelLayer::Glow)
    };
    let model = load::read_model(&obj, ask).unwrap().unwrap();
    assert_eq!(asked.get(), 1);
    assert!(
        model.view.state().layers.is_empty(),
        "a bare mesh has no layer to show"
    );
    // A file that is not a model, and one that does not parse, never ask.
    let text = dir.path().join("a.txt");
    std::fs::write(&text, "x").unwrap();
    assert!(load::read_model(&text, ask).unwrap().is_none());
    let broken = dir.path().join("b.obj");
    std::fs::write(&broken, "f 1 2 3\n").unwrap();
    assert!(load::read_model(&broken, ask).is_err());
    assert_eq!(asked.get(), 1);
}
