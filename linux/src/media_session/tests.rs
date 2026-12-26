use super::*;

fn track() -> TrackMeta {
    TrackMeta {
        id: track_id(3),
        title: "clip.mkv".into(),
        url: "file:///tmp/clip.mkv".into(),
        length_us: 90_500_000,
        art_url: Some("file:///tmp/a.jpg".into()),
        artist: None,
        album: None,
    }
}

#[test]
fn micros_round_trip_and_clamp() {
    assert_eq!(to_micros(1.5), 1_500_000);
    assert_eq!(to_micros(-4.0), 0);
    assert_eq!(to_micros(f64::NAN), 0);
    assert_eq!(to_micros(f64::INFINITY), 0);
    assert!((from_micros(2_250_000) - 2.25).abs() < 1e-9);
}

#[test]
fn track_ids_are_valid_object_paths_and_differ() {
    for n in [1, 2, 99] {
        assert!(glib::variant::ObjectPath::try_from(track_id(n)).is_ok());
    }
    assert_ne!(track_id(1), track_id(2));
}

#[test]
fn next_and_previous_follow_the_folder_playlist() {
    use lanterna_core::Repeat;
    assert_eq!(can_go(None, Repeat::Off), (false, false));
    assert_eq!(can_go(Some((0, 1)), Repeat::Off), (false, false));
    assert_eq!(can_go(Some((0, 3)), Repeat::Off), (false, true));
    assert_eq!(can_go(Some((1, 3)), Repeat::Off), (true, true));
    assert_eq!(can_go(Some((2, 3)), Repeat::Off), (true, false));
}

#[test]
fn repeating_the_folder_keeps_both_neighbours_at_its_ends() {
    use lanterna_core::Repeat;
    assert_eq!(can_go(Some((0, 3)), Repeat::Folder), (true, true));
    assert_eq!(can_go(Some((2, 3)), Repeat::Folder), (true, true));
    assert_eq!(can_go(None, Repeat::Folder), (false, false));
}

#[test]
fn statuses_have_the_mpris_words() {
    assert_eq!(status_name(Status::Stopped), "Stopped");
    assert_eq!(status_name(Status::Playing), "Playing");
    assert_eq!(status_name(Status::Paused), "Paused");
}

#[test]
fn metadata_has_the_standard_keys() {
    let m = metadata(Some(&track()));
    for key in [
        "mpris:trackid",
        "mpris:length",
        "xesam:title",
        "xesam:artist",
        "xesam:url",
        "mpris:artUrl",
    ] {
        assert!(m.contains_key(key), "{key}");
    }
    assert_eq!(m["mpris:length"].get::<i64>(), Some(90_500_000));
    assert_eq!(
        m["xesam:title"].get::<String>().as_deref(),
        Some("clip.mkv")
    );
    assert_eq!(m["mpris:trackid"].type_().as_str(), "o");
}

#[test]
fn a_song_names_its_artist_and_album() {
    let mut t = track();
    // A video names no artist: an empty list, and no album key.
    let video = metadata(Some(&t));
    assert_eq!(video["xesam:artist"].get::<Vec<String>>(), Some(vec![]));
    assert!(!video.contains_key("xesam:album"));
    t.artist = Some("Ada".into());
    t.album = Some("First".into());
    let song = metadata(Some(&t));
    assert_eq!(
        song["xesam:artist"].get::<Vec<String>>(),
        Some(vec!["Ada".to_owned()])
    );
    assert_eq!(
        song["xesam:album"].get::<String>().as_deref(),
        Some("First")
    );
}

#[test]
fn cleanup_removes_only_files_made_in_the_cache() {
    let base = std::env::temp_dir().join(format!("lanterna-mpris-{}", std::process::id()));
    let cache = base.join("cache");
    let music = base.join("music");
    std::fs::create_dir_all(cache.join("key")).unwrap();
    std::fs::create_dir_all(&music).unwrap();
    let cover = music.join("cover.jpg");
    std::fs::write(&cover, "x").unwrap();
    std::fs::write(music.join("song.mp3"), "x").unwrap();
    // A path that starts with the cache's name but climbs out of it, and the folder itself.
    let sneaky = cache.join("..").join("music").join("cover.jpg");
    remove_art_in(&cache, &sneaky, None);
    remove_art_in(&cache, &cover, None);
    remove_art_in(&cache, &music, None);
    remove_art_in(&cache, &cache, None);
    assert!(cover.exists() && music.join("song.mp3").exists() && cache.exists());
    // The picture in use stays; a made one goes, its folder only when empty.
    let own = cache.join("key").join("art-1-1.jpg");
    let other = cache.join("key").join("art-1-2.jpg");
    std::fs::write(&own, "x").unwrap();
    std::fs::write(&other, "x").unwrap();
    remove_art_in(&cache, &own, Some(&own));
    assert!(own.exists());
    remove_art_in(&cache, &other, Some(&own));
    assert!(!other.exists() && cache.join("key").exists());
    remove_art_in(&cache, &own, None);
    assert!(!cache.join("key").exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_cached_picture_is_renamed_for_its_file_and_a_folder_cover_is_left() {
    let base = std::env::temp_dir().join(format!("lanterna-claim-{}", std::process::id()));
    let cache = base.join("cache");
    std::fs::create_dir_all(cache.join("key")).unwrap();
    std::fs::create_dir_all(base.join("music")).unwrap();
    let cached = cache.join("key").join("cover.jpg");
    std::fs::write(&cached, "x").unwrap();
    let mine = claim(&cache, &cached, "abc").unwrap();
    assert!(mine.ends_with("art-abc.jpg") && mine.exists());
    assert!(!cached.exists());
    let beside = base.join("music").join("cover.jpg");
    std::fs::write(&beside, "x").unwrap();
    assert_eq!(claim(&cache, &beside, "def").unwrap(), beside);
    assert!(beside.exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn metadata_without_a_file_names_no_track() {
    let m = metadata(None);
    assert_eq!(m.len(), 1);
    assert_eq!(m["mpris:trackid"].str(), Some(NO_TRACK));
    let mut no_art = track();
    no_art.art_url = None;
    assert!(!metadata(Some(&no_art)).contains_key("mpris:artUrl"));
}

fn snap() -> Snapshot {
    Snapshot {
        status: Status::Playing,
        track_rev: 1,
        has_media: true,
        can_pause: true,
        can_seek: true,
        volume: 100,
        rate: 1000,
        can_previous: false,
        can_next: true,
    }
}

#[test]
fn only_differences_are_reported() {
    let a = snap();
    assert!(changed(&a, &a).is_empty());
    let b = Snapshot {
        status: Status::Paused,
        volume: 80,
        ..a
    };
    assert_eq!(changed(&a, &b), ["PlaybackStatus", "Volume"]);
    let c = Snapshot {
        has_media: false,
        track_rev: 2,
        can_next: false,
        ..a
    };
    assert_eq!(
        changed(&a, &c),
        ["Metadata", "CanGoNext", "CanPlay", "CanPause", "CanSeek"]
    );
}

#[test]
fn moving_between_a_video_and_a_picture_reports_what_can_be_done() {
    let video = snap();
    let picture = Snapshot {
        can_pause: false,
        can_seek: false,
        track_rev: 2,
        ..video
    };
    assert_eq!(
        changed(&video, &picture),
        ["Metadata", "CanPlay", "CanPause", "CanSeek"]
    );
    assert_eq!(changed(&picture, &picture), Vec::<&str>::new());
}

#[test]
fn a_jump_is_a_seek_normal_progress_is_not() {
    assert!(!is_seek(10.0, true, 1.0, 0.5, 10.5));
    assert!(!is_seek(10.0, true, 2.0, 1.0, 12.0));
    assert!(is_seek(10.0, true, 1.0, 0.5, 40.0));
    assert!(!is_seek(10.0, false, 1.0, 5.0, 10.0));
    assert!(is_seek(10.0, false, 1.0, 5.0, 15.0));
    // A stall is not a seek; going back is.
    assert!(!is_seek(0.0, true, 1.0, 3.0, 0.4));
    assert!(is_seek(20.0, true, 1.0, 0.5, 5.0));
    // A stall is not a seek; going back is.
    assert!(!is_seek(0.0, true, 1.0, 3.0, 0.4));
    assert!(is_seek(20.0, true, 1.0, 0.5, 5.0));
}

#[test]
fn mime_types_come_from_the_desktop_file() {
    let m = mime_types();
    assert!(m.iter().any(|t| t == "video/mp4"));
    assert!(m.iter().all(|t| !t.is_empty() && !t.contains(';')));
}

#[test]
fn only_the_latest_picture_request_starts_a_generator() {
    let gate = ArtGate::waiting(Duration::ZERO);
    let file = std::env::temp_dir().join("lanterna-art-gate.mkv");
    let started = std::cell::Cell::new(0);
    gate.supersede(1);
    gate.supersede(2);
    // Request 1 was overtaken before it began: no generator.
    let old = gate.picture(1, &file, "frame", |_| {
        started.set(started.get() + 1);
        Ok(None)
    });
    assert_eq!(old, Ok(None));
    assert_eq!(started.get(), 0);
    let new = gate.picture(2, &file, "frame", |_| {
        started.set(started.get() + 1);
        Ok(None)
    });
    assert_eq!(new, Ok(None));
    assert_eq!(started.get(), 1);
}

#[test]
fn a_picture_made_before_is_not_made_again() {
    let base = std::env::temp_dir().join(format!("lanterna-art-again-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    let picture = base.join("art-x.jpg");
    std::fs::write(&picture, "x").unwrap();
    let gate = ArtGate::waiting(Duration::ZERO);
    let file = base.join("clip.mkv");
    gate.supersede(1);
    let made = std::cell::Cell::new(0);
    for _ in 0..2 {
        let got = gate.picture(1, &file, "frame", |_| {
            made.set(made.get() + 1);
            Ok(Some(picture.clone()))
        });
        assert_eq!(got, Ok(Some(picture.clone())));
    }
    assert_eq!(made.get(), 1, "the second look finds the picture");
    // Another thing asked of the same file is another picture.
    gate.picture(1, &file, "cover", |_| {
        made.set(made.get() + 1);
        Ok(None)
    })
    .unwrap();
    assert_eq!(made.get(), 2);
    let _ = std::fs::remove_dir_all(&base);
}
