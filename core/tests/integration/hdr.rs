//! Photos with a gain map against the real libmpv: the picture is shown as it is, takes its HDR
//! rendering in place on a screen that shows HDR, and gets its own picture back when the screen
//! goes. Nothing happens on a screen without HDR.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::common::mpv::run_mpv;
use crate::support::*;
use crate::ultra_hdr::{Numbers, Photo, build};
use lanterna_core::{HdrScreen, ImageFormat, MediaInfo, MediaKind};

const CLIP: &[u8] = include_bytes!("../fixtures/image/motion-clip.mov");
const PLAIN: &[u8] = include_bytes!("../fixtures/image/motion-still.jpg");
const SCREEN: HdrScreen = HdrScreen {
    white_nits: 100.0,
    peak_nits: 400.0,
};

fn numbers() -> Numbers {
    Numbers::Xmp {
        min: 0.0,
        max: 2.0,
        capacity_min: 0.0,
        capacity_max: 2.0,
    }
}

fn photo_file(dir: &Path, name: &str, tweak: impl FnOnce(&mut Photo)) -> PathBuf {
    let mut photo = Photo::flat(188, 255, numbers());
    tweak(&mut photo);
    let path = dir.join(name);
    std::fs::write(&path, build(&photo)).unwrap();
    path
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

fn is_hdr_shown(f: &Fixture) -> bool {
    prop(f, "video-params/gamma") == "pq"
}

/// What the picture on screen is made of, for comparing before and after a swap.
fn view(f: &Fixture) -> (Option<lanterna_core::ImageViewState>, f64, f64, f64) {
    (
        f.player.image_view(),
        number(f, "video-zoom"),
        number(f, "video-pan-x"),
        number(f, "video-pan-y"),
    )
}

fn rendered_files(f: &Fixture) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![f.data.path().to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && name.contains("-hdr-")
            {
                found.push(name.to_owned());
            }
        }
    }
    found.sort();
    found
}

#[test]
fn a_photo_with_a_gain_map_is_never_changed_on_a_screen_without_hdr() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = photo_file(dir.path(), "a.jpg", |_| {});
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let info = open_wait(&f, &path);
        assert_eq!(info.kind, MediaKind::Image);
        let details = info.image.as_ref().unwrap();
        assert_eq!(details.format, Some(ImageFormat::Jpeg));
        assert!(details.hdr);
        assert!(f.player.hdr_screen().is_none());
        // No screen, and a screen with less than 10% above white, are the same.
        f.player
            .set_hdr_screen(Some(HdrScreen {
                white_nits: 80.0,
                peak_nits: 85.0,
            }))
            .unwrap();
        assert!(f.player.hdr_screen().is_none());
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!is_hdr_shown(&f));
        assert_eq!(number(&f, "track-list/count"), 1.0);
        assert!(f.rec.hdr_changes.lock().unwrap().is_empty());
        assert!(rendered_files(&f).is_empty());
        f.player.shutdown();
    });
}

#[test]
fn a_screen_with_hdr_swaps_the_picture_in_place_and_none_swaps_it_back() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = photo_file(dir.path(), "a.jpg", |_| {});
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let info = open_wait(&f, &path);
        let fitted = number(&f, "video-zoom");
        f.player.zoom_image(2.0, None).unwrap();
        // A small picture is not at zoom 0 when it fits: the value has to move by one doubling.
        wait_for(20, "zoom applied", || {
            (number(&f, "video-zoom") - fitted - 1.0).abs() < 1e-6
        });
        // The pan follows the zoom a moment later: compare views only once it stopped moving.
        let mut last = view(&f);
        wait_for(5, "the view to settle", || {
            std::thread::sleep(Duration::from_millis(100));
            let now = view(&f);
            std::mem::replace(&mut last, now) == now
        });
        let original_vid = prop(&f, "vid");
        let before = view(&f);
        let loaded = f.rec.loaded.lock().unwrap().len();
        let tracks = f.rec.tracks_changed.lock().unwrap().len();

        f.player.set_hdr_screen(Some(SCREEN)).unwrap();
        wait_for(30, "the HDR rendering on screen", || is_hdr_shown(&f));
        assert_eq!(prop(&f, "video-params/primaries"), "bt.2020");
        eprintln!(
            "max-cll {:?} max-luma {:?}",
            prop(&f, "video-params/max-cll"),
            prop(&f, "video-params/max-luma")
        );
        wait_for(5, "the rendering and the picture's own track only", || {
            number(&f, "track-list/count") == 2.0
        });
        wait_for(5, "the listener told", || {
            *f.rec.hdr_changes.lock().unwrap() == [true]
        });
        assert_eq!(view(&f), before, "zoom and pan stay");
        assert_ne!(prop(&f, "vid"), original_vid);
        assert_eq!(f.rec.loaded.lock().unwrap().len(), loaded, "no new load");
        assert_eq!(f.rec.tracks_changed.lock().unwrap().len(), tracks);
        assert!(f.rec.eof.lock().unwrap().is_empty());
        assert!(f.rec.errors.lock().unwrap().is_empty());
        assert_eq!(f.rec.loaded.lock().unwrap()[0].tracks, info.tracks);
        assert_eq!(rendered_files(&f), ["picture-1-hdr-100-400.png"]);

        // The same screen again changes nothing; none gives the picture back.
        f.player.set_hdr_screen(Some(SCREEN)).unwrap();
        f.player.set_hdr_screen(None).unwrap();
        wait_for(10, "the picture's own track back", || !is_hdr_shown(&f));
        assert_eq!(prop(&f, "vid"), original_vid);
        wait_for(5, "the rendering removed", || {
            number(&f, "track-list/count") == 1.0
        });
        wait_for(5, "the listener told", || {
            *f.rec.hdr_changes.lock().unwrap() == [true, false]
        });
        assert_eq!(view(&f), before);

        // A new screen makes it again, from the file already made when it is the same.
        f.player.set_hdr_screen(Some(SCREEN)).unwrap();
        wait_for(30, "the rendering again", || is_hdr_shown(&f));
        assert_eq!(rendered_files(&f).len(), 1);
        f.player.shutdown();
    });
}

#[test]
fn another_screen_makes_another_rendering_that_replaces_the_first() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = photo_file(dir.path(), "a.jpg", |_| {});
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        f.player.set_hdr_screen(Some(SCREEN)).unwrap();
        wait_for(30, "the first rendering", || is_hdr_shown(&f));
        f.player
            .set_hdr_screen(Some(HdrScreen {
                white_nits: 200.0,
                peak_nits: 1000.0,
            }))
            .unwrap();
        wait_for(30, "the second rendering", || {
            rendered_files(&f).len() == 2 && *f.rec.hdr_changes.lock().unwrap() == [true, true]
        });
        // The colours are unavailable for a moment after the track changed.
        wait_for(20, "the second rendering on screen", || is_hdr_shown(&f));
        wait_for(5, "one rendering only", || {
            number(&f, "track-list/count") == 2.0
        });
        // Small changes of the numbers are the same screen.
        f.player
            .set_hdr_screen(Some(HdrScreen {
                white_nits: 203.0,
                peak_nits: 1020.0,
            }))
            .unwrap();
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(rendered_files(&f).len(), 2);
        f.player.shutdown();
    });
}

#[test]
fn another_file_opened_while_the_rendering_is_made_gets_no_late_swap() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = photo_file(dir.path(), "a.jpg", |_| {});
        let plain = dir.path().join("b.jpg");
        std::fs::write(&plain, PLAIN).unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        for _ in 0..4 {
            open_wait(&f, &path);
            f.player.set_hdr_screen(Some(SCREEN)).unwrap();
            let info = open_wait(&f, &plain);
            assert!(!info.image.as_ref().unwrap().hdr);
            std::thread::sleep(Duration::from_millis(600));
            assert!(!is_hdr_shown(&f), "a late swap");
            assert_eq!(number(&f, "track-list/count"), 1.0);
            f.player.set_hdr_screen(None).unwrap();
        }
        assert!(f.rec.errors.lock().unwrap().is_empty());
        f.player.shutdown();
    });
}

#[test]
fn the_rendering_is_turned_like_the_picture_it_replaces() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = photo_file(dir.path(), "a.jpg", |p| p.orientation = 6);
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let info = open_wait(&f, &path);
        assert_eq!(info.video_rotation, 90);
        let (rotation, fit) = (f.player.source_rotation().unwrap(), f.player.image_view());
        let before = (prop(&f, "video-params/rotate"), prop(&f, "video-params/dw"));
        assert_eq!(rotation, 90);
        f.player.set_hdr_screen(Some(SCREEN)).unwrap();
        wait_for(30, "the HDR rendering on screen", || is_hdr_shown(&f));
        assert_eq!(f.player.source_rotation().unwrap(), 90);
        assert_eq!(
            (prop(&f, "video-params/rotate"), prop(&f, "video-params/dw")),
            before
        );
        assert_eq!(f.player.image_view(), fit);
        f.player.shutdown();
    });
}

#[test]
fn a_motion_photo_with_a_gain_map_plays_its_clip_and_gets_the_right_picture_back() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = photo_file(dir.path(), "a.jpg", |p| {
            p.trailer = CLIP.to_vec();
            p.primary_attributes = format!(
                "GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"{}\"",
                CLIP.len()
            );
        });
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let info = open_wait(&f, &path);
        let details = info.image.as_ref().unwrap();
        assert!(details.hdr && details.motion);
        let original_vid = prop(&f, "vid");

        f.player.set_hdr_screen(Some(SCREEN)).unwrap();
        wait_for(30, "the HDR rendering on screen", || is_hdr_shown(&f));
        let rendering_vid = prop(&f, "vid");
        assert!(f.player.play_motion().unwrap());
        wait_for(15, "the clip to end", || !f.player.state().motion);
        wait_for(5, "the rendering back", || {
            prop(&f, "vid") == rendering_vid && is_hdr_shown(&f)
        });

        // The screen goes while the clip plays: the picture's own track comes back after it.
        assert!(f.player.play_motion().unwrap());
        f.player.set_hdr_screen(None).unwrap();
        wait_for(15, "the clip to end", || !f.player.state().motion);
        wait_for(10, "the picture's own track", || {
            prop(&f, "vid") == original_vid && !is_hdr_shown(&f)
        });
        // And a screen again, once the clip is not on screen.
        f.player.set_hdr_screen(Some(SCREEN)).unwrap();
        wait_for(30, "the HDR rendering again", || is_hdr_shown(&f));
        assert!(f.rec.errors.lock().unwrap().is_empty());
        f.player.shutdown();
    });
}

#[test]
fn a_screenshot_of_the_hdr_rendering_is_the_same_picture_as_without() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = photo_file(dir.path(), "a.jpg", |_| {});
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        let plain = dir.path().join("plain.png");
        f.player.screenshot(&plain).unwrap();
        f.player.set_hdr_screen(Some(SCREEN)).unwrap();
        wait_for(30, "the HDR rendering on screen", || is_hdr_shown(&f));
        let rendering_vid = prop(&f, "vid");
        let shot = dir.path().join("hdr.png");
        f.player.screenshot(&shot).unwrap();
        // The HDR rendering is back on screen once the capture is written.
        assert_eq!(prop(&f, "vid"), rendering_vid);
        wait_for(5, "the HDR rendering back", || is_hdr_shown(&f));
        let read = |p: &Path| {
            let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(p).unwrap()))
                .read_info()
                .unwrap();
            let info = r.info().clone();
            let mut data = vec![0; r.output_buffer_size().unwrap()];
            r.next_frame(&mut data).unwrap();
            (info.width, info.height, info.bit_depth, data)
        };
        let (a, b) = (read(&plain), read(&shot));
        eprintln!("plain {:?}, hdr {:?}", (a.0, a.1, a.2), (b.0, b.1, b.2));
        assert_eq!((a.0, a.1), (b.0, b.1));
        assert_eq!(a.2, b.2, "same bit depth");
        let mid = |d: &(u32, u32, png::BitDepth, Vec<u8>)| {
            let bytes = d.3.len() / (d.0 * d.1) as usize;
            let at = ((d.1 / 2 * d.0 + d.0 / 2) as usize) * bytes;
            d.3[at..at + 3].to_vec()
        };
        eprintln!("middle pixel plain {:?}, hdr {:?}", mid(&a), mid(&b));
        assert_eq!(mid(&a), mid(&b));
        f.player.shutdown();
    });
}

#[test]
#[ignore = "needs LANTERNA_HDR_SAMPLES"]
fn a_real_apple_photo_takes_its_hdr_rendering() {
    let Some(folder) = std::env::var_os("LANTERNA_HDR_SAMPLES") else {
        return;
    };
    run_mpv(90, move |dll| {
        let path = PathBuf::from(folder).join("apple_gainmap_new.jpg");
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let info = open_wait(&f, &path);
        assert!(info.image.as_ref().unwrap().hdr);
        f.player.set_hdr_screen(Some(SCREEN)).unwrap();
        wait_for(30, "the HDR rendering on screen", || is_hdr_shown(&f));
        assert_eq!(prop(&f, "video-params/primaries"), "bt.2020");
        f.player.shutdown();
    });
}
