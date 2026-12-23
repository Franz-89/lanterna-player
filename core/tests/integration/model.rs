//! 3D models against the real libmpv: a model is an open file that mpv never loads.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::common::mpv::run_mpv;
use crate::common::paths::sample_or_skip;
use crate::support::*;
use lanterna_core::model3d::DepthRange;
use lanterna_core::{CoreError, InfoField, MediaKind};

const TRIANGLE: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
/// A PLY with vertices and no faces: a point cloud, which the loaders do not draw.
const POINT_CLOUD: &str = "ply\nformat ascii 1.0\nelement vertex 1\nproperty float x\nproperty float y\nproperty float z\nend_header\n0 0 0\n";

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

fn loaded_count(f: &Fixture) -> usize {
    f.rec.loaded.lock().unwrap().len()
}

fn open_model(f: &Fixture, path: &Path) -> lanterna_core::MediaInfo {
    let before = loaded_count(f);
    f.player.open(path).unwrap();
    wait_for(20, "model loaded", || loaded_count(f) > before);
    f.rec.loaded.lock().unwrap().last().unwrap().clone()
}

fn quiet(f: &Fixture) {
    assert!(
        f.rec.eof.lock().unwrap().is_empty(),
        "{:?}",
        f.rec.eof.lock().unwrap()
    );
    assert!(
        f.rec.errors.lock().unwrap().is_empty(),
        "{:?}",
        f.rec.errors.lock().unwrap()
    );
}

#[test]
fn a_model_opens_from_an_idle_player_and_nothing_of_mpv_reaches_the_listener() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let obj = write(dir.path(), "triangle.obj", TRIANGLE);
        let f = start(&dll, |_| {});
        let info = open_model(&f, &obj);

        assert_eq!(info.kind, MediaKind::Model);
        assert_eq!(info.path, obj.to_string_lossy());
        assert_eq!(
            (info.duration, info.video_width, info.video_height),
            (0.0, 0, 0)
        );
        assert!(
            info.tracks.is_empty() && info.chapters.is_empty() && info.resume_position.is_none()
        );
        let details = info.model.expect("model details");
        assert_eq!(
            (details.triangles, details.vertices, details.parts),
            (1, 3, 1)
        );
        assert!(details.warnings.is_empty() && details.file_size == TRIANGLE.len() as u64);

        let st = f.player.state();
        assert_eq!(st.path.as_deref(), Some(&*obj.to_string_lossy()));
        assert_eq!((st.position, st.duration), (0.0, 0.0));
        assert!(!st.eof_reached && !st.buffering && st.audio_track.is_none());
        assert!(f.player.model().is_some());
        assert!(
            f.player
                .model_frame(800.0, 600.0, DepthRange::MinusOneToOne)
                .is_some()
        );

        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(loaded_count(&f), 1);
        quiet(&f);
        f.player.shutdown();
    });
}

#[test]
fn a_video_then_a_model_then_a_video_plays_on_with_the_volume_and_no_pause_left_over() {
    run_mpv(120, |dll| {
        if !sample_or_skip("multi-audio-subs.mkv", true) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let obj = write(dir.path(), "triangle.obj", TRIANGLE);
        let f = start(&dll, |_| {});
        open_and_wait(&f, "multi-audio-subs.mkv");
        f.player.set_volume(55.0).unwrap();
        wait_for(10, "volume", || {
            (f.player.state().volume - 55.0).abs() < 0.5
        });

        open_model(&f, &obj);
        // Commands for the file mpv played do nothing now; the volume is the player's own.
        f.player.set_paused(true).unwrap();
        f.player.toggle_pause().unwrap();
        f.player.set_paused(true).unwrap();
        f.player.seek_absolute(5.0).unwrap();
        f.player.set_volume(40.0).unwrap();
        wait_for(10, "volume while a model is open", || {
            (f.player.state().volume - 40.0).abs() < 0.5
        });
        f.player.set_volume(55.0).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert!(!f.player.state().paused, "a pause must not be set");
        assert_eq!(f.player.state().position, 0.0);

        let before = loaded_count(&f);
        f.player
            .open(&crate::common::paths::sample("multi-audio-subs.mkv", true))
            .unwrap();
        wait_for(20, "video loaded", || loaded_count(&f) > before);
        assert_eq!(
            f.rec.loaded.lock().unwrap().last().unwrap().kind,
            MediaKind::Video
        );
        assert!(f.player.model().is_none());
        wait_for(10, "video plays", || {
            let st = f.player.state();
            !st.paused && st.position > 0.3
        });
        assert!((f.player.state().volume - 55.0).abs() < 0.5);
        assert!(f.player.state().duration > 5.0);
        f.player.shutdown();
    });
}

#[test]
fn a_refused_model_leaves_the_open_model_and_the_playing_video() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let first = write(dir.path(), "a.obj", TRIANGLE);
        let cloud = write(dir.path(), "cloud.ply", POINT_CLOUD);
        let broken = write(dir.path(), "empty.obj", "# nothing\n");
        let missing = dir.path().join("gone.obj");
        let f = start(&dll, |_| {});
        open_model(&f, &first);
        let model = f.player.model().unwrap();

        let err = f
            .player
            .open(&cloud)
            .expect_err("a point cloud is not drawn");
        assert!(err.is_open_refused(), "{err}");
        assert_eq!(err.unsupported_model_feature(), Some("point clouds"));
        assert!(matches!(
            f.player.open(&broken),
            Err(CoreError::InvalidModel(_))
        ));
        assert!(
            f.player
                .open(&missing)
                .expect_err("missing")
                .is_open_refused()
        );
        assert!(
            std::sync::Arc::ptr_eq(&model, &f.player.model().unwrap()),
            "the first model is still the open file"
        );
        assert_eq!(
            f.player.state().path.as_deref(),
            Some(&*first.to_string_lossy())
        );
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(loaded_count(&f), 1);

        // The same while a video plays.
        if sample_or_skip("multi-audio-subs.mkv", true) {
            open_and_wait(&f, "multi-audio-subs.mkv");
            let before = loaded_count(&f);
            assert!(f.player.open(&cloud).is_err());
            std::thread::sleep(Duration::from_millis(500));
            assert_eq!(loaded_count(&f), before);
            assert!(f.player.model().is_none());
            wait_for(10, "still playing", || f.player.state().position > 0.3);
            quiet(&f);
        }
        f.player.shutdown();
    });
}

#[test]
fn opening_a_model_during_playback_gives_one_loaded_event_and_no_end_or_error() {
    run_mpv(120, |dll| {
        if !sample_or_skip("multi-audio-subs.mkv", true) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let obj = write(dir.path(), "triangle.obj", TRIANGLE);
        let f = start(&dll, |_| {});
        open_and_wait(&f, "multi-audio-subs.mkv");
        wait_for(10, "playing", || f.player.state().position > 0.3);
        let before = loaded_count(&f);
        let log_before = f.rec.log.lock().unwrap().len();

        open_model(&f, &obj);
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(loaded_count(&f), before + 1, "exactly one loaded event");
        let events = f.rec.log.lock().unwrap()[log_before..]
            .iter()
            .map(|(_, ev)| *ev)
            .collect::<Vec<_>>();
        assert!(
            events
                .iter()
                .all(|ev| *ev == Ev::Loaded || *ev == Ev::TracksChanged),
            "{events:?}"
        );
        assert_eq!(events.iter().filter(|ev| **ev == Ev::Loaded).count(), 1);
        quiet(&f);
        let st = f.player.state();
        assert_eq!((st.position, st.duration), (0.0, 0.0));
        assert_eq!(st.path.as_deref(), Some(&*obj.to_string_lossy()));
        f.player.shutdown();
    });
}

#[test]
fn next_and_previous_walk_the_models_of_the_folder_only() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let a = write(dir.path(), "a.obj", TRIANGLE);
        write(dir.path(), "b.obj", TRIANGLE);
        let cloud = write(dir.path(), "c.ply", POINT_CLOUD);
        write(dir.path(), "d.obj", TRIANGLE);
        // Neighbours that are not models, and the side files of a glTF.
        write(dir.path(), "clip.mkv", "not a video");
        write(dir.path(), "song.mp3", "not a song");
        write(dir.path(), "d.bin", "side file");
        write(dir.path(), "texture.png", "side file");
        let f = start(&dll, |_| {});
        open_model(&f, &a);
        let list = f.player.playlist().unwrap();
        assert_eq!(list.items().len(), 4, "{:?}", list.items());
        assert!(
            list.items()
                .iter()
                .all(|p| lanterna_core::media::formats::is_model_file(p))
        );
        assert!(!f.player.previous_in_folder().unwrap());

        assert!(f.player.next_in_folder().unwrap());
        wait_for(10, "b", || loaded_count(&f) == 2);
        assert!(f.rec.loaded.lock().unwrap()[1].path.ends_with("b.obj"));
        // A model that cannot be loaded is an error and the open one stays.
        let err = f
            .player
            .next_in_folder()
            .expect_err("c.ply is a point cloud");
        assert_eq!(
            err.unsupported_model_feature(),
            Some("point clouds"),
            "{cloud:?}"
        );
        assert!(
            f.player
                .state()
                .path
                .as_deref()
                .is_some_and(|p| p.ends_with("b.obj"))
        );
        // The user steps on past it.
        assert!(f.player.next_in_folder().unwrap());
        wait_for(10, "d", || loaded_count(&f) == 3);
        assert!(f.rec.loaded.lock().unwrap()[2].path.ends_with("d.obj"));
        assert!(!f.player.next_in_folder().unwrap());
        assert!(f.player.previous_in_folder().is_err());
        assert!(f.player.previous_in_folder().unwrap());
        wait_for(10, "b again", || loaded_count(&f) == 4);
        assert!(f.rec.loaded.lock().unwrap()[3].path.ends_with("b.obj"));
        quiet(&f);
        f.player.shutdown();
    });
}

#[test]
fn commands_for_the_playing_file_do_nothing_while_a_model_is_open() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let obj = write(dir.path(), "triangle.obj", TRIANGLE);
        let f = start(&dll, |_| {});
        let p = &f.player;
        open_model(&f, &obj);

        p.set_paused(true).unwrap();
        p.toggle_pause().unwrap();
        p.seek_absolute(3.0).unwrap();
        p.seek_relative(3.0).unwrap();
        p.frame_step().unwrap();
        p.frame_back_step().unwrap();
        p.next_chapter().unwrap();
        p.set_speed(2.0).unwrap();
        p.set_rotation(90).unwrap();
        p.set_aspect_override(Some(2.0)).unwrap();
        p.set_fill_screen(true).unwrap();
        p.select_audio(1).unwrap();
        p.select_subtitle(Some(1)).unwrap();
        p.set_subtitle_delay(1.0).unwrap();
        assert!(
            !p.set_ab_loop(&obj.to_string_lossy(), Some((1.0, 2.0)))
                .unwrap()
        );
        assert!(!p.set_slideshow(true).unwrap());
        assert_eq!(
            p.add_subtitle_file(&dir.path().join("x.srt")).ok(),
            Some(())
        );
        assert!(matches!(p.cast_media(), Err(CoreError::Unsupported(_))));
        assert!(matches!(
            p.screenshot(&dir.path().join("shot.png")),
            Err(CoreError::Unsupported(_))
        ));
        assert!(p.statistics().unwrap().is_none());
        // The panel of a model says what the model is, not what the file that played was.
        let info = p.image_info().unwrap().expect("the rows of the model");
        assert!(info.iter().any(|r| r.field == InfoField::Triangles));
        assert!(!p.motion_available());
        std::thread::sleep(Duration::from_millis(300));
        let st = p.state();
        assert!(!st.paused && st.speed == 1.0 && st.position == 0.0);
        assert!(!st.eof_reached);

        // The leftovers of the commands above would show on the next video: mpv holds none of them.
        let property = |name: &str| p.mpv_property(name).unwrap();
        assert_eq!(property("pause"), "no");
        assert_eq!(property("panscan").parse::<f64>().unwrap(), 0.0);
        assert!(
            property("video-aspect-override").parse::<f64>().unwrap() < 0.0,
            "no override was set"
        );

        // Volume and mute are global and allowed.
        p.set_muted(true).unwrap();
        wait_for(10, "mute", || p.state().muted);
        p.set_muted(false).unwrap();
        wait_for(10, "unmute", || !p.state().muted);

        // The model keeps its own view.
        p.model_key_orbit(1.0, 0.0);
        assert!(p.model_tick(1.0));
        p.model_set_wireframe(true);
        assert_eq!(p.model_state().map(|s| s.wireframe), Some(true));
        quiet(&f);
        f.player.shutdown();
    });
}

/// A mono 8-bit WAV of `secs` seconds of silence: a real file mpv plays to its end.
fn wav(secs: u32) -> Vec<u8> {
    let data = 8000 * secs;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&8000u32.to_le_bytes());
    out.extend_from_slice(&8000u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    out.resize(out.len() + data as usize, 0x80);
    out
}

#[test]
fn a_file_played_to_its_end_then_a_model_then_a_file_plays_and_is_not_paused() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let short = dir.path().join("short.wav");
        std::fs::write(&short, wav(1)).unwrap();
        let long = dir.path().join("long.wav");
        std::fs::write(&long, wav(8)).unwrap();
        let obj = write(dir.path(), "t.obj", TRIANGLE);
        let f = start(&dll, |_| {});
        f.player.open(&short).unwrap();
        wait_for(20, "the clip ends", || {
            let st = f.player.state();
            st.eof_reached && st.paused
        });

        open_model(&f, &obj);
        let before = loaded_count(&f);
        f.player.open(&long).unwrap();
        wait_for(20, "the next clip loads", || loaded_count(&f) > before);
        wait_for(10, "it plays", || {
            let st = f.player.state();
            !st.paused && st.position > 0.3
        });
        assert!(f.player.model().is_none());
        f.player.shutdown();
    });
}

#[test]
fn the_models_own_calls_never_wait_for_the_file_lock() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let obj = write(dir.path(), "triangle.obj", TRIANGLE);
        let f = start(&dll, |_| {});
        open_model(&f, &obj);
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let player = f.player.clone();
        let holder = std::thread::spawn(move || {
            player.with_file_locked(|| {
                held_tx.send(()).unwrap();
                let _ = release_rx.recv();
            });
        });
        held_rx.recv().unwrap();
        let p = &f.player;
        assert!(
            p.model_frame(640.0, 480.0, DepthRange::MinusOneToOne)
                .is_some()
        );
        assert!(p.model().is_some());
        let _ = p.model_tick(0.0);
        let _ = p.model_is_animating();
        p.model_set_wireframe(true);
        assert_eq!(p.model_state().map(|s| s.wireframe), Some(true));
        release_tx.send(()).unwrap();
        holder.join().unwrap();
        f.player.shutdown();
    });
}

#[test]
fn a_selection_starting_with_an_unreadable_model_opens_the_next_file_or_reports_the_model() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let broken = write(dir.path(), "a.obj", "# nothing\n");
        let good = write(dir.path(), "b.obj", TRIANGLE);
        let f = start(&dll, |_| {});
        f.player.open_files([&broken, &good]).unwrap();
        wait_for(20, "the readable model opens", || loaded_count(&f) == 1);
        assert!(f.rec.loaded.lock().unwrap()[0].path.ends_with("b.obj"));

        let also_broken = write(dir.path(), "c.obj", "# nothing either\n");
        let err = f
            .player
            .open_files([&broken, &also_broken])
            .expect_err("none opens");
        assert!(matches!(err, CoreError::InvalidModel(_)), "{err}");
        assert!(
            f.player
                .state()
                .path
                .as_deref()
                .is_some_and(|p| p.ends_with("b.obj"))
        );
        f.player.shutdown();
    });
}

#[test]
fn a_projection_choice_while_a_model_is_open_is_not_kept_for_the_next_file() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let obj = write(dir.path(), "triangle.obj", TRIANGLE);
        let f = start(&dll, |_| {});
        open_model(&f, &obj);
        f.player
            .set_projection(Some(lanterna_core::ProjectionOverride::Equirectangular {
                stereo: lanterna_core::StereoLayout::Mono,
            }))
            .unwrap();
        assert!(!f.player.projection().is_360());
        f.player.shutdown();
    });
}

#[test]
fn the_layers_the_user_switched_off_stay_off_for_the_next_model_and_a_missing_layer_is_not_switchable()
 {
    use lanterna_core::model3d::ModelLayer;
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "lamp.mtl",
            "newmtl lamp\nKd 0.8 0.4 0.2\nKe 0.5 0.5 0.5\n",
        );
        let lamp = write(
            dir.path(),
            "lamp.obj",
            &format!("mtllib lamp.mtl\nusemtl lamp\n{TRIANGLE}"),
        );
        let bare = write(dir.path(), "bare.obj", TRIANGLE);
        let f = start(&dll, |_| {});
        let p = &f.player;

        open_model(&f, &lamp);
        let state = p.model_state().unwrap();
        assert!(state.available.contains(ModelLayer::Glow) && state.layers == state.available);
        p.model_toggle_layer(ModelLayer::Glow);
        assert!(!p.model_state().unwrap().layers.contains(ModelLayer::Glow));

        // A model with no layers shows its plain picture, and a switch it cannot make is ignored.
        open_model(&f, &bare);
        let state = p.model_state().unwrap();
        assert!(state.available.is_empty() && state.layers.is_empty());
        p.model_toggle_layer(ModelLayer::Glow);
        let frame = p
            .model_frame(640.0, 480.0, DepthRange::MinusOneToOne)
            .unwrap();
        assert!(frame.layers.contains(ModelLayer::Glow), "the plain picture");

        // The choice of the first model is what the next one with the layer opens with.
        open_model(&f, &lamp);
        let state = p.model_state().unwrap();
        assert!(!state.layers.contains(ModelLayer::Glow));
        assert!(state.layers.contains(ModelLayer::Color));
        quiet(&f);
    });
}
