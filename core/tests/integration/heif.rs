//! HEIC and AVIF pictures that their file turns and mirrors (`irot`, `imir`), against the real libmpv.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::common::mpv::run_mpv;
use crate::common::poll::poll_until;
use crate::heif_files::{Codec, Turned, coloured_heif, heif};
use crate::icc;
use crate::support::*;
use image::ImageDecoder;
use lanterna_core::EditSave;
use lanterna_core::image::edit::Adjustments;

fn prop(f: &Fixture, name: &str) -> String {
    f.player.mpv_property(name).unwrap_or_default()
}

/// Mean difference per channel of the picture in `path` from `expected`; `None` when the sizes differ.
fn off(path: &Path, expected: &image::RgbImage) -> Option<f64> {
    let got = image::open(path).unwrap().into_rgb8();
    if got.dimensions() != expected.dimensions() {
        return None;
    }
    let sum: u64 = got
        .iter()
        .zip(expected.iter())
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    Some(sum as f64 / got.len() as f64)
}

fn open(f: &Fixture, path: &Path) {
    let before = f.rec.loaded.lock().unwrap().len();
    let restarts = f.rec.restarts.load(Ordering::SeqCst);
    f.player.open(path).unwrap();
    wait_for(20, "file loaded", || {
        f.rec.loaded.lock().unwrap().len() > before
    });
    // Until then mpv shows the picture before, and says its turn.
    wait_for(20, "a frame of this file", || {
        f.rec.restarts.load(Ordering::SeqCst) > restarts
    });
    wait_for(20, "the first frame", || {
        !prop(f, "video-out-params/rotate").is_empty()
    });
}

/// In the viewer, in the photo editor and in the copy it saves.
#[test]
fn heif_pictures_are_shown_and_saved_as_their_file_turns_them() {
    run_mpv(300, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let mut wrong = Vec::new();
        for (codec, tiles) in [
            (Codec::Av1, false),
            (Codec::Av1, true),
            (Codec::Hevc, false),
            (Codec::Hevc, true),
        ] {
            for turned in Turned::all() {
                let what = format!("{codec:?}, tiles {tiles}, {turned:?}");
                let extension = if codec == Codec::Av1 { "avif" } else { "heic" };
                let name = format!(
                    "{tiles}-{}-{:?}.{extension}",
                    turned.left_turns, turned.mirror
                );
                let path = dir.path().join(name);
                std::fs::write(&path, heif(codec, tiles, turned)).unwrap();
                let expected = turned.seen();
                let mut check = |part: &str, ok: bool, seen: String| {
                    if !ok {
                        wrong.push(format!("{what}: {part}: {seen}"));
                    }
                };

                open(&f, &path);
                let (w, h) = expected.dimensions();
                let info = f.rec.loaded.lock().unwrap().last().unwrap().clone();
                let told = (info.video_width, info.video_height);
                let whole = |size| size == (w, h) || size == (h, w);
                check("size of the file", whole(told), format!("{told:?}"));
                let fit = (1000.0 / f64::from(w)).min(800.0 / f64::from(h)).min(1.0);
                let view = f.player.image_view().unwrap();
                let fits = (view.scale - fit).abs() < 1e-6;
                check("fitted view", fits, format!("{view:?}, not {fit}"));

                let shot = dir.path().join("shot.png");
                f.player.screenshot(&shot).unwrap();
                let seen = off(&shot, &expected);
                check("viewer", seen.is_some_and(|d| d < 4.0), format!("{seen:?}"));
                let list = prop(&f, "vf");
                check(
                    "filter",
                    list.contains("lanterna-mirror") == turned.mirror.is_some(),
                    list,
                );

                let ready = f.rec.edit_ready.lock().unwrap().len();
                let size = f.player.edit_begin().unwrap().size;
                check("size", size == expected.dimensions(), format!("{size:?}"));
                wait_for(20, "the picture read", || {
                    f.rec.edit_ready.lock().unwrap().len() > ready
                });
                wait_for(10, "the hooks", || {
                    prop(&f, "glsl-shader-opts").contains("edit_move=")
                });
                let options = prop(&f, "glsl-shader-opts");
                check("editor", options.contains("edit_move=0"), options);
                let mirrored = Adjustments {
                    mirror: true,
                    ..Adjustments::default()
                };
                f.player.edit_set(mirrored).unwrap();
                let saved = f.rec.edit_saved.lock().unwrap().len();
                f.player.edit_save(EditSave::Copy).unwrap();
                wait_for(30, "the save", || {
                    f.rec.edit_saved.lock().unwrap().len() > saved
                });
                match f.rec.edit_saved.lock().unwrap().last().unwrap() {
                    Ok(saved) => {
                        let seen = off(&saved.path, &image::imageops::flip_horizontal(&expected));
                        check("copy", seen.is_some_and(|d| d < 4.0), format!("{seen:?}"));
                    }
                    Err(e) => check("copy", false, e.to_string()),
                }
                f.player.edit_end().unwrap();
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        f.player.shutdown();
    });
}

/// The user's turn, the photo editor on top of it, the clip of the picture and the file after it.
#[test]
fn a_picture_in_tiles_is_turned_by_the_user_and_leaves_nothing_behind() {
    const CLIP: &[u8] = include_bytes!("../fixtures/image/motion-clip.mov");
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let turned = Turned {
            left_turns: 3,
            mirror: Some(1),
        };
        let size = (CLIP.len() as u32 + 8).to_be_bytes();
        let bytes = [&heif(Codec::Hevc, true, turned), &size[..], b"mpvd", CLIP].concat();
        let path = dir.path().join("tiles.heic");
        std::fs::write(&path, bytes).unwrap();
        // The turn of a file that cannot be written stays one of the view.
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).unwrap();
        open(&f, &path);
        assert_eq!(f.player.source_rotation().unwrap(), 90);

        let shot = dir.path().join("shot.png");
        let began = Instant::now();
        f.player.screenshot(&shot).unwrap();
        let took = began.elapsed();
        assert!(
            took < Duration::from_millis(1500),
            "a capture took {took:?}"
        );
        let shows = |what: &str, expected: &image::RgbImage| {
            // A turn draws the picture again in the background.
            let mut seen = None;
            let right = poll_until(Duration::from_secs(10), Duration::from_millis(50), || {
                f.player.screenshot(&shot).unwrap();
                seen = off(&shot, expected);
                seen.is_some_and(|d| d < 4.0)
            });
            assert!(right, "{what}: {seen:?}");
        };
        let upright = turned.seen();
        let right = image::imageops::rotate90(&upright);
        shows("as the file says", &upright);
        f.player.set_rotation(90).unwrap();
        shows("turned by the user", &right);
        assert_eq!(f.player.source_rotation().unwrap(), 90);

        let start = f.player.edit_begin().unwrap();
        assert_eq!(
            start.adjustments.turns, 1,
            "the editor takes the view's turn"
        );
        assert_eq!(start.size, upright.dimensions());
        let half = Adjustments {
            turns: 2,
            ..Adjustments::default()
        };
        f.player.edit_set(half).unwrap();
        wait_for(10, "the turn of the editor", || {
            prop(&f, "vf").contains("rotate=270")
        });
        f.player.edit_end().unwrap();
        shows("after the editor", &right);

        let vid = prop(&f, "vid");
        wait_for(10, "the clip", || f.player.play_motion().unwrap());
        assert_eq!(
            prop(&f, "vf"),
            "",
            "the picture's filters are not the clip's"
        );
        assert_eq!(prop(&f, "video-rotate"), "90", "the user's turn stays");
        wait_for(20, "the end of the clip", || !f.player.state().motion);
        assert_eq!(prop(&f, "vid"), vid);
        assert_eq!(prop(&f, "video-rotate"), "0");
        shows("after the clip", &right);

        let plain = dir.path().join("plain.png");
        upright.save(&plain).unwrap();
        open(&f, &plain);
        assert_eq!(prop(&f, "vf"), "");
        assert_eq!(f.player.source_rotation().unwrap(), 0);
        shows("the next file", &upright);
        f.player.shutdown();
    });
}

/// mpv's join of the tiles drops the profile and the code points of the file.
#[test]
fn a_picture_in_tiles_keeps_its_colours() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let turned = Turned {
            left_turns: 3,
            mirror: None,
        };
        let expected = turned.seen();
        let p3 = icc::matrix_profile(icc::P3, &icc::srgb_parametric());
        let p3 = [b"prof", p3.as_slice()].concat();
        let pq = [&b"nclx"[..], &[0, 9, 0, 16, 0, 9, 0]].concat();
        let shown = |what: &str| prop(&f, &format!("video-out-params/{what}"));
        for (codec, extension) in [(Codec::Hevc, "heic"), (Codec::Av1, "avif")] {
            let write = |name: &str, tiles: bool, colr: &[u8]| {
                let path = dir.path().join(format!("{name}.{extension}"));
                std::fs::write(&path, coloured_heif(codec, tiles, turned, Some(colr))).unwrap();
                path
            };

            // For a moment after a file opens mpv still says some colours of the one before.
            let wait_for_colours = |what: &str, primaries: &str, gamma: &str| {
                wait_for(10, what, || {
                    (shown("primaries"), shown("gamma")) == (primaries.into(), gamma.into())
                });
            };

            open(&f, &write("hdr", true, &pq));
            wait_for_colours("the colours of HDR", "bt.2020", "pq");

            let ready = f.rec.edit_ready.lock().unwrap().len();
            f.player.edit_begin().unwrap();
            wait_for(20, "the picture read", || {
                f.rec.edit_ready.lock().unwrap().len() > ready
            });
            let editable = f.rec.edit_ready.lock().unwrap().last().copied();
            assert_eq!(
                editable,
                Some(false),
                "HDR would be saved as something else"
            );
            f.player.edit_end().unwrap();

            // A turn of the user does not take the colours away, and the copy has the numbers and the
            // profile of the file, as the one of a whole picture has.
            for tiles in [true, false] {
                open(
                    &f,
                    &write(if tiles { "tiles" } else { "whole" }, tiles, &p3),
                );
                if tiles {
                    wait_for_colours("the colours of the tiles", "display-p3", "srgb");
                    f.player.set_rotation(180).unwrap();
                    wait_for(10, "the turn", || prop(&f, "vf").contains("rotate=270"));
                    // Not known for a moment while mpv changes the filter.
                    wait_for_colours("the colours after the turn", "display-p3", "srgb");
                    f.player.set_rotation(0).unwrap();
                }
                let ready = f.rec.edit_ready.lock().unwrap().len();
                f.player.edit_begin().unwrap();
                wait_for(20, "the picture read", || {
                    f.rec.edit_ready.lock().unwrap().len() > ready
                });
                let mirrored = Adjustments {
                    mirror: true,
                    ..Adjustments::default()
                };
                f.player.edit_set(mirrored).unwrap();
                let saved = f.rec.edit_saved.lock().unwrap().len();
                f.player.edit_save(EditSave::Copy).unwrap();
                wait_for(30, "the save", || {
                    f.rec.edit_saved.lock().unwrap().len() > saved
                });
                let copy = match f.rec.edit_saved.lock().unwrap().last().unwrap() {
                    Ok(saved) => saved.path.clone(),
                    Err(e) => panic!("the copy: {e}"),
                };
                let seen = off(&copy, &image::imageops::flip_horizontal(&expected));
                assert!(
                    seen.is_some_and(|d| d < 4.0),
                    "{codec:?}, {tiles}: {seen:?}"
                );
                let mut decoder = image::ImageReader::open(&copy)
                    .unwrap()
                    .into_decoder()
                    .unwrap();
                assert_eq!(decoder.icc_profile().unwrap().as_deref(), Some(&p3[4..]));
                f.player.edit_end().unwrap();
            }
        }
        f.player.shutdown();
    });
}
