//! Motion photos and Live Photos against the real libmpv: the clip plays in place of the picture
//! and the listener never hears of it, and stepping through a folder skips the clip beside a photo.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::common::mpv::run_mpv;
use crate::support::*;
use lanterna_core::{MediaInfo, MediaKind, ProjectionOverride, StereoLayout};

const STILL: &[u8] = include_bytes!("../fixtures/image/motion-still.jpg");
const LIVE: &[u8] = include_bytes!("../fixtures/image/motion-live.jpg");
const CLIP: &[u8] = include_bytes!("../fixtures/image/motion-clip.mov");
const ID: &[u8] = b"6E8C1A2B-3D4F-4A5B-8C7D-9E0F1A2B3C4D";

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// A picture of Google's older motion photo format: the XMP says how many bytes of the end of the
/// file are the clip.
fn google_photo(dir: &Path, name: &str) -> PathBuf {
    let xml = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description \
         GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"{}\"/></rdf:RDF></x:xmpmeta>",
        CLIP.len()
    );
    let payload = [b"http://ns.adobe.com/xap/1.0/\0", xml.as_bytes()].concat();
    let mut bytes = STILL[..2].to_vec();
    bytes.extend_from_slice(&[0xFF, 0xE1]);
    bytes.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    bytes.extend_from_slice(&payload);
    bytes.extend_from_slice(&STILL[2..]);
    bytes.extend_from_slice(CLIP);
    write(dir, name, &bytes)
}

/// An iPhone photo naming `id`, with the movie that names the same one.
fn live_photo(dir: &Path, stem: &str, id: &[u8]) -> PathBuf {
    let mut bytes = LIVE.to_vec();
    let at = bytes.windows(ID.len()).position(|w| w == ID).unwrap();
    bytes[at..at + ID.len()].copy_from_slice(id);
    write(dir, &format!("{stem}.jpg"), &bytes);
    write(dir, &format!("{stem}.mov"), CLIP);
    dir.join(format!("{stem}.jpg"))
}

fn open_wait(f: &Fixture, path: &Path) -> MediaInfo {
    let before = f.rec.loaded.lock().unwrap().len();
    f.player.open(path).unwrap();
    wait_for(20, "file loaded", || {
        f.rec.loaded.lock().unwrap().len() > before
    });
    f.rec.loaded.lock().unwrap().last().unwrap().clone()
}

fn prop(f: &Fixture, name: &str) -> String {
    f.player.mpv_property(name).unwrap_or_default()
}

fn number(f: &Fixture, name: &str) -> f64 {
    prop(f, name).trim().parse().unwrap_or(f64::NAN)
}

/// Waits until mpv holds the last of several changes made in the background: `name` stays the same
/// for a while.
fn wait_settled(f: &Fixture, name: &str) {
    let (mut last, mut since) = (prop(f, name), Instant::now());
    wait_for(5, "the property settled", || {
        let now = prop(f, name);
        if now != last {
            (last, since) = (now, Instant::now());
        }
        since.elapsed() > Duration::from_millis(300)
    });
}

/// What the listener may not have heard of the clip: no end, no error, no other file, no track of
/// it, and none of the state of the clip.
fn assert_nothing_heard(f: &Fixture, loaded: usize) {
    assert!(f.rec.eof.lock().unwrap().is_empty(), "an end was heard");
    assert!(f.rec.errors.lock().unwrap().is_empty());
    assert_eq!(f.rec.loaded.lock().unwrap().len(), loaded);
    // An event mpv sent before the clip was stopped may still be on its way: the next one corrects it.
    wait_for(1, "the state of a picture", || {
        let state = f.player.state();
        !state.paused
            && !state.eof_reached
            && !state.buffering
            && (state.audio_track, state.position, state.duration) == (None, 0.0, 0.0)
    });
    for tracks in f.rec.tracks_changed.lock().unwrap().iter() {
        assert!(tracks.iter().all(|t| !t.external), "{tracks:?}");
    }
}

/// The picture is on screen again and mpv holds what it held before the clip.
fn assert_picture_back(f: &Fixture, vid: &str) {
    assert!(!f.player.state().motion);
    assert_eq!(prop(f, "keep-open"), "no");
    assert_eq!(prop(f, "aid"), "no");
    assert_eq!(prop(f, "vid"), vid);
    assert_eq!(prop(f, "pause"), "no");
    assert_eq!(prop(f, "eof-reached"), "no");
    // The seek back to the start runs in the background.
    wait_for(1, "the clock back at 0", || number(f, "time-pos") < 0.2);
}

/// Follows a clip to its end, checking what the listener may hear all along. Returns the furthest
/// the clock of mpv got.
fn watch_clip(f: &Fixture, loaded: usize) -> f64 {
    let mut furthest: f64 = 0.0;
    let started = Instant::now();
    while f.player.state().motion {
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "the clip never ended"
        );
        // The clip can end between two reads: then the picture is coming back.
        if prop(f, "keep-open") != "yes" {
            wait_for(1, "the picture back", || !f.player.state().motion);
            break;
        }
        furthest = furthest.max(number(f, "time-pos").max(0.0));
        assert_nothing_heard(f, loaded);
        std::thread::sleep(Duration::from_millis(20));
    }
    furthest
}

#[test]
fn a_google_motion_photo_plays_its_clip_once_and_the_picture_comes_back() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let photo = google_photo(dir.path(), "a.jpg");
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let info = open_wait(&f, &photo);
        assert_eq!(info.kind, MediaKind::Image);
        assert!(info.image.as_ref().is_some_and(|i| i.motion));
        assert!(f.player.motion_available());
        let tracks_of_photo = info.tracks.clone();

        f.player.zoom_image(2.0, None).unwrap();
        wait_for(5, "zoom applied", || number(&f, "video-zoom").abs() > 0.1);
        f.player.set_rotation(90).unwrap();
        f.player.zoom_image(2.0, None).unwrap();
        wait_settled(&f, "video-zoom");
        let (zoom, pan, rotate) = (
            number(&f, "video-zoom"),
            number(&f, "video-pan-x"),
            prop(&f, "video-rotate"),
        );
        let view = f.player.image_view();
        let vid = prop(&f, "vid");

        // It plays once, to its end, and the picture comes back by itself.
        assert!(f.player.play_motion().unwrap());
        assert!(f.player.state().motion);
        let furthest = watch_clip(&f, 1);
        assert!(furthest > 0.5, "the clip did not play: {furthest}");
        assert_picture_back(&f, &vid);
        assert_eq!(f.player.image_view(), view);
        assert!(!f.player.state().slideshow);
        assert_eq!(f.player.folder_position(), Some((0, 1)));
        assert_nothing_heard(&f, 1);
        let tracks_after_first = prop(&f, "track-list/count");

        // Zoom, pan and rotation stayed where they were, during the clip too.
        assert_eq!(prop(&f, "video-rotate"), rotate);
        assert!((number(&f, "video-zoom") - zoom).abs() < 1e-9);
        assert!((number(&f, "video-pan-x") - pan).abs() < 1e-9);

        // Again: the tracks are not added twice. Toggling brings the picture back before the end.
        assert!(f.player.toggle_motion().unwrap());
        wait_for(5, "motion on", || f.player.state().motion);
        assert_eq!(prop(&f, "track-list/count"), tracks_after_first);
        assert!((number(&f, "video-zoom") - zoom).abs() < 1e-9);
        assert_eq!(prop(&f, "video-rotate"), rotate);
        assert!(!f.player.toggle_motion().unwrap());
        assert_picture_back(&f, &vid);
        assert_eq!(f.player.image_view(), view);

        // A third time to the end, still the same tracks, and nothing was heard of any of it.
        assert!(f.player.play_motion().unwrap());
        assert!(
            f.player.play_motion().unwrap(),
            "playing already is not a refusal"
        );
        let began = Instant::now();
        let furthest = watch_clip(&f, 1);
        assert!(
            furthest > 0.5,
            "the clip got to {furthest} in {:?}",
            began.elapsed()
        );
        assert_picture_back(&f, &vid);
        assert_eq!(prop(&f, "track-list/count"), tracks_after_first);
        // The picture's own tracks are what the listener knows; stopping again does nothing.
        f.player.stop_motion().unwrap();
        assert_eq!(f.rec.loaded.lock().unwrap()[0].tracks, tracks_of_photo);
        f.player.shutdown();
    });
}

#[test]
fn a_clip_does_not_sound_while_a_tv_holds_the_player_back() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let photo = google_photo(dir.path(), "a.jpg");
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &photo);
        f.player.set_waiting(true);
        assert!(f.player.play_motion().unwrap());
        assert_eq!(prop(&f, "pause"), "yes");
        f.player.stop_motion().unwrap();
        wait_for(5, "the picture back", || !f.player.state().motion);
        assert_eq!(prop(&f, "pause"), "yes");
        // Once the TV is done the clip plays as ever.
        f.player.set_waiting(false);
        assert!(f.player.play_motion().unwrap());
        wait_for(5, "the clip runs", || prop(&f, "pause") == "no");
        f.player.shutdown();
    });
}

#[test]
fn another_file_or_a_sphere_ends_the_clip_and_leaves_nothing_behind() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let photo = google_photo(dir.path(), "a.jpg");
        write(dir.path(), "b.jpg", STILL);
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &photo);

        // A 360 view takes the screen back, and a picture in it has no clip to offer.
        assert!(f.player.play_motion().unwrap());
        f.player
            .set_projection(Some(ProjectionOverride::Equirectangular {
                stereo: StereoLayout::Mono,
            }))
            .unwrap();
        assert!(!f.player.state().motion);
        assert_eq!(prop(&f, "keep-open"), "no");
        assert_eq!(prop(&f, "aid"), "no");
        assert!(!f.player.motion_available());
        assert!(!f.player.play_motion().unwrap());
        f.player.set_projection(None).unwrap();
        assert!(f.player.motion_available());

        // Stepping on while it plays loads the next picture with the options of a still.
        assert!(f.player.play_motion().unwrap());
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "second file", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        let second = f.rec.loaded.lock().unwrap()[1].clone();
        assert!(second.path.ends_with("b.jpg"));
        assert!(second.image.is_some_and(|i| !i.motion));
        assert!(!f.player.state().motion);
        assert!(!f.player.motion_available());
        assert!(!f.player.play_motion().unwrap());
        wait_for(5, "options of a still", || prop(&f, "keep-open") == "no");
        assert_eq!(prop(&f, "aid"), "no");
        assert!(f.rec.eof.lock().unwrap().is_empty());
        assert!(f.rec.errors.lock().unwrap().is_empty());
        f.player.shutdown();
    });
}

#[test]
fn a_live_photo_plays_the_movie_beside_it_and_stepping_skips_that_movie() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let one = live_photo(dir.path(), "IMG_0001", ID);
        let two = write(dir.path(), "IMG_0002.jpg", STILL);
        // The movie of the third does not name the photo's identifier: it is a video of its own.
        let three = live_photo(
            dir.path(),
            "IMG_0003",
            b"6E8C1A2B-3D4F-4A5B-8C7D-9E0F1A2B3C4E",
        );
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);

        let info = open_wait(&f, &one);
        assert!(info.image.is_some_and(|i| i.motion));
        let vid = prop(&f, "vid");
        assert!(f.player.play_motion().unwrap());
        let began = Instant::now();
        let furthest = watch_clip(&f, 1);
        assert!(
            furthest > 0.5,
            "the clip got to {furthest} in {:?}",
            began.elapsed()
        );
        assert_picture_back(&f, &vid);

        let path_is = |name: &str| f.player.state().path.is_some_and(|p| p.ends_with(name));
        let step = |forward: bool, name: &str, loads: usize| {
            let moved = if forward {
                f.player.next_in_folder()
            } else {
                f.player.previous_in_folder()
            };
            assert!(moved.unwrap());
            wait_for(20, name, || f.rec.loaded.lock().unwrap().len() == loads);
            assert!(path_is(name), "{:?}", f.player.state().path);
        };
        step(true, "IMG_0002.jpg", 2);
        assert!(
            !f.rec.loaded.lock().unwrap()[1]
                .image
                .as_ref()
                .unwrap()
                .motion
        );
        step(true, "IMG_0003.jpg", 3);
        step(true, "IMG_0003.mov", 4);
        assert_eq!(f.rec.loaded.lock().unwrap()[3].kind, MediaKind::Video);
        step(false, "IMG_0003.jpg", 5);
        step(false, "IMG_0002.jpg", 6);
        step(false, "IMG_0001.jpg", 7);
        let _ = (&two, &three);

        // What was found stays with the playlist, which still lists the movie.
        let playlist = f.player.playlist().unwrap();
        let movie = dir.path().join("IMG_0001.mov");
        assert!(playlist.items().iter().any(|p| p.ends_with("IMG_0001.mov")));
        assert_eq!(playlist.remembered_clip(&movie), Some(true));
        assert_eq!(
            playlist.remembered_clip(&dir.path().join("IMG_0003.mov")),
            Some(false)
        );

        // Opening the movie itself plays it as a video, and stepping from it works.
        let opened = open_wait(&f, &movie);
        assert_eq!(opened.kind, MediaKind::Video);
        f.player
            .set_selection(&[one.clone(), movie.clone(), two.clone(), three.clone()])
            .unwrap();
        step(true, "IMG_0002.jpg", 9);
        step(false, "IMG_0001.jpg", 10);
        f.player.shutdown();
    });
}
