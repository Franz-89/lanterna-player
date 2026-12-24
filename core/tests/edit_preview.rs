//! The photo editor's preview on the graphics card against the picture it saves: the edited picture
//! on screen is compared with the saved file opened in the same player at the same zoom.
//!
//! Windows only. Every test opens a small window, so all of them are run by hand:
//! `cargo test -p lanterna-core --release --test edit_preview -- --ignored --nocapture --test-threads=1`.
//! `LANTERNA_EDIT_PHOTOS` names a folder with JPEG files for the times.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lanterna_core::image::edit::{Adjustments, Crop, Curve, Effect, Levels, largest_crop};
use lanterna_core::image::save::{EditError, Saved};
use lanterna_core::{
    EditSave, EndReason, MediaInfo, PlaybackState, Player, PlayerConfig, PlayerListener,
};

mod common;
#[allow(dead_code)]
#[path = "common/heif.rs"]
mod heif_files;
#[allow(dead_code)]
#[path = "common/icc.rs"]
mod icc;
#[allow(dead_code)]
#[path = "common/window.rs"]
mod window;
use common::mpv::run_mpv;
use common::poll::poll_until;
use heif_files::{Codec, Turned, coloured_heif, heif};
use window::{TestWindow, pump};

const WINDOW: (i32, i32) = (640, 360);
/// The picture: larger than the window, so it is seen smaller, at its own size and magnified.
const PICTURE: (u32, u32) = (1200, 800);

#[derive(Default)]
struct Recorder {
    loaded: Mutex<usize>,
    ready: Mutex<Vec<Result<(), String>>>,
    saved: Mutex<Vec<Saved>>,
    errors: Mutex<Vec<String>>,
}

impl PlayerListener for Recorder {
    fn on_state_changed(&self, _state: PlaybackState) {}
    fn on_end_of_file(&self, _reason: EndReason) {}
    fn on_file_loaded(&self, _info: MediaInfo) {
        *self.loaded.lock().unwrap() += 1;
    }
    fn on_error(&self, message: String) {
        self.errors.lock().unwrap().push(message);
    }
    fn on_edit_ready(&self, result: Result<(), EditError>) {
        let result = result.map_err(|e| e.to_string());
        self.ready.lock().unwrap().push(result);
    }
    fn on_edit_saved(&self, result: Result<Saved, EditError>) {
        match result {
            Ok(saved) => self.saved.lock().unwrap().push(saved),
            Err(e) => self.errors.lock().unwrap().push(e.to_string()),
        }
    }
}

/// A picture, 8 bits, three channels.
#[derive(Clone, PartialEq)]
struct Shot {
    width: usize,
    height: usize,
    rgb: Vec<[u8; 3]>,
}

fn read_png(path: &Path) -> Shot {
    let mut decoder =
        png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    let channels = info.color_type.samples();
    Shot {
        width: info.width as usize,
        height: info.height as usize,
        rgb: data[..info.buffer_size()]
            .chunks_exact(channels)
            .map(|p| [p[0], p[1], p[2]])
            .collect(),
    }
}

/// Mean and largest difference, and the share of the values more than 4 steps apart.
fn difference(a: &Shot, b: &Shot) -> (f64, u8, f64) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let all = a.rgb.iter().flatten().zip(b.rgb.iter().flatten());
    let (mut sum, mut most, mut far, mut n) = (0.0, 0, 0usize, 0usize);
    for (a, b) in all {
        let d = a.abs_diff(*b);
        sum += f64::from(d);
        most = most.max(d);
        far += usize::from(d > 4);
        n += 1;
    }
    (sum / n as f64, most, far as f64 / n as f64)
}

/// Colours that run over the whole range, with soft shapes and nothing mirrored or turned the same.
fn pixel(x: u32, y: u32) -> [u8; 3] {
    let (u, v) = (
        f64::from(x) / f64::from(PICTURE.0),
        f64::from(y) / f64::from(PICTURE.1),
    );
    let blob = (-((u - 0.3).powi(2) + (v - 0.6).powi(2)) * 20.0).exp();
    let wave = 0.5 + 0.5 * (u * 25.0 + v * 9.0).sin();
    [
        u * 0.8 + 0.2 * blob,
        v * 0.7 + 0.2 * wave,
        (1.0 - u) * 0.5 + 0.4 * blob + 0.1 * wave,
    ]
    .map(|c| (c * 255.0).round() as u8)
}

/// `profile`: the colours are its own, muted so that an sRGB screen has them all.
fn write_png(path: &Path, profile: Option<Vec<u8>>) {
    let muted = profile.is_some();
    let mut info = png::Info::with_size(PICTURE.0, PICTURE.1);
    info.color_type = png::ColorType::Rgb;
    info.bit_depth = png::BitDepth::Eight;
    info.icc_profile = profile.map(Into::into);
    let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut writer = png::Encoder::with_info(file, info)
        .unwrap()
        .write_header()
        .unwrap();
    let data: Vec<u8> = (0..PICTURE.1)
        .flat_map(|y| (0..PICTURE.0).flat_map(move |x| pixel(x, y)))
        .map(|c| if muted { c / 2 + 64 } else { c })
        .collect();
    writer.write_image_data(&data).unwrap();
}

/// A JPEG whose EXIF block says `orientation`.
fn write_jpeg(path: &Path, orientation: u8) {
    let picture = image::RgbImage::from_fn(PICTURE.0, PICTURE.1, |x, y| image::Rgb(pixel(x, y)));
    write_stored(path, orientation, &picture);
}

/// A JPEG stored as `orientation` says, so that it is seen the same with all of them.
fn write_seen_the_same(path: &Path, orientation: u8) {
    let (w, h) = if orientation >= 5 {
        (PICTURE.1, PICTURE.0)
    } else {
        PICTURE
    };
    let mut picture = image::RgbImage::new(w, h);
    for y in 0..PICTURE.1 {
        for x in 0..PICTURE.0 {
            let (sx, sy) = match orientation {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                8 => (w - 1 - y, x),
                _ => (x, y),
            };
            picture.put_pixel(sx, sy, image::Rgb(pixel(x, y)));
        }
    }
    write_stored(path, orientation, &picture);
}

fn write_stored(path: &Path, orientation: u8, picture: &image::RgbImage) {
    let mut plain = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut plain, 100)
        .encode_image(picture)
        .unwrap();
    let mut exif =
        b"\xFF\xE1\x00\x22Exif\0\0MM\0\x2A\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
    exif.extend([orientation, 0, 0, 0, 0, 0, 0]);
    let out = [&plain[..2], &exif, &plain[2..]].concat();
    std::fs::write(path, out).unwrap();
}

/// What is looked at: each part of the editor alone, then together.
fn cases() -> Vec<(&'static str, Adjustments)> {
    let neutral = Adjustments::default;
    let part = Crop {
        x: 0.2,
        y: 0.1,
        width: 0.5,
        height: 0.6,
    };
    let colours = Adjustments {
        temperature: 0.4,
        tint: -0.2,
        exposure: 0.5,
        contrast: 0.3,
        highlights: -0.4,
        shadows: 0.5,
        saturation: 0.3,
        levels: Levels {
            black: 0.03,
            gamma: 1.2,
            white: 0.95,
        },
        master: Curve::new(&[(0.0, 0.05), (0.4, 0.3), (1.0, 0.95)]),
        blue: Curve::new(&[(0.0, 0.0), (0.5, 0.6), (1.0, 1.0)]),
        vignette: 0.6,
        ..neutral()
    };
    let tilted = |angle: f32| largest_crop(angle, PICTURE.0, PICTURE.1);
    vec![
        ("nothing", neutral()),
        ("colours", colours.clone()),
        (
            "effect",
            Adjustments {
                effect: Effect::Sepia,
                effect_amount: 0.8,
                ..neutral()
            },
        ),
        (
            "turn",
            Adjustments {
                turns: 1,
                ..neutral()
            },
        ),
        (
            "mirror and turn",
            Adjustments {
                turns: 3,
                mirror: true,
                vignette: 0.8,
                ..neutral()
            },
        ),
        (
            "crop",
            Adjustments {
                crop: part,
                vignette: 1.0,
                ..neutral()
            },
        ),
        (
            "straighten",
            Adjustments {
                straighten: 7.5,
                crop: tilted(7.5),
                ..neutral()
            },
        ),
        (
            "everything",
            Adjustments {
                turns: 2,
                mirror: true,
                straighten: -4.0,
                crop: tilted(-4.0),
                ..colours
            },
        ),
    ]
}

struct Rig {
    // First, so that the window goes after the player.
    player: Arc<Player>,
    rec: Arc<Recorder>,
    _data: tempfile::TempDir,
    window: TestWindow,
}

impl Rig {
    /// A player that draws into a window as the Windows app does.
    fn new(dll: &Path) -> Self {
        let window = TestWindow::new(WINDOW.0, WINDOW.1);
        let data = tempfile::tempdir().unwrap();
        let mut config = PlayerConfig::new(dll.to_path_buf(), data.path().to_path_buf());
        config.wid = Some(window.wid());
        config.mpv_options.push(("gpu-api".into(), "d3d11".into()));
        let rec = Arc::new(Recorder::default());
        let player = Player::new(config, rec.clone()).expect("player");
        Self {
            player,
            rec,
            _data: data,
            window,
        }
    }

    fn wait(&self, what: &str, mut done: impl FnMut() -> bool) {
        let found = poll_until(Duration::from_secs(30), Duration::from_millis(5), || {
            pump();
            done()
        });
        let errors = self.rec.errors.lock().unwrap();
        assert!(found, "timed out waiting for: {what} ({errors:?})");
    }

    fn settle(&self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            pump();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn open(&self, path: &Path) {
        let before = *self.rec.loaded.lock().unwrap();
        self.player.open(path).unwrap();
        self.wait("the file", || *self.rec.loaded.lock().unwrap() > before);
        self.wait("the picture", || {
            self.player
                .mpv_property("video-out-params/w")
                .is_ok_and(|w| !w.is_empty())
        });
        self.settle(200);
    }

    fn begin(&self) {
        let before = self.rec.ready.lock().unwrap().len();
        self.player.edit_begin().unwrap();
        self.wait("the analysis", || {
            self.rec.ready.lock().unwrap().len() > before
        });
        assert_eq!(self.rec.ready.lock().unwrap().last(), Some(&Ok(())));
    }

    /// The window as mpv drew it last.
    fn capture(&self, dir: &Path) -> Shot {
        self.settle(250);
        let file = dir.join("window.png");
        self.player
            .mpv_command(&["screenshot-to-file", file.to_str().unwrap(), "window"])
            .unwrap();
        read_png(&file)
    }

    fn save_copy(&self) -> PathBuf {
        let before = self.rec.saved.lock().unwrap().len();
        self.player.edit_save(EditSave::Copy).unwrap();
        self.wait("the save", || self.rec.saved.lock().unwrap().len() > before);
        self.rec.saved.lock().unwrap().last().unwrap().path.clone()
    }

    fn finish(self) {
        assert!(self.rec.errors.lock().unwrap().is_empty());
        self.player.shutdown();
        drop(self.window);
    }
}

/// The views each case is looked at in.
const VIEWS: [&str; 3] = ["fit", "actual size", "near"];

fn set_view(player: &Player, view: &str) {
    player.reset_image_view().unwrap();
    match view {
        "actual size" => player.toggle_image_actual_size(None).unwrap(),
        "near" => {
            player.zoom_image(6.0, Some((400.0, 100.0))).unwrap();
            player.pan_image(-31.0, 17.0).unwrap();
        }
        _ => {}
    }
}

/// Shows each case in the editor and as the saved file and compares the windows.
fn compare(rig: &Rig, dir: &Path, path: &Path, mean: f64, far: f64) {
    let mut wrong = Vec::new();
    for (case, adjustments) in cases() {
        rig.open(path);
        rig.begin();
        rig.player.edit_set(adjustments).unwrap();
        rig.player.edit_commit().unwrap();
        let shown = VIEWS.map(|view| {
            set_view(&rig.player, view);
            rig.capture(dir)
        });
        let saved = rig.save_copy();
        rig.open(&saved);
        for (view, shown) in VIEWS.into_iter().zip(&shown) {
            set_view(&rig.player, view);
            let real = rig.capture(dir);
            let (m, most, f) = difference(shown, &real);
            eprintln!(
                "{case}, {view}: mean {m:.3} most {most} far {:.3}%",
                f * 100.0
            );
            if m > mean || f > far {
                wrong.push(format!("{case}, {view}"));
                if let Some(out) = std::env::var_os("LANTERNA_EDIT_OUT") {
                    let name = path.file_stem().unwrap().to_string_lossy();
                    for (what, shot) in [("shown", shown), ("saved", &real)] {
                        let name = format!("{name}-{case}-{view}-{what}.png");
                        write_shot(&Path::new(&out).join(name), shot);
                    }
                }
            }
        }
        std::fs::remove_file(saved).unwrap();
    }
    assert!(wrong.is_empty(), "{}: {wrong:?}", path.display());
}

fn write_shot(path: &Path, shot: &Shot) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut encoder = png::Encoder::new(file, shot.width as u32, shot.height as u32);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(shot.rgb.as_flattened()).unwrap();
}

#[test]
#[ignore = "opens a window; run by hand"]
fn the_preview_is_the_saved_file() {
    run_mpv(600, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(&dll);
        let path = dir.path().join("plain.png");
        write_png(&path, None);
        compare(&rig, dir.path(), &path, 0.6, 0.002);
        for orientation in [6, 5] {
            let path = dir.path().join(format!("turned-{orientation}.jpg"));
            write_jpeg(&path, orientation);
            // The saved JPEG is another compression of the picture.
            compare(&rig, dir.path(), &path, 1.2, 0.02);
        }
        let path = dir.path().join("wide.png");
        write_png(
            &path,
            Some(icc::matrix_profile(icc::P3, &icc::srgb_parametric())),
        );
        // The preview works on the colours the screen has: those outside are clipped before the change,
        // in the file after it. They are left out here, and the viewer clips as the editor does.
        rig.player
            .set_mpv_property("gamut-mapping-mode", "clip")
            .unwrap();
        compare(&rig, dir.path(), &path, 0.8, 0.005);
        rig.finish();
    });
}

/// Points all over the window.
fn spots() -> impl Iterator<Item = (i32, i32)> {
    (1..9).flat_map(|j| (1..13).map(move |i| (50 + i * 41, j * 40)))
}

fn spot_difference(a: &[[u8; 3]], b: &[[u8; 3]]) -> f64 {
    let sum: f64 = a
        .iter()
        .flatten()
        .zip(b.iter().flatten())
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum();
    sum / (a.len() * 3) as f64
}

/// What the editor is looked at with: colours alone, and pixels that move.
fn orientation_edits() -> [(&'static str, Adjustments); 2] {
    let part = Crop {
        x: 0.2,
        y: 0.1,
        width: 0.5,
        height: 0.6,
    };
    [
        (
            "colours",
            Adjustments {
                exposure: 0.4,
                vignette: 0.8,
                ..Adjustments::default()
            },
        ),
        (
            "mirror, turn and crop",
            Adjustments {
                turns: 1,
                mirror: true,
                crop: part,
                vignette: 0.8,
                ..Adjustments::default()
            },
        ),
    ]
}

/// The colours at the [`spots`] of every way to look at a picture, with what it was. The screen itself
/// is read: mpv's own capture of the window leaves out what it does last.
fn look(rig: &Rig, dir: &Path, path: &Path) -> Vec<(String, Vec<[u8; 3]>)> {
    let screen = |view: &str| -> Vec<[u8; 3]> {
        set_view(&rig.player, view);
        rig.settle(400);
        spots().map(|(x, y)| rig.window.on_screen(x, y)).collect()
    };
    rig.open(path);
    let mut seen: Vec<(String, Vec<[u8; 3]>)> = Vec::new();
    for view in VIEWS {
        seen.push((format!("viewer, {view}"), screen(view)));
    }
    let shot = dir.join("shot.png");
    rig.player.screenshot(&shot).unwrap();
    seen.push(("screenshot".into(), read_png(&shot).rgb));
    rig.begin();
    for (what, adjustments) in orientation_edits() {
        rig.player.edit_set(adjustments).unwrap();
        for view in VIEWS {
            seen.push((format!("editor, {what}, {view}"), screen(view)));
        }
    }
    rig.player.edit_end().unwrap();
    seen.push(("viewer after the editor".into(), screen("fit")));
    seen
}

/// Where `seen` is further than `most` from `expected`.
fn differences(
    name: &str,
    seen: &[(String, Vec<[u8; 3]>)],
    expected: &[(String, Vec<[u8; 3]>)],
    most: f64,
) -> Vec<String> {
    let mut wrong = Vec::new();
    for ((what, seen), (_, expected)) in seen.iter().zip(expected) {
        let off = if seen.len() == expected.len() {
            spot_difference(seen, expected)
        } else {
            f64::INFINITY
        };
        eprintln!("{name}, {what}: {off:.2}");
        if off > most {
            wrong.push(format!("{name}, {what}: {off:.1}"));
        }
    }
    wrong
}

#[test]
#[ignore = "opens a window; run by hand"]
fn every_orientation_looks_the_same_on_screen() {
    run_mpv(600, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(&dll);
        rig.window.raise();
        let look = |orientation: u8| {
            let path = dir.path().join(format!("{orientation}.jpg"));
            write_seen_the_same(&path, orientation);
            look(&rig, dir.path(), &path)
        };
        let upright = look(1);
        let wrong: Vec<String> = (2..=8)
            .flat_map(|o| differences(&format!("orientation {o}"), &look(o), &upright, 1.5))
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        rig.finish();
    });
}

/// HEIC and AVIF pictures, whole and in tiles, beside a PNG of what they must show.
#[test]
#[ignore = "opens a window; run by hand"]
fn heif_pictures_look_on_screen_as_their_file_turns_them() {
    run_mpv(1200, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(&dll);
        rig.window.raise();
        let mut wrong = Vec::new();
        for turned in Turned::all() {
            let path = dir.path().join("expected.png");
            turned.seen().save(&path).unwrap();
            let expected = look(&rig, dir.path(), &path);
            for (codec, tiles, extension) in [
                (Codec::Hevc, true, "heic"),
                (Codec::Av1, true, "avif"),
                (Codec::Hevc, false, "heic"),
            ] {
                // The kinds differ in how mpv decodes and joins them, not in how they are turned.
                if turned.left_turns != 1 && (codec, tiles) != (Codec::Hevc, true) {
                    continue;
                }
                let path = dir.path().join(format!("{tiles}.{extension}"));
                std::fs::write(&path, heif(codec, tiles, turned)).unwrap();
                let name = format!("{codec:?}, tiles {tiles}, {turned:?}");
                let seen = look(&rig, dir.path(), &path);
                // The pictures are coded with a loss.
                wrong.extend(differences(&name, &seen, &expected, 5.0));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        rig.finish();
    });
}

/// Several quick changes of the view are drawn as one: it must be the last.
#[test]
#[ignore = "opens a window; run by hand"]
fn the_last_view_is_always_the_one_on_screen() {
    run_mpv(600, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(&dll);
        rig.window.raise();
        let path = dir.path().join("plain.png");
        write_png(&path, None);
        rig.open(&path);
        rig.begin();
        let [_, (_, moved)] = orientation_edits();
        rig.player.edit_set(moved).unwrap();
        let screen = |view: &str| -> Vec<[u8; 3]> {
            set_view(&rig.player, view);
            rig.settle(250);
            spots().map(|(x, y)| rig.window.on_screen(x, y)).collect()
        };
        let mut seen: Vec<[Vec<[u8; 3]>; 3]> = Vec::new();
        for _ in 0..20 {
            seen.push(VIEWS.map(screen));
        }
        // A view that was not drawn shows the one before it.
        for (i, view) in VIEWS.into_iter().enumerate() {
            let odd = seen.iter().filter(|s| s[i] != seen[0][i]).count();
            assert_eq!(odd, 0, "{view}: {odd} of 20 differ from the first");
        }
        for [fit, actual, near] in &seen {
            assert!(spot_difference(fit, actual) > 5.0 && spot_difference(actual, near) > 5.0);
        }
        rig.player.edit_end().unwrap();
        rig.finish();
    });
}

// --- times --------------------------------------------------------------------------------------

/// How long the user waits: from the call to another colour in the middle of the window.
#[test]
#[ignore = "opens a window and prints times; run in release with LANTERNA_EDIT_PHOTOS"]
fn times_of_opening_and_of_a_change() {
    let Some(folder) = std::env::var_os("LANTERNA_EDIT_PHOTOS") else {
        return eprintln!("SKIPPED: set LANTERNA_EDIT_PHOTOS to a folder with JPEG files");
    };
    run_mpv(600, move |dll| {
        let mut photos: Vec<PathBuf> = std::fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "jpg"))
            .collect();
        photos.sort();
        let rig = Rig::new(&dll);
        let window = &rig.window;
        window.raise();
        let spot = || window.on_screen(WINDOW.0 / 2, WINDOW.1 / 2);
        let until_seen = |what: &str, act: &dyn Fn()| {
            let before = spot();
            let start = Instant::now();
            act();
            let called = start.elapsed();
            while spot() == before {
                pump();
                assert!(start.elapsed() < Duration::from_secs(5), "{what}: not seen");
            }
            (called, start.elapsed())
        };
        for photo in photos {
            for round in 1..=3 {
                rig.open(&photo);
                let ready = rig.rec.ready.lock().unwrap().len();
                let start = Instant::now();
                let (called, seen) = until_seen("the first change", &|| {
                    rig.player.edit_begin().unwrap();
                    rig.player
                        .edit_set(Adjustments {
                            exposure: -1.0,
                            ..Adjustments::default()
                        })
                        .unwrap();
                });
                rig.wait("the analysis", || {
                    rig.rec.ready.lock().unwrap().len() > ready
                });
                let analysed = start.elapsed();
                let steps = |change: &dyn Fn(f32) -> Adjustments| {
                    let mut times: Vec<Duration> = (0..30)
                        .map(|i| {
                            let value = if i % 2 == 0 { 0.8 } else { 0.2 };
                            until_seen("a change", &|| {
                                rig.player.edit_set(change(value)).unwrap();
                            })
                            .1
                        })
                        .collect();
                    times.sort();
                    (times[times.len() / 2], times[times.len() - 2])
                };
                let values = steps(&|v| Adjustments {
                    exposure: -v,
                    ..Adjustments::default()
                });
                let curves = steps(&|v| Adjustments {
                    master: Curve::new(&[(0.0, 0.0), (0.5, v), (1.0, 1.0)]),
                    ..Adjustments::default()
                });
                let angles = steps(&|v| Adjustments {
                    straighten: 5.0,
                    exposure: -v,
                    ..Adjustments::default()
                });
                eprintln!(
                    "{} round {round}: begin + set returned {called:.1?}, seen {seen:.1?}, analysed \
                     {analysed:.1?}; median and slowest of a value {values:.1?}, of a curve \
                     {curves:.1?}, of a value while straightened {angles:.1?}",
                    photo.file_name().unwrap().to_string_lossy()
                );
                rig.player.edit_end().unwrap();
                rig.settle(300);
            }
        }
        rig.finish();
    });
}

/// The picture, whose numbers are Display P3, in sRGB; colours outside are clipped.
fn p3_in_srgb(picture: &image::RgbImage) -> image::RgbImage {
    let p3 = lanterna_core::image::edit::ColorSpace::display_p3();
    let (to_srgb, curve) = (p3.to_srgb(), p3.transfer());
    let mut out = picture.clone();
    for pixel in out.pixels_mut() {
        let light = pixel.0.map(|v| curve.decode(f32::from(v) / 255.0));
        pixel.0 = to_srgb.map(|row| {
            let v: f32 = row.iter().zip(light).map(|(m, l)| m * l).sum();
            (curve.encode(v).min(1.0) * 255.0).round() as u8
        });
    }
    out
}

/// Display P3 in a profile, as phones write it, beside a PNG with the same colours worked out here.
#[test]
#[ignore = "opens a window; run by hand"]
fn a_wide_picture_in_tiles_has_its_colours_on_screen() {
    run_mpv(600, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(&dll);
        rig.window.raise();
        rig.player
            .set_mpv_property("gamut-mapping-mode", "clip")
            .unwrap();
        let p3 = icc::matrix_profile(icc::P3, &icc::srgb_parametric());
        let colr = [b"prof", p3.as_slice()].concat();
        let turned = Turned {
            left_turns: 3,
            mirror: None,
        };
        let png = dir.path().join("expected.png");
        p3_in_srgb(&turned.seen()).save(&png).unwrap();
        let expected = look(&rig, dir.path(), &png);
        let mut wrong = Vec::new();
        for (codec, extension) in [(Codec::Hevc, "heic"), (Codec::Av1, "avif")] {
            let look = |colr: Option<&[u8]>| {
                let path = dir.path().join(format!("{}.{extension}", colr.is_some()));
                std::fs::write(&path, coloured_heif(codec, true, turned, colr)).unwrap();
                look(&rig, dir.path(), &path)
            };
            let name = format!("{codec:?}");
            let seen = look(Some(&colr));
            // Enlarged, the noise of the compression counts too; shrunk, the colours alone do.
            wrong.extend(differences(&name, &seen, &expected, 7.0));
            wrong.extend(differences(&name, &seen[..1], &expected[..1], 1.5));
            let lost = spot_difference(&look(None)[0].1, &expected[0].1);
            assert!(lost > 3.0, "the check does not see a lost profile: {lost}");
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        rig.finish();
    });
}
