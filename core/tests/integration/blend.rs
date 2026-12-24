//! Blender files against the real libmpv, with a stand-in program for Blender: the open returns at
//! once, the file that is open stays open, and another file, or the end of the player, stops Blender.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

// The maker of small `.blend` files of the reader's own tests.
#[allow(dead_code)]
#[path = "../../src/model3d/blend/tests/builder.rs"]
mod builder;

use crate::common::mpv::run_mpv;
use crate::support::*;
use lanterna_core::model3d::{BlenderCommand, BlenderLookup, ModelFormat};
use lanterna_core::{EndReason, MediaKind, PlayerConfig, Repeat, SeekPrecision};

const TRIANGLE: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";

/// A one-triangle GLB, as Blender would write it.
fn triangle_glb() -> Vec<u8> {
    let json = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"buffers":[{"byteLength":36}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]}"#;
    let mut json = json.as_bytes().to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let floats: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let bin: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut glb = Vec::new();
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    glb
}

/// A program that behaves as the first line of its input file says (`tests/fixtures/model3d/fake_blender.rs`).
fn fake_blender() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("lanterna-it-blender-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("fake_blender.rs");
        std::fs::write(&source, include_str!("../fixtures/model3d/fake_blender.rs")).unwrap();
        let program = dir.join(if cfg!(windows) {
            "blender.exe"
        } else {
            "blender"
        });
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
        let built = Command::new(rustc)
            .args(["--edition", "2021", "-o"])
            .arg(&program)
            .arg(&source)
            .status()
            .expect("rustc");
        assert!(built.success());
        program
    })
}

fn with_blender(cfg: &mut PlayerConfig) {
    let program = fake_blender().to_path_buf();
    cfg.blender = Some(BlenderLookup::new(move || {
        Some(BlenderCommand::of_program(program.clone()))
    }));
}

/// A `.blend` file with no mesh (a valid one: the reader that looks for network paths must accept it) and the
/// script the stand-in for Blender follows for it.
fn blend_file(dir: &Path, name: &str, script: &str) -> PathBuf {
    let path = dir.join(name);
    let dna = builder::Dna::new(true, 8, &[("ListBase", &["void *first", "void *last"])]);
    let bytes = builder::Blend::new(&dna, builder::Head::Old64, "280").finish();
    std::fs::write(&path, bytes).unwrap();
    std::fs::write(format!("{}.script", path.display()), script).unwrap();
    path
}

fn runs(blend: &Path) -> usize {
    std::fs::read_to_string(format!("{}.seen", blend.display()))
        .unwrap_or_default()
        .lines()
        .filter(|line| *line == "--")
        .count()
}

fn beat(blend: &Path) -> String {
    std::fs::read_to_string(format!("{}.beat", blend.display())).unwrap_or_default()
}

fn loaded(f: &Fixture) -> usize {
    f.rec.loaded.lock().unwrap().len()
}

fn preparing(f: &Fixture) -> Vec<bool> {
    f.rec.preparing.lock().unwrap().clone()
}

#[test]
fn a_blend_file_is_prepared_in_the_background_and_opens_from_the_cache_the_second_time() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let glb = dir.path().join("made.glb");
        std::fs::write(&glb, triangle_glb()).unwrap();
        let blend = blend_file(
            dir.path(),
            "scene.blend",
            &format!("ok {} 1500", glb.display().to_string().replace('\\', "/")),
        );
        let other = dir.path().join("other.obj");
        std::fs::write(&other, TRIANGLE).unwrap();
        let f = start(&dll, with_blender);

        let begun = Instant::now();
        f.player.open(&other).unwrap();
        wait_for(20, "the first model", || loaded(&f) == 1);
        f.player.open(&blend).unwrap();
        assert!(
            begun.elapsed() < Duration::from_secs(10),
            "the open must not wait for Blender"
        );
        // While Blender works the model that was open stays open and its commands answer.
        wait_for(10, "the notice", || preparing(&f) == [true]);
        assert!(f.player.model().is_some());
        assert_eq!(
            f.player.state().path.as_deref(),
            Some(&*other.to_string_lossy())
        );
        f.player.set_volume(55.0).unwrap();
        assert_eq!(loaded(&f), 1);

        wait_for(30, "the Blender file", || loaded(&f) == 2);
        assert_eq!(preparing(&f), [true, false]);
        let info = f.rec.loaded.lock().unwrap().last().unwrap().clone();
        assert_eq!(info.kind, MediaKind::Model);
        assert_eq!(info.path, blend.to_string_lossy());
        let details = info.model.expect("model details");
        assert_eq!((details.triangles, details.format), (1, ModelFormat::Blend));
        assert_eq!(runs(&blend), 1);

        // Opened again, it comes from the cache: no waiting state and no second run.
        f.player.open(&other).unwrap();
        wait_for(20, "the first model again", || loaded(&f) == 3);
        f.player.open(&blend).unwrap();
        wait_for(20, "the Blender file from the cache", || loaded(&f) == 4);
        assert_eq!(preparing(&f), [true, false]);
        assert_eq!(runs(&blend), 1);
        f.player.shutdown();
    });
}

#[test]
fn opening_another_file_stops_blender_at_once_and_the_blend_file_never_opens() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let blend = blend_file(dir.path(), "slow.blend", "hang");
        let other = dir.path().join("other.obj");
        std::fs::write(&other, TRIANGLE).unwrap();
        let f = start(&dll, with_blender);

        f.player.open(&blend).unwrap();
        wait_for(20, "Blender at work", || !beat(&blend).is_empty());
        assert_eq!(preparing(&f), [true]);
        assert_eq!(loaded(&f), 0);

        let asked = Instant::now();
        f.player.open(&other).unwrap();
        wait_for(10, "the other file", || loaded(&f) == 1);
        assert!(asked.elapsed() < Duration::from_secs(5));
        wait_for(5, "the notice to go", || preparing(&f) == [true, false]);
        let first = beat(&blend);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(beat(&blend), first, "Blender still works");
        assert_eq!(loaded(&f), 1);
        assert_eq!(
            f.rec.loaded.lock().unwrap()[0].path,
            other.to_string_lossy()
        );
        f.player.shutdown();
    });
}

#[test]
fn opening_the_photo_editor_stops_the_preparation_and_the_picture_stays() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let blend = ok_blend(dir.path(), "scene.blend", &made_glb(dir.path()), 3000);
        let picture = dir.path().join("photo.png");
        image::RgbImage::from_pixel(64, 48, image::Rgb([90, 120, 150]))
            .save(&picture)
            .unwrap();
        let f = start(&dll, with_blender);
        f.player.open(&picture).unwrap();
        wait_for(20, "the picture", || loaded(&f) == 1);
        f.player.open(&blend).unwrap();
        wait_for(10, "the notice", || preparing(&f) == [true]);

        f.player.edit_begin().unwrap();
        wait_for(10, "the end of the waiting", || {
            preparing(&f) == [true, false]
        });
        // Longer than the model would have taken.
        std::thread::sleep(Duration::from_millis(4500));
        assert_eq!(loaded(&f), 1, "the model took the place of the picture");
        assert!(f.player.edit_state().is_some());
        f.player.shutdown();
    });
}

#[test]
fn ending_the_player_stops_blender() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let blend = blend_file(dir.path(), "slow.blend", "hang");
        let f = start(&dll, with_blender);
        f.player.open(&blend).unwrap();
        wait_for(20, "Blender at work", || !beat(&blend).is_empty());
        f.player.shutdown();
        std::thread::sleep(Duration::from_millis(600));
        let first = beat(&blend);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(beat(&blend), first, "Blender still works");
        assert_eq!(loaded(&f), 0);
    });
}

#[test]
fn a_blender_that_fails_on_a_file_nothing_else_reads_refuses_it_and_is_not_asked_again() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let blend = blend_file(dir.path(), "broken.blend", "fail");
        let other = dir.path().join("other.obj");
        std::fs::write(&other, TRIANGLE).unwrap();
        let f = start(&dll, with_blender);
        f.player.open(&other).unwrap();
        wait_for(20, "the first model", || loaded(&f) == 1);

        f.player.open(&blend).unwrap();
        wait_for(20, "the refusal", || {
            !f.rec.model_refused.lock().unwrap().is_empty()
        });
        assert_eq!(preparing(&f), [true, false]);
        // The fake is no .blend, so the starting mesh cannot be read either: the file is refused.
        assert_eq!(f.rec.model_refused.lock().unwrap().len(), 1);
        // Nothing changed: the model that was open is open.
        assert_eq!(loaded(&f), 1);
        assert_eq!(
            f.player.state().path.as_deref(),
            Some(&*other.to_string_lossy())
        );
        assert!(f.player.model().is_some());
        assert_eq!(runs(&blend), 1);

        // The failure is remembered: the next try does not wait for Blender again.
        let again = f.player.open(&blend);
        assert!(
            again.as_ref().is_err_and(|e| e.is_open_refused()),
            "{again:?}"
        );
        assert_eq!(runs(&blend), 1);
        f.player.shutdown();
    });
}

#[test]
fn a_result_that_is_no_model_is_a_failure_of_blender() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let blend = blend_file(dir.path(), "garbage.blend", "garbage");
        let f = start(&dll, with_blender);
        f.player.open(&blend).unwrap();
        wait_for(20, "the refusal", || {
            !f.rec.model_refused.lock().unwrap().is_empty()
        });
        assert_eq!(loaded(&f), 0);
        assert_eq!(preparing(&f), [true, false]);
        f.player.shutdown();
    });
}

#[test]
fn without_blender_no_waiting_state_is_told() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let blend = blend_file(dir.path(), "none.blend", "not a blender file");
        let f = start(&dll, |cfg| cfg.blender = Some(BlenderLookup::new(|| None)));
        let opened = f.player.open(&blend);
        assert!(opened.is_err(), "a file that is no .blend does not open");
        assert!(preparing(&f).is_empty());
        f.player.shutdown();
    });
}

fn ok_blend(dir: &Path, name: &str, glb: &Path, ms: u32) -> PathBuf {
    blend_file(
        dir,
        name,
        &format!("ok {} {ms}", glb.display().to_string().replace('\\', "/")),
    )
}

fn made_glb(dir: &Path) -> PathBuf {
    let glb = dir.join("made.glb");
    std::fs::write(&glb, triangle_glb()).unwrap();
    glb
}

#[test]
fn a_blend_file_opened_over_another_keeps_the_notice_until_the_last_one_ends() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let glb = made_glb(dir.path());
        let first = ok_blend(dir.path(), "a.blend", &glb, 6000);
        let second = ok_blend(dir.path(), "b.blend", &glb, 2500);
        let f = start(&dll, with_blender);

        f.player.open(&first).unwrap();
        wait_for(20, "the first job", || !beat_or_seen(&first).is_empty());
        f.player.open(&second).unwrap();
        wait_for(20, "the second job", || {
            preparing(&f).iter().filter(|p| **p).count() == 2
        });
        // The first job ends (it was stopped) while the second works: its end must not take the notice away.
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(preparing(&f).last(), Some(&true), "{:?}", preparing(&f));
        assert_eq!(loaded(&f), 0);
        let told = preparing(&f).len();

        wait_for(30, "the second file", || loaded(&f) == 1);
        assert_eq!(
            f.rec.loaded.lock().unwrap()[0].path,
            second.to_string_lossy()
        );
        assert_eq!(preparing(&f)[told..], [false]);
        f.player.shutdown();
    });
}

fn beat_or_seen(blend: &Path) -> String {
    std::fs::read_to_string(format!("{}.seen", blend.display())).unwrap_or_default()
}

#[test]
fn a_slideshow_waits_for_the_model_and_a_refused_one_is_passed() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let glb = made_glb(dir.path());
        let png = |name: &str, c| {
            let p = dir.path().join(name);
            std::fs::write(&p, crate::image::make_png(16, 16, c)).unwrap();
            p
        };
        let p1 = png("01.png", [255, 0, 0]);
        let slow = ok_blend(dir.path(), "02.blend", &glb, 3500);
        let p3 = png("03.png", [0, 0, 255]);
        let f = start(&dll, |cfg| {
            with_blender(cfg);
            cfg.settings.slideshow_interval_secs = 1;
        });
        f.player.open_files([&p1, &slow, &p3]).unwrap();
        wait_for(20, "the first picture", || loaded(&f) == 1);
        assert!(f.player.set_slideshow(true).unwrap());

        // The show reaches the Blender file after its interval and then waits: the picture after it does
        // not come while Blender works (that would stop Blender).
        wait_for(10, "the notice", || preparing(&f) == [true]);
        std::thread::sleep(Duration::from_millis(2500));
        assert_eq!(loaded(&f), 1);
        assert_eq!(preparing(&f), [true]);
        assert_eq!(runs(&slow), 1);
        // The model shows, and a model ends a slideshow like it does when it opens at once.
        wait_for(20, "the model", || loaded(&f) == 2);
        assert_eq!(preparing(&f), [true, false]);
        assert_eq!(f.rec.loaded.lock().unwrap()[1].kind, MediaKind::Model);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(loaded(&f), 2);
        assert!(!f.player.state().slideshow);
        f.player.shutdown();
    });
}

#[test]
fn a_slideshow_goes_on_when_the_open_that_cancelled_the_preparation_fails() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let glb = made_glb(dir.path());
        let png = |name: &str, c| {
            let p = dir.path().join(name);
            std::fs::write(&p, crate::image::make_png(16, 16, c)).unwrap();
            p
        };
        let p1 = png("01.png", [255, 0, 0]);
        let slow = ok_blend(dir.path(), "02.blend", &glb, 60000);
        let p3 = png("03.png", [0, 0, 255]);
        let f = start(&dll, |cfg| {
            with_blender(cfg);
            cfg.settings.slideshow_interval_secs = 1;
        });
        f.player.open_files([&p1, &slow, &p3]).unwrap();
        wait_for(20, "the first picture", || loaded(&f) == 1);
        assert!(f.player.set_slideshow(true).unwrap());
        wait_for(10, "the notice", || preparing(&f) == [true]);
        // The user picks a file that is not there: nothing replaces the job, and the show goes on.
        assert!(f.player.open(&dir.path().join("missing.png")).is_err());
        wait_for(20, "the next picture", || loaded(&f) == 2);
        assert_eq!(f.rec.loaded.lock().unwrap()[1].path, p3.to_string_lossy());
        f.player.shutdown();
    });
}

#[test]
fn the_end_of_the_file_that_plays_is_told_when_the_open_that_cancelled_the_preparation_fails() {
    if !crate::common::paths::sample_or_skip("h264-1080p.mp4", true) {
        return;
    }
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("01.mp4");
        std::fs::copy(crate::common::paths::sample("h264-1080p.mp4", true), &video).unwrap();
        let blend = blend_file(dir.path(), "02.blend", "hang");
        let f = start(&dll, with_blender);
        f.player.set_repeat(Repeat::Off).unwrap();
        f.player.open_files([&video, &blend]).unwrap();
        wait_for(20, "the video", || loaded(&f) == 1);
        let duration = f.rec.loaded.lock().unwrap()[0].duration;
        assert!(f.player.next_in_folder().unwrap());
        wait_for(10, "the notice", || preparing(&f) == [true]);
        f.player
            .seek_absolute_with(duration - 0.5, SeekPrecision::Exact)
            .unwrap();
        wait_for(10, "the end of the video", || {
            f.player.mpv_property("eof-reached").ok().as_deref() == Some("yes")
        });
        std::thread::sleep(Duration::from_millis(500));
        assert!(!f.rec.eof.lock().unwrap().contains(&EndReason::Eof));
        assert!(f.player.open(&dir.path().join("missing.mp4")).is_err());
        wait_for(20, "the end of the file", || {
            f.rec.eof.lock().unwrap().contains(&EndReason::Eof)
        });
        f.player.shutdown();
    });
}

#[test]
fn a_slideshow_passes_a_blend_file_that_is_refused() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let png = |name: &str, c| {
            let p = dir.path().join(name);
            std::fs::write(&p, crate::image::make_png(16, 16, c)).unwrap();
            p
        };
        let p1 = png("01.png", [255, 0, 0]);
        let broken = blend_file(dir.path(), "02.blend", "fail");
        let p3 = png("03.png", [0, 0, 255]);
        let f = start(&dll, |cfg| {
            with_blender(cfg);
            cfg.settings.slideshow_interval_secs = 1;
        });
        f.player.open_files([&p1, &broken, &p3]).unwrap();
        wait_for(20, "the first picture", || loaded(&f) == 1);
        assert!(f.player.set_slideshow(true).unwrap());
        // Like a broken picture: the notice of the refusal is the skip, and the show reaches the last one.
        wait_for(20, "the last picture", || {
            loaded(&f) == 2 && f.rec.loaded.lock().unwrap()[1].path == p3.to_string_lossy()
        });
        assert_eq!(preparing(&f), [true, false]);
        assert_eq!(f.rec.skipped.lock().unwrap().len(), 1);
        assert!(f.rec.model_refused.lock().unwrap().is_empty());
        f.player.shutdown();
    });
}

#[test]
fn a_step_to_a_refused_blend_file_leaves_the_playlist_on_it_like_any_unreadable_file() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let obj = dir.path().join("01.obj");
        std::fs::write(&obj, TRIANGLE).unwrap();
        blend_file(dir.path(), "02.blend", "fail");
        let f = start(&dll, with_blender);
        f.player.open(&obj).unwrap();
        wait_for(20, "the model", || loaded(&f) == 1);
        assert_eq!(f.player.folder_position(), Some((0, 2)));

        // The step is accepted at once; the file that was open is still open.
        assert!(f.player.next_in_folder().unwrap());
        assert_eq!(
            f.player.state().path.as_deref(),
            Some(&*obj.to_string_lossy())
        );
        wait_for(20, "the refusal", || {
            !f.rec.model_refused.lock().unwrap().is_empty()
        });
        assert_eq!(preparing(&f), [true, false]);
        // What is on screen is still the first model, and the playlist stays on the file that failed:
        // the next step goes past it, as after a file that cannot be read at once.
        assert_eq!(
            f.player.state().path.as_deref(),
            Some(&*obj.to_string_lossy())
        );
        assert_eq!(f.player.folder_position(), Some((1, 2)));
        assert_eq!(loaded(&f), 1);
        assert!(f.player.previous_in_folder().unwrap());
        wait_for(20, "the first model again", || loaded(&f) == 2);
        f.player.shutdown();
    });
}

#[test]
fn the_end_of_the_file_that_plays_does_not_go_on_while_a_blend_file_is_prepared() {
    if !crate::common::paths::sample_or_skip("h264-1080p.mp4", true) {
        return;
    }
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let glb = made_glb(dir.path());
        let video = dir.path().join("01.mp4");
        std::fs::copy(crate::common::paths::sample("h264-1080p.mp4", true), &video).unwrap();
        let blend = ok_blend(dir.path(), "02.blend", &glb, 4000);
        let after = dir.path().join("03.obj");
        std::fs::write(&after, TRIANGLE).unwrap();
        let f = start(&dll, with_blender);
        f.player.set_repeat(Repeat::Off).unwrap();
        f.player.open_files([&video, &blend, &after]).unwrap();
        wait_for(20, "the video", || loaded(&f) == 1);
        let duration = f.rec.loaded.lock().unwrap()[0].duration;
        assert!(f.player.next_in_folder().unwrap());
        wait_for(10, "the notice", || preparing(&f) == [true]);
        // The video runs to its end while Blender works: nothing goes on to the next file and Blender is not stopped.
        f.player
            .seek_absolute_with(duration - 0.5, SeekPrecision::Exact)
            .unwrap();
        wait_for(10, "the end of the video", || {
            f.player.mpv_property("eof-reached").ok().as_deref() == Some("yes")
        });
        std::thread::sleep(Duration::from_millis(1000));
        assert!(!f.rec.eof.lock().unwrap().contains(&EndReason::Eof));
        assert_eq!(loaded(&f), 1);
        wait_for(30, "the model", || loaded(&f) == 2);
        assert_eq!(
            f.rec.loaded.lock().unwrap()[1].path,
            blend.to_string_lossy()
        );
        assert_eq!(runs(&blend), 1);
        f.player.shutdown();
    });
}

#[test]
fn the_end_of_the_file_that_plays_is_told_when_the_blend_file_is_refused() {
    if !crate::common::paths::sample_or_skip("h264-1080p.mp4", true) {
        return;
    }
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("01.mp4");
        std::fs::copy(crate::common::paths::sample("h264-1080p.mp4", true), &video).unwrap();
        let blend = blend_file(dir.path(), "02.blend", "fail 4000");
        let f = start(&dll, with_blender);
        f.player.set_repeat(Repeat::Off).unwrap();
        f.player.open_files([&video, &blend]).unwrap();
        wait_for(20, "the video", || loaded(&f) == 1);
        let duration = f.rec.loaded.lock().unwrap()[0].duration;
        assert!(f.player.next_in_folder().unwrap());
        wait_for(10, "the notice", || preparing(&f) == [true]);
        f.player
            .seek_absolute_with(duration - 0.5, SeekPrecision::Exact)
            .unwrap();
        wait_for(10, "the end of the video", || {
            f.player.mpv_property("eof-reached").ok().as_deref() == Some("yes")
        });
        std::thread::sleep(Duration::from_millis(500));
        assert!(!f.rec.eof.lock().unwrap().contains(&EndReason::Eof));
        // Blender gives up: the end that was held back is told now.
        wait_for(30, "the end of the file", || {
            f.rec.eof.lock().unwrap().contains(&EndReason::Eof)
        });
        assert_eq!(preparing(&f), [true, false]);
        f.player.shutdown();
    });
}

#[test]
fn a_hand_over_to_a_tv_does_not_wait_for_a_blend_file_that_is_refused() {
    if !crate::common::paths::sample_or_skip("h264-1080p.mp4", true) {
        return;
    }
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("01.mp4");
        std::fs::copy(crate::common::paths::sample("h264-1080p.mp4", true), &video).unwrap();
        let broken = blend_file(dir.path(), "02.blend", "fail");
        let f = start(&dll, with_blender);
        f.player.open_files([&video, &broken]).unwrap();
        wait_for(20, "the video", || loaded(&f) == 1);
        f.player.hand_over_next();
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "the refusal", || {
            !f.rec.model_refused.lock().unwrap().is_empty()
        });
        assert!(!f.player.is_handed_over());
        // The player is not held back for a TV that gets nothing: a pause and its end work.
        f.player.set_paused(true).unwrap();
        wait_for(5, "paused", || f.player.state().paused);
        f.player.set_paused(false).unwrap();
        wait_for(5, "playing", || !f.player.state().paused);
        f.player.shutdown();
    });
}
