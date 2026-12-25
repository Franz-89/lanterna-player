//! 360 detection, projection state and view control.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::common::mpv::run_mpv;
use crate::common::paths::{sample, sample_or_skip};
use crate::support::*;
use lanterna_core::{
    CoreError, Projection, ProjectionKind, ProjectionOverride, ProjectionSource, StereoLayout,
    ViewState,
};

#[test]
fn detection_reads_every_sample_flavour() {
    if !sample_or_skip("360-equirect-mono.mp4", true) {
        return;
    }
    let d = |n: &str| lanterna_core::video360::projection::detect(&sample(n, true));
    let mono = d("360-equirect-mono.mp4").expect("V2 mono");
    assert_eq!(
        (mono.kind, mono.stereo),
        (ProjectionKind::Equirectangular, StereoLayout::Mono)
    );
    assert_eq!(
        (
            mono.yaw,
            mono.pitch,
            mono.roll,
            mono.coverage_h,
            mono.coverage_v
        ),
        (0.0, 0.0, 0.0, 360.0, 180.0)
    );
    assert_eq!(mono.source, ProjectionSource::Metadata);
    let mkv = d("360-equirect-mono.mkv").expect("MKV");
    assert_eq!(
        (mkv.kind, mkv.stereo),
        (ProjectionKind::Equirectangular, StereoLayout::Mono)
    );
    let v1 = d("360-equirect-v1.mp4").expect("Google V1");
    assert_eq!((v1.kind, v1.yaw), (ProjectionKind::Equirectangular, 90.0));
    let tb = d("360-equirect-stereo-tb.mp4").expect("top-bottom");
    assert_eq!(tb.stereo, StereoLayout::TopBottom);
    for flat in [
        "360-equirect-nometa.mp4",
        "h264-1080p.mp4",
        "hevc10-hdr10-2160p.mp4",
        "multi-audio-subs.mkv",
        "truncated.mp4",
        "subs.ass",
    ] {
        assert_eq!(d(flat), None, "{flat}");
    }
}

#[test]
fn media_info_and_state_report_the_projection() {
    if !sample_or_skip("360-equirect-mono.mp4", true) {
        return;
    }
    run_mpv(90, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(info.projection, Projection::flat());
        assert_eq!(f.player.projection(), Projection::flat());
        assert_eq!(f.player.view(), ViewState::default());
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        f.player.set_aspect_override(Some(4.0 / 3.0)).unwrap();
        f.player.set_fill_screen(true).unwrap();
        assert_eq!(
            f.player
                .mpv_property("panscan")
                .unwrap()
                .parse::<f64>()
                .unwrap(),
            1.0
        );
        assert!(
            f.player
                .mpv_property("video-aspect-override")
                .unwrap()
                .parse::<f64>()
                .unwrap()
                > 1.3
        );

        let info = open_and_wait(&f, "360-equirect-mono.mp4");
        assert_eq!(info.projection.kind, ProjectionKind::Equirectangular);
        assert!(info.projection.is_360());
        assert_eq!(f.player.projection(), info.projection);
        // Shader on, output stretched to the window for the shader.
        assert!(
            f.player
                .mpv_property("glsl-shaders")
                .unwrap()
                .contains("equirect.glsl")
        );
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "no");
        f.player.set_fill_screen(true).unwrap();
        assert_eq!(
            f.player
                .mpv_property("panscan")
                .unwrap()
                .parse::<f64>()
                .unwrap(),
            0.0
        );

        // Back to a flat file: everything restored.
        let info = open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(info.projection, Projection::flat());
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "yes");
        assert_eq!(
            f.player
                .mpv_property("panscan")
                .unwrap()
                .parse::<f64>()
                .unwrap(),
            0.0
        );

        // MKV, V1 (initial heading 90) and top-bottom stereo.
        assert_eq!(
            open_and_wait(&f, "360-equirect-mono.mkv").projection.kind,
            ProjectionKind::Equirectangular
        );
        let v1 = open_and_wait(&f, "360-equirect-v1.mp4");
        assert_eq!(v1.projection.yaw, 90.0);
        assert_eq!(
            f.player.view().yaw,
            90.0,
            "the view starts at the metadata direction"
        );
        let tb = open_and_wait(&f, "360-equirect-stereo-tb.mp4");
        assert_eq!(tb.projection.stereo, StereoLayout::TopBottom);
        assert!(
            f.player
                .mpv_property("glsl-shader-opts")
                .unwrap()
                .contains("eq_stereo=1")
        );
        // A file without metadata stays flat.
        assert_eq!(
            open_and_wait(&f, "360-equirect-nometa.mp4").projection,
            Projection::flat()
        );
        f.player.shutdown();
    });
}

#[test]
fn view_setters_clamp_wrap_and_reach_mpv() {
    if !sample_or_skip("360-equirect-mono.mp4", true) {
        return;
    }
    run_mpv(90, |dll| {
        let f = start(&dll, |_| {});
        // Not a 360 video: calls are accepted and change nothing.
        open_and_wait(&f, "h264-1080p.mp4");
        f.player.set_view(10.0, 10.0, 60.0).unwrap();
        assert_eq!(f.player.view(), ViewState::default());

        open_and_wait(&f, "360-equirect-mono.mp4");
        assert_eq!(f.player.view(), ViewState::default());
        f.player.set_view(190.0, 120.0, 10.0).unwrap();
        let v = f.player.view();
        assert_eq!((v.yaw, v.pitch, v.fov), (-170.0, 90.0, 25.0));
        f.player.set_view(10.0, -20.0, 200.0).unwrap();
        assert_eq!(
            (
                f.player.view().yaw,
                f.player.view().pitch,
                f.player.view().fov
            ),
            (10.0, -20.0, 120.0)
        );
        f.player.set_view(0.0, 0.0, 90.0).unwrap();
        f.player.rotate_view(175.0, 100.0).unwrap();
        f.player.rotate_view(10.0, 0.0).unwrap();
        let v = f.player.view();
        assert_eq!((v.yaw, v.pitch), (-175.0, 90.0));
        f.player.zoom_view(2.0).unwrap();
        assert_eq!(f.player.view().fov, 45.0);
        f.player.zoom_view(100.0).unwrap();
        assert_eq!(f.player.view().fov, 25.0);
        f.player.zoom_view(0.01).unwrap();
        assert_eq!(f.player.view().fov, 120.0);
        assert!(matches!(
            f.player.zoom_view(0.0),
            Err(CoreError::InvalidArgument(_))
        ));
        assert!(f.player.set_view(f64::NAN, 0.0, 90.0).is_err());
        // The latest value reaches mpv through the view thread.
        f.player.set_view(33.0, 22.0, 70.0).unwrap();
        wait_for(5, "view pushed to mpv", || {
            let o = f
                .player
                .mpv_property("glsl-shader-opts")
                .unwrap_or_default();
            o.contains("eq_yaw=33.0000")
                && o.contains("eq_pitch=22.0000")
                && o.contains("eq_fov=70.0000")
        });
        f.player.reset_view().unwrap();
        assert_eq!(f.player.view(), ViewState::default());
        wait_for(5, "reset pushed", || {
            f.player
                .mpv_property("glsl-shader-opts")
                .unwrap_or_default()
                .contains("eq_yaw=0.0000")
        });

        // A burst of updates (a fast drag) returns at once and the last one wins.
        let t = Instant::now();
        for i in 0..2000 {
            f.player.rotate_view(0.05, 0.0).unwrap();
            let _ = i;
        }
        assert!(
            t.elapsed() < Duration::from_millis(100),
            "2000 view updates took {:?}",
            t.elapsed()
        );
        let want = f.player.view();
        wait_for(5, "last value pushed", || {
            f.player
                .mpv_property("glsl-shader-opts")
                .unwrap_or_default()
                .contains(&format!("eq_yaw={:.4}", want.yaw))
        });
        f.player.shutdown();
    });
}

#[test]
fn the_look_drags_coasts_and_resets_through_the_player() {
    if !sample_or_skip("360-equirect-mono.mp4", true) {
        return;
    }
    run_mpv(90, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "360-equirect-mono.mp4");
        let size = (1920.0, 1080.0);
        let p = &f.player;

        p.look_begin((0.0, 0.0));
        assert!(p.look_is_dragging());
        for i in 1..=10 {
            let moved = p.look_move((f64::from(i) * 20.0, 0.0), f64::from(i) * 0.01, size);
            assert!(moved);
        }
        assert!(p.view().yaw < 0.0, "dragging right turns the view left");
        assert!(p.look_end(0.105, true));
        assert!(!p.look_is_dragging() && p.look_is_moving());

        // The coast runs down on its own and the view stops.
        let mut now = 0.105;
        while p.look_tick(now) {
            now += 0.016;
            assert!(now < 20.0);
        }
        assert!(!p.look_is_moving());

        // The reset ends exactly on the initial view.
        assert!(p.look_reset(now));
        assert!(p.look_tick(now + 0.1));
        assert!(!p.look_tick(now + 0.3));
        assert_eq!(p.view(), ViewState::default());
        assert!(!p.look_reset(now + 1.0), "already there");

        // A key or a new file stops what moves by itself.
        p.set_view(40.0, 0.0, 90.0).unwrap();
        assert!(p.look_reset(now + 2.0));
        p.look_cancel();
        assert!(!p.look_is_moving());
        p.set_view(40.0, 0.0, 90.0).unwrap();
        assert!(p.look_reset(now + 3.0));
        open_and_wait(&f, "h264-1080p.mp4");
        assert!(!p.look_is_moving());
        f.player.shutdown();
    });
}

#[test]
fn projection_override_on_a_flat_file_and_back() {
    if !sample_or_skip("360-equirect-nometa.mp4", true) {
        return;
    }
    run_mpv(90, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "360-equirect-nometa.mp4");
        assert_eq!(info.projection, Projection::flat());
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");

        f.player
            .set_projection(Some(ProjectionOverride::Equirectangular {
                stereo: StereoLayout::Mono,
            }))
            .unwrap();
        let p = f.player.projection();
        assert!(p.is_360() && p.source == ProjectionSource::Override);
        // The player keeps one pending notice and the event thread delivers the latest, so each
        // change has to be heard before the next one or two of them merge into one call.
        wait_for(5, "first projection heard", || {
            !f.rec.projections.lock().unwrap().is_empty()
        });
        assert!(
            f.player
                .mpv_property("glsl-shaders")
                .unwrap()
                .contains("equirect.glsl")
        );
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "no");
        f.player.set_view(40.0, 0.0, 60.0).unwrap();
        assert_eq!(f.player.view().yaw, 40.0);

        // Switching between overrides keeps the shader, restarts the view and tells the listener.
        f.player
            .set_projection(Some(ProjectionOverride::Equirectangular180 {
                stereo: StereoLayout::TopBottom,
            }))
            .unwrap();
        assert_eq!(f.player.view(), ViewState::default());
        wait_for(5, "second projection heard", || {
            f.rec.projections.lock().unwrap().len() >= 2
        });
        let o = f.player.mpv_property("glsl-shader-opts").unwrap();
        assert!(
            o.contains("eq_cov_h=180.0000") && o.contains("eq_stereo=1"),
            "{o}"
        );

        f.player.set_projection(None).unwrap();
        assert_eq!(f.player.projection(), Projection::flat());
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "yes");
        wait_for(5, "listener told", || {
            f.rec.projections.lock().unwrap().len() >= 3
        });
        let seen = f.rec.projections.lock().unwrap().clone();
        assert!(
            seen[0].is_360() && seen[1].coverage_h == 180.0 && seen[2] == Projection::flat(),
            "{seen:?}"
        );

        // Forcing flat on a real 360 file, then automatic again; an override does not survive another file.
        open_and_wait(&f, "360-equirect-mono.mp4");
        assert!(f.player.projection().is_360());
        f.player
            .set_projection(Some(ProjectionOverride::Flat))
            .unwrap();
        assert!(!f.player.projection().is_360());
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        f.player.set_projection(None).unwrap();
        assert!(f.player.projection().is_360());
        f.player
            .set_projection(Some(ProjectionOverride::Flat))
            .unwrap();
        let info = open_and_wait(&f, "360-equirect-mono.mkv");
        assert!(
            info.projection.is_360(),
            "the override was for the previous file"
        );
        f.player.shutdown();
    });
}

/// The capture of the window hides the subtitles for as long as it takes: what the user chose meanwhile
/// is what counts afterwards.
#[test]
fn subtitles_switched_during_a_360_screenshot_stay_as_chosen() {
    if !sample_or_skip("360-equirect-mono.mp4", true) {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "360-equirect-mono.mp4");
        let out = f.data.path().join("360.png");
        for round in 0..300u64 {
            let (player, out) = (f.player.clone(), out.clone());
            f.player.set_subtitle_visibility(true).unwrap();
            let shot = std::thread::spawn(move || player.screenshot(&out));
            std::thread::sleep(Duration::from_micros(round % 60 * 20));
            let visible = round % 3 == 0;
            f.player.set_subtitle_visibility(visible).unwrap();
            let _ = shot.join().unwrap();
            assert_eq!(
                f.player.mpv_property("sub-visibility").unwrap(),
                if visible { "yes" } else { "no" },
                "round {round}"
            );
        }
        f.player.shutdown();
    });
}

#[test]
fn screenshot_of_a_360_video_does_not_break_headless() {
    if !sample_or_skip("360-equirect-mono.mp4", true) {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "360-equirect-mono.mp4");
        // Headless (vo=null): must be an error or a file, never a hang or panic.
        let out = f.data.path().join("shot.png");
        let _ = f.player.screenshot(&out);
        f.player.shutdown();
    });
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

#[test]
fn normal_files_pay_nothing_for_360_detection() {
    run_mpv(120, |dll| {
        // The detector alone: a few small reads on every normal file, nothing for other extensions.
        for name in [
            "h264-1080p.mp4",
            "hevc10-hdr10-2160p.mp4",
            "multi-audio-subs.mkv",
        ] {
            let path = sample(name, true);
            if !path.is_file() {
                continue;
            }
            let runs: Vec<Duration> = (0..30)
                .map(|_| {
                    let t = Instant::now();
                    assert_eq!(lanterna_core::video360::projection::detect(&path), None);
                    t.elapsed()
                })
                .collect();
            let m = median(runs);
            eprintln!("detect({name}) median {m:?}");
            assert!(
                m < Duration::from_millis(5),
                "detection of {name} took {m:?}"
            );
        }
        // Whole load: the same file with and without an extension the detector looks at.
        let src = sample("h264-1080p.mp4", true);
        if !src.is_file() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let with = dir.path().join("a.mp4");
        let without = dir.path().join("a.mpeg4");
        std::fs::copy(&src, &with).unwrap();
        std::fs::copy(&src, &without).unwrap();
        let f = start(&dll, |_| {});
        let load_time = |p: &Path| {
            let before = f.rec.loaded.lock().unwrap().len();
            let t = Instant::now();
            f.player.open(p).unwrap();
            wait_for(20, "loaded", || f.rec.loaded.lock().unwrap().len() > before);
            t.elapsed()
        };
        let _ = load_time(&with); // warm the shader cache and the file cache
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for _ in 0..7 {
            a.push(load_time(&with));
            b.push(load_time(&without));
        }
        // The fastest load of each is compared, with room for a slow virtual machine: the detection itself takes microseconds (see above).
        let (ma, mb) = (
            a.iter().min().copied().unwrap(),
            b.iter().min().copied().unwrap(),
        );
        eprintln!("load: with detection {ma:?}, without {mb:?}");
        assert!(
            ma < mb + Duration::from_millis(100),
            "detection added {:?}",
            ma.saturating_sub(mb)
        );
        f.player.shutdown();
    });
}
