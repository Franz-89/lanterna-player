//! A picture must stay on screen after the refresh seek that a turn makes. FFmpeg's `jpeg_mpf`
//! demuxer (every JPEG with an index of pictures: phones, Ultra HDR, many cameras) cannot seek:
//! mpv's seek hits the end, playback finishes and the window goes black.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::common::mpv::run_mpv;
use crate::image::{make_bmp, make_gif, make_ico_two_sizes, make_png};
use crate::support::*;
use crate::ultra_hdr::{Announce, Numbers, Photo, build};
use lanterna_core::{HdrScreen, MediaInfo, ProjectionOverride, StereoLayout};

const SCREEN: HdrScreen = HdrScreen {
    white_nits: 100.0,
    peak_nits: 400.0,
};

fn prop(f: &Fixture, name: &str) -> String {
    f.player.mpv_property(name).unwrap_or_default()
}

/// A picture is on screen: mpv is not idle, has not reached the end, and has video parameters.
fn has_picture(f: &Fixture) -> bool {
    prop(f, "idle-active") == "no"
        && prop(f, "eof-reached") != "yes"
        && !prop(f, "video-params/w").is_empty()
}

/// The picture is there now and stays for half a second (a seek that fails ends playback a moment
/// after it was asked for).
fn stays(f: &Fixture, what: &str) {
    let until = Instant::now() + Duration::from_millis(600);
    wait_for(10, what, || has_picture(f));
    while Instant::now() < until {
        assert!(has_picture(f), "{what}: the picture is gone");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn open_wait(f: &Fixture, path: &Path) -> MediaInfo {
    let before = f.rec.loaded.lock().unwrap().len();
    f.player.open(path).unwrap();
    wait_for(20, "file loaded", || {
        f.rec.loaded.lock().unwrap().len() > before
    });
    f.rec.loaded.lock().unwrap().last().unwrap().clone()
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn photo(announce: Announce) -> Vec<u8> {
    let mut photo = Photo::flat(
        188,
        255,
        Numbers::Xmp {
            min: 0.0,
            max: 2.0,
            capacity_min: 0.0,
            capacity_max: 2.0,
        },
    );
    photo.announce = announce;
    build(&photo)
}

fn plain_jpeg() -> Vec<u8> {
    let data: Vec<u8> = (0..32 * 24 * 3).map(|i| (i % 251) as u8).collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
        .encode(&data, 32, 24, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

#[test]
fn rotation_keeps_a_picture_on_screen_for_every_still_format() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let mut files = vec![
            (
                "png",
                write(dir.path(), "a.png", &make_png(40, 30, [9, 80, 200])),
            ),
            (
                "bmp",
                write(dir.path(), "a.bmp", &make_bmp(40, 30, [9, 80, 200])),
            ),
            ("gif", write(dir.path(), "a.gif", &make_gif(1, 10, None))),
            ("jpeg", write(dir.path(), "a.jpg", &plain_jpeg())),
            (
                "jpeg with an index",
                write(dir.path(), "b.jpg", &photo(Announce::Mpf)),
            ),
            (
                "jpeg with a directory",
                write(dir.path(), "c.jpg", &photo(Announce::Directory)),
            ),
        ];
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/image");
        for name in ["motion-live.jpg", "motion-still.jpg", "still.jxl"] {
            files.push((
                name,
                write(
                    dir.path(),
                    name,
                    &std::fs::read(fixtures.join(name)).unwrap(),
                ),
            ));
        }
        if let Some(samples) = std::env::var_os("LANTERNA_SAMPLES") {
            for entry in std::fs::read_dir(samples).into_iter().flatten().flatten() {
                let path = entry.path();
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                if ["jpg", "jpeg", "png", "webp", "avif", "heic", "tif", "tiff"].contains(&ext) {
                    let name = path.file_name().unwrap().to_string_lossy().into_owned();
                    let copy = write(
                        dir.path(),
                        &format!("s-{name}"),
                        &std::fs::read(&path).unwrap(),
                    );
                    files.push(("a sample", copy));
                }
            }
        }
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let mut failed = Vec::new();
        for (what, path) in &files {
            open_wait(&f, path);
            let mut broke = None;
            for (step, degrees) in [
                ("opened", None),
                ("turned 90", Some(90)),
                ("turned back", Some(0)),
            ] {
                if let Some(d) = degrees {
                    f.player.set_rotation(d).unwrap();
                }
                let until = Instant::now() + Duration::from_millis(700);
                let mut now = has_picture(&f);
                while now && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(50));
                    now = has_picture(&f);
                }
                if !now {
                    broke = Some(step);
                    break;
                }
            }
            if let Some(step) = broke {
                failed.push(format!("{what} ({}): gone once {step}", path.display()));
                // The next file must not depend on this one.
                f.player.open(path).ok();
            }
        }
        assert!(failed.is_empty(), "no picture on screen: {failed:#?}");
        f.player.shutdown();
    });
}

#[test]
fn rotation_real_phone_photo_with_a_gain_map_keeps_its_picture() {
    let Some(dir) = std::env::var_os("LANTERNA_HDR_SAMPLES") else {
        eprintln!("SKIPPED: LANTERNA_HDR_SAMPLES not set");
        return;
    };
    let source = PathBuf::from(dir).join("apple_gainmap_new.jpg");
    if !source.is_file() {
        eprintln!("SKIPPED: apple_gainmap_new.jpg missing");
        return;
    }
    run_mpv(120, move |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "a.jpg", &std::fs::read(&source).unwrap());
        let other = write(dir.path(), "b.png", &make_png(40, 30, [1, 2, 3]));
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        stays(&f, "opened");
        // The first picture, not the gain map, and nothing else to choose from.
        assert_eq!(prop(&f, "track-list/count"), "1");
        let (w, h) = (prop(&f, "video-params/w"), prop(&f, "video-params/h"));
        for degrees in [90, 180, 0, 270, 0] {
            f.player.set_rotation(degrees).unwrap();
            stays(&f, &format!("turned to {degrees}"));
            assert_eq!(prop(&f, "track-list/count"), "1");
        }
        assert_eq!(
            (prop(&f, "video-params/w"), prop(&f, "video-params/h")),
            (w.clone(), h.clone())
        );
        f.player.zoom_image(2.0, None).unwrap();
        stays(&f, "zoomed");
        f.player.set_rotation(90).unwrap();
        stays(&f, "turned while zoomed");
        f.player
            .set_projection(Some(ProjectionOverride::Equirectangular {
                stereo: StereoLayout::Mono,
            }))
            .unwrap();
        stays(&f, "as a 360 view");
        f.player.set_projection(None).unwrap();
        stays(&f, "flat again");
        f.player.set_rotation(0).unwrap();
        f.player.set_hdr_screen(Some(SCREEN)).unwrap();
        wait_for(30, "the HDR rendering", || {
            prop(&f, "video-params/gamma") == "pq"
        });
        stays(&f, "in HDR");
        f.player.set_rotation(90).unwrap();
        stays(&f, "turned in HDR");
        f.player.set_hdr_screen(None).unwrap();
        wait_for(30, "the photo again", || {
            prop(&f, "video-params/gamma") != "pq"
        });
        stays(&f, "out of HDR");
        f.player.set_rotation(0).unwrap();
        stays(&f, "turned back");
        // Another format is not affected by what the photo was opened with.
        open_wait(&f, &other);
        assert_ne!(prop(&f, "file-format"), "jpeg_pipe");
        f.player.set_rotation(90).unwrap();
        stays(&f, "a PNG after it");
        open_wait(&f, &path);
        stays(&f, "back at the photo");
        f.player.shutdown();
    });
}

#[test]
fn rotation_keeps_an_icon_and_a_cursor_on_screen() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let ico = write(dir.path(), "a.ico", &make_ico_two_sizes(16, 16, 32, 32));
        let cur = write(
            dir.path(),
            "a.cur",
            &std::fs::read(
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/image/pointer.cur"),
            )
            .unwrap(),
        );
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        for path in [&ico, &cur] {
            open_wait(&f, path);
            stays(&f, "opened");
            f.player.set_rotation(90).unwrap();
            stays(&f, "turned");
            f.player.set_rotation(0).unwrap();
            stays(&f, "turned back");
        }
        f.player.shutdown();
    });
}
