//! Blender files against the real libmpv, with a stand-in program for Blender: the open returns at
//! once, the file that is open stays open, and another file, or the end of the player, stops Blender.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::common::mpv::run_mpv;
use crate::support::*;
use lanterna_core::model3d::{BlenderCommand, BlenderLookup, ModelFormat};
use lanterna_core::{MediaKind, PlayerConfig};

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

fn blend_file(dir: &Path, name: &str, script: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, script).unwrap();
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
