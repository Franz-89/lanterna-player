//! Photos with a gain map against the real libmpv: the picture is shown as it is, takes its HDR
//! rendering in place on a screen that shows HDR, and gets its own picture back when the screen
//! goes. Nothing happens on a screen without HDR. The photos are JPEG and HEIC.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::common::mpv::run_mpv;
use crate::heif_files::{GainMap, Headroom, STORED, Turned, gain_map_heif};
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

/// The nits of a 16 bit PQ code.
fn nits_of(code: u16) -> f64 {
    let (m1, m2) = (0.159_301_757_812_5f64, 78.843_75f64);
    let (c1, c2, c3) = (0.835_937_5f64, 18.851_562_5f64, 18.687_5f64);
    let e = (f64::from(code) / 65_535.0).powf(1.0 / m2);
    10_000.0 * ((e - c1).max(0.0) / (c2 - c3 * e)).powf(1.0 / m1)
}

/// The linear BT.2020 light (1 = SDR white) of an sRGB pixel.
fn bt2020_of(rgb: [u8; 3]) -> [f64; 3] {
    let l = rgb.map(|v| {
        let v = f64::from(v) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    [
        [0.6274, 0.3293, 0.0433],
        [0.0691, 0.9195, 0.0114],
        [0.0164, 0.0880, 0.8956],
    ]
    .map(|row| row[0] * l[0] + row[1] * l[1] + row[2] * l[2])
}

/// The rendering in the cache: its size, its EXIF and the light of the pixel at `(x, y)`.
struct Rendering {
    size: (u32, u32),
    exif: Option<Vec<u8>>,
    data: Vec<u8>,
}

impl Rendering {
    fn nits(&self, x: u32, y: u32) -> [f64; 3] {
        let at = ((y * self.size.0 + x) * 6) as usize;
        std::array::from_fn(|c| {
            nits_of(u16::from_be_bytes([
                self.data[at + c * 2],
                self.data[at + c * 2 + 1],
            ]))
        })
    }
}

fn rendering(f: &Fixture) -> Rendering {
    let name = rendered_files(f).remove(0);
    let mut stack = vec![f.data.path().to_path_buf()];
    let path = loop {
        let dir = stack.pop().expect("the rendering");
        if dir.join(&name).is_file() {
            break dir.join(&name);
        }
        stack.extend(
            std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir()),
        );
    };
    let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let info = reader.info();
    assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
    let exif = info.exif_metadata.as_ref().map(|e| e.to_vec());
    let size = (info.width, info.height);
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut data).unwrap();
    Rendering { size, exif, data }
}

fn shot(f: &Fixture, path: &Path) -> image::RgbImage {
    f.player.screenshot(path).unwrap();
    image::open(path).unwrap().into_rgb8()
}

/// The largest difference between two pictures of the same size.
fn difference(a: &image::RgbImage, b: &image::RgbImage) -> u8 {
    assert_eq!(a.dimensions(), b.dimensions());
    a.as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0)
}

/// What says how the picture on screen is turned and how large it is, once mpv knows it.
fn geometry(f: &Fixture) -> [String; 4] {
    let names = ["dw", "dh", "rotate", "primaries"];
    names.map(|n| prop(f, &format!("video-out-params/{n}")))
}

/// A HEIC with a gain map takes its HDR rendering on an HDR screen and gives its picture back.
fn check_heic(dll: &Path, tiles: bool, turned: Turned, map: GainMap) {
    let what = format!("tiles {tiles}, {turned:?}, {map:?}");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.heic");
    std::fs::write(&path, gain_map_heif(tiles, turned, map)).unwrap();
    let f = start(dll, |_| {});
    f.player.simulate_viewport(1000.0, 800.0);
    let info = open_wait(&f, &path);
    let details = info.image.as_ref().unwrap();
    assert_eq!(details.format, Some(ImageFormat::Heif), "{what}");
    assert!(details.hdr, "{what}");
    wait_for(20, "the picture on screen", || {
        !prop(&f, "video-out-params/dw").is_empty()
    });
    let original_vid = prop(&f, "vid");
    let has_turn_filter = || prop(&f, "vf").contains("lanterna-turn");
    assert_eq!(has_turn_filter(), tiles, "{what}");
    let before = geometry(&f);
    let rotation = f.player.source_rotation().unwrap();
    let view = f.player.image_view();
    let plain = shot(&f, &dir.path().join("plain.png"));

    f.player.set_hdr_screen(Some(SCREEN)).unwrap();
    wait_for(30, "the HDR rendering on screen", || is_hdr_shown(&f));
    assert_eq!(prop(&f, "video-params/primaries"), "bt.2020", "{what}");
    wait_for(5, "no turn filter over the rendering", || {
        !has_turn_filter()
    });
    wait_for(5, "the size and turn of the picture", || {
        geometry(&f)[..3] == before[..3]
    });
    assert_eq!(f.player.source_rotation().unwrap(), rotation, "{what}");
    assert_eq!(f.player.image_view(), view, "{what}");

    // Pixels as stored: the orientation travels in the EXIF block.
    let r = rendering(&f);
    assert_eq!(r.size, STORED, "{what}");
    assert_eq!(r.exif.is_some(), turned.left_turns != 0, "{what}");
    let stored = Turned {
        left_turns: 0,
        mirror: None,
    }
    .seen();
    // The dark half of the map is on the left of the stored picture: a gain of 1. The bright half
    // has all the headroom of the screen, 4.
    for (x, gain) in [(150, 1.0), (450, 1.0), (750, 4.0), (1050, 4.0)] {
        for y in [150, 650] {
            let expected = bt2020_of(stored.get_pixel(x, y).0).map(|l| l * gain * 100.0);
            let got = r.nits(x, y);
            for c in 0..3 {
                assert!(
                    (got[c] - expected[c]).abs() < expected[c] * 0.08 + 2.0,
                    "{what}: at {x},{y} {got:?} against {expected:?}"
                );
            }
        }
    }

    // A screenshot is the SDR picture, and the rendering stays.
    let rendering_vid = prop(&f, "vid");
    let while_hdr = shot(&f, &dir.path().join("hdr.png"));
    assert!(difference(&plain, &while_hdr) <= 1, "{what}: screenshot");
    assert_eq!(prop(&f, "vid"), rendering_vid, "{what}");
    wait_for(10, "the rendering after the screenshot", || {
        is_hdr_shown(&f) && !has_turn_filter() && geometry(&f)[..3] == before[..3]
    });

    f.player.set_hdr_screen(None).unwrap();
    wait_for(10, "the picture's own track back", || {
        prop(&f, "vid") == original_vid && has_turn_filter() == tiles && geometry(&f) == before
    });
    let after = shot(&f, &dir.path().join("after.png"));
    assert!(difference(&plain, &after) <= 1, "{what}: after");
    assert!(f.rec.errors.lock().unwrap().is_empty());
    f.player.shutdown();
}

const RIGHT: Turned = Turned {
    left_turns: 3,
    mirror: None,
};

#[test]
fn a_heic_in_tiles_takes_its_hdr_rendering() {
    run_mpv(120, |dll| check_heic(&dll, true, RIGHT, GainMap::default()));
}

#[test]
fn a_whole_heic_takes_its_hdr_rendering() {
    run_mpv(120, |dll| {
        let map = GainMap {
            headroom: Headroom::MakerNote,
            ..GainMap::default()
        };
        check_heic(&dll, false, RIGHT, map);
    });
}

#[test]
fn a_mirrored_heic_takes_its_hdr_rendering() {
    run_mpv(180, |dll| {
        let mirrored = Turned {
            left_turns: 1,
            mirror: Some(1),
        };
        check_heic(&dll, false, mirrored, GainMap::default());
        check_heic(&dll, true, mirrored, GainMap::default());
    });
}

#[test]
fn a_heic_with_a_gain_map_in_tiles_takes_its_hdr_rendering() {
    run_mpv(120, |dll| {
        let map = GainMap {
            grid: true,
            ..GainMap::default()
        };
        check_heic(&dll, true, RIGHT, map);
    });
}

#[test]
fn a_turn_made_on_the_hdr_rendering_stays_on_the_picture() {
    run_mpv(120, |dll| {
        for tiles in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("a.heic");
            std::fs::write(&path, gain_map_heif(tiles, RIGHT, GainMap::default())).unwrap();
            let f = start(&dll, |_| {});
            f.player.simulate_viewport(1000.0, 800.0);
            open_wait(&f, &path);
            wait_for(20, "the picture on screen", || {
                !prop(&f, "video-out-params/dw").is_empty()
            });
            // How the picture is seen after one turn to the right.
            let turned = Turned {
                left_turns: 2,
                mirror: None,
            };
            f.player.set_hdr_screen(Some(SCREEN)).unwrap();
            wait_for(30, "the HDR rendering on screen", || is_hdr_shown(&f));
            f.player.set_rotation(90).unwrap();
            wait_for(10, "the turn", || {
                prop(&f, "video-params/rotate") == "180" && is_hdr_shown(&f)
            });
            f.player.set_hdr_screen(None).unwrap();
            let expected = turned.seen();
            wait_for(10, "the picture's own track back, turned", || {
                !is_hdr_shown(&f)
                    && prop(&f, "vf").contains("lanterna-turn") == tiles
                    && prop(&f, "video-out-params/dw") == expected.width().to_string()
            });
            let seen = shot(&f, &dir.path().join("turned.png"));
            assert_eq!(seen.dimensions(), expected.dimensions(), "tiles {tiles}");
            for (x, y) in [(150, 150), (750, 150), (150, 650), (1050, 450)] {
                let (a, b) = (seen.get_pixel(x, y).0, expected.get_pixel(x, y).0);
                assert!(
                    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 8),
                    "tiles {tiles} at {x},{y}: {a:?} against {b:?}"
                );
            }
            // And over to HDR again with the turn.
            f.player.set_hdr_screen(Some(SCREEN)).unwrap();
            wait_for(30, "the rendering again", || {
                is_hdr_shown(&f)
                    && !prop(&f, "vf").contains("lanterna-turn")
                    && prop(&f, "video-params/rotate") == "180"
            });
            f.player.shutdown();
        }
    });
}

/// Real iPhone photos (somebody else's data, never copied into the repository).
#[test]
#[ignore = "needs LANTERNA_HDR_SAMPLES"]
fn real_heic_photos_take_their_hdr_rendering() {
    let Some(folder) = std::env::var_os("LANTERNA_HDR_SAMPLES") else {
        return;
    };
    run_mpv(400, move |dll| {
        // The other photo has a gain map but no headroom for it: tag 0x30 of the MakerNote is not
        // there, and its XMP gives none.
        for (name, hdr) in [("ex-iphone13promax.HEIC", true), ("ph-pug.heic", false)] {
            let path = PathBuf::from(&folder).join("telefoni").join(name);
            let dir = tempfile::tempdir().unwrap();
            let f = start(&dll, |_| {});
            f.player.simulate_viewport(1000.0, 800.0);
            let info = open_wait(&f, &path);
            assert_eq!(info.image.as_ref().unwrap().hdr, hdr, "{name}");
            if !hdr {
                f.player.shutdown();
                continue;
            }
            wait_for(20, "the picture on screen", || {
                !prop(&f, "video-out-params/dw").is_empty()
            });
            let before = geometry(&f);
            let plain = shot(&f, &dir.path().join("plain.png"));
            let began = std::time::Instant::now();
            f.player.set_hdr_screen(Some(SCREEN)).unwrap();
            wait_for(120, "the HDR rendering on screen", || is_hdr_shown(&f));
            eprintln!("{name}: on screen after {:?}", began.elapsed());
            wait_for(10, "the size and turn of the picture", || {
                geometry(&f)[..3] == before[..3]
            });
            let while_hdr = shot(&f, &dir.path().join("hdr.png"));
            assert!(difference(&plain, &while_hdr) <= 1, "{name}: screenshot");
            let r = rendering(&f);
            eprintln!("{name}: rendering {:?}", r.size);
            f.player.set_hdr_screen(None).unwrap();
            wait_for(20, "the picture back", || geometry(&f) == before);
            f.player.shutdown();
        }
    });
}
