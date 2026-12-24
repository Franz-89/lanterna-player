//! Integration tests with real video output: a visible Win32 window, `wid`, `vo=gpu-next`,
//! `gpu-api=d3d11` and hardware decoding, set up the way the Windows app does it. Windows only.
//! Skipped (with a message) when libmpv is missing. Run with `--test-threads=1`.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lanterna_core::image::HdrScreen;
use lanterna_core::media::log_video::{self, LogColors, LogProfile};
use lanterna_core::{
    EndReason, MediaInfo, PlaybackState, Player, PlayerConfig, PlayerListener, ProjectionKind,
    SeekPrecision, Settings,
};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

mod common;
#[path = "common/heif.rs"]
#[allow(dead_code)]
mod heif_files;
#[allow(dead_code)]
#[path = "common/window.rs"]
mod window;
use common::mpv::run_mpv;
use common::paths::{sample, sample_or_skip};
use common::poll::poll_until;
use window::{TestWindow, pump};

const WIN_W: i32 = 640;
const WIN_H: i32 = 360;

/// Polls `cond` while pumping the window's messages.
fn wait_for(secs: u64, what: &str, mut cond: impl FnMut() -> bool) {
    let found = poll_until(Duration::from_secs(secs), Duration::from_millis(15), || {
        pump();
        cond()
    });
    if !found {
        panic!("timed out waiting for: {what}");
    }
}

fn settle(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        pump();
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[derive(Default)]
struct Recorder {
    loaded: Mutex<Vec<MediaInfo>>,
    errors: Mutex<Vec<String>>,
    restarts: AtomicUsize,
    slow: AtomicUsize,
    log_notices: Mutex<Vec<(String, String)>>,
}

impl PlayerListener for Recorder {
    fn on_state_changed(&self, _state: PlaybackState) {}
    fn on_end_of_file(&self, _reason: EndReason) {}
    fn on_file_loaded(&self, info: MediaInfo) {
        self.loaded.lock().unwrap().push(info);
    }
    fn on_error(&self, message: String) {
        self.errors.lock().unwrap().push(message);
    }
    fn on_playback_restarted(&self) {
        self.restarts.fetch_add(1, Ordering::SeqCst);
    }
    fn on_slow_playback(&self) {
        self.slow.fetch_add(1, Ordering::SeqCst);
    }
    fn on_log_colors_unavailable(&self, file: String, reason: String) {
        self.log_notices.lock().unwrap().push((file, reason));
    }
}

struct Rig {
    // Declared first so the window is destroyed after the player is gone.
    player: Arc<Player>,
    rec: Arc<Recorder>,
    data: tempfile::TempDir,
    win: TestWindow,
}

/// Starts a player the way `windows/src/video/engine.rs` does: `wid` plus `gpu-api=d3d11` over the core
/// defaults (`vo=gpu-next`, `hwdec=auto-safe`, shader cache in the data directory).
fn start(dll: &Path) -> Rig {
    start_in(dll, tempfile::tempdir().unwrap())
}

fn start_in(dll: &Path, data: tempfile::TempDir) -> Rig {
    start_with(dll, data, |_| {})
}

fn start_with(
    dll: &Path,
    data: tempfile::TempDir,
    configure: impl FnOnce(&mut PlayerConfig),
) -> Rig {
    let win = TestWindow::new(WIN_W, WIN_H);
    let mut cfg = PlayerConfig::new(dll.to_path_buf(), data.path().to_path_buf());
    cfg.wid = Some(win.wid());
    cfg.mpv_options = vec![
        ("gpu-api".to_string(), "d3d11".to_string()),
        // Uncompressed, unfiltered PNGs so the test can read pixels without an inflate implementation.
        ("screenshot-png-compression".to_string(), "0".to_string()),
        ("screenshot-png-filter".to_string(), "0".to_string()),
    ];
    // `LANTERNA_MAX_LOG` names a file for mpv's verbose log (which decoder opened each stream).
    if let Some(log) = std::env::var_os("LANTERNA_MAX_LOG") {
        cfg.mpv_options
            .push(("log-file".into(), log.to_string_lossy().into_owned()));
        cfg.mpv_options.push(("msg-level".into(), "all=v".into()));
    }
    if std::env::var_os("LANTERNA_DEFAULT_PNG").is_some() {
        cfg.mpv_options
            .retain(|(k, _)| !k.starts_with("screenshot-png"));
    }
    configure(&mut cfg);
    let rec = Arc::new(Recorder::default());
    let player = Player::new(cfg, rec.clone()).expect("player");
    Rig {
        player,
        rec,
        data,
        win,
    }
}

impl Rig {
    fn prop(&self, name: &str) -> String {
        self.player.mpv_property(name).unwrap_or_default()
    }

    fn num(&self, name: &str) -> f64 {
        self.prop(name).parse().unwrap_or(f64::NAN)
    }

    fn open(&self, name: &str) -> MediaInfo {
        let before = self.rec.loaded.lock().unwrap().len();
        self.player.open(&sample(name, true)).unwrap();
        wait_for(30, "file loaded", || {
            self.rec.loaded.lock().unwrap().len() > before
        });
        let info = self.rec.loaded.lock().unwrap().last().unwrap().clone();
        wait_for(30, "vo-configured", || self.prop("vo-configured") == "yes");
        info
    }

    /// Stops the player, returning how long that took, and checks the window is released.
    fn finish(self) -> (Duration, PathBuf) {
        let Rig {
            player,
            rec,
            data,
            win,
        } = self;
        let t = Instant::now();
        player.shutdown();
        drop(player);
        let took = t.elapsed();
        wait_for(10, "mpv's child window to go away", || !win.has_child());
        drop(win);
        let errors = rec.errors.lock().unwrap().clone();
        assert!(errors.is_empty(), "core errors: {errors:?}");
        let cache = data.path().join("shader-cache");
        // Keep the directory alive for the caller by leaking its guard into a path.
        let keep = data.keep();
        (took, keep.join(cache.file_name().unwrap()))
    }
}

/// Plays `name` for a while and checks that frames reach the screen.
fn assert_presents_frames(rig: &Rig, name: &str, expect_w: u32, expect_h: u32) {
    let info = rig.open(name);
    assert_eq!((info.video_width, info.video_height), (expect_w, expect_h));
    wait_for(30, "playback started", || {
        rig.rec.restarts.load(Ordering::SeqCst) > 0
    });
    let p = &rig.player;
    let t0 = rig.num("time-pos");
    wait_for(30, "time advances by 1s", || {
        rig.num("time-pos") - t0 >= 1.0 || p.state().position - t0 >= 1.0
    });
    wait_for(10, "estimated-vf-fps > 0", || {
        rig.num("estimated-vf-fps") > 0.0
    });
    assert_eq!(rig.prop("vo-configured"), "yes");
    assert_eq!(
        rig.prop("video-out-params/w").parse::<u32>().unwrap(),
        expect_w,
        "video-out-params/w"
    );
    assert_eq!(
        rig.prop("video-out-params/h").parse::<u32>().unwrap(),
        expect_h,
        "video-out-params/h"
    );
    assert_eq!(rig.prop("current-vo"), "gpu-next");
    let drops = rig.num("frame-drop-count") + rig.num("decoder-frame-drop-count");
    eprintln!(
        "{name}: fps={:.1} drops={drops} hwdec-current={} hwdec-interop={} pos={:.2}",
        rig.num("estimated-vf-fps"),
        rig.prop("hwdec-current"),
        rig.prop("hwdec-interop"),
        rig.num("time-pos")
    );
    assert!(
        drops <= 40.0,
        "too many dropped frames in the first seconds: {drops}"
    );
    let hw = rig.prop("hwdec-current");
    if hw.is_empty() || hw == "no" {
        eprintln!("WARNING: {name} is not hardware decoded on this machine (hwdec-current={hw:?})");
    }
}

#[test]
fn h264_1080p_presents_frames_and_fills_the_shader_cache() {
    run_mpv(90, |dll| {
        let rig = start(&dll);
        assert_presents_frames(&rig, "h264-1080p.mp4", 1920, 1080);
        let (took, cache) = rig.finish();
        eprintln!("shutdown+drop took {took:?}");
        assert!(took < Duration::from_secs(8), "shutdown took {took:?}");
        let files = std::fs::read_dir(&cache).map(|d| d.count()).unwrap_or(0);
        assert!(
            files > 0,
            "no files in the shader cache {}",
            cache.display()
        );
        let _ = std::fs::remove_dir_all(cache.parent().unwrap());
    });
}

#[test]
fn hevc10_hdr10_2160p_presents_frames() {
    run_mpv(120, |dll| {
        let rig = start(&dll);
        assert_presents_frames(&rig, "hevc10-hdr10-2160p.mp4", 3840, 2160);
        let (took, cache) = rig.finish();
        eprintln!("shutdown+drop took {took:?}");
        assert!(took < Duration::from_secs(8), "shutdown took {took:?}");
        let _ = std::fs::remove_dir_all(cache.parent().unwrap());
    });
}

#[test]
fn seek_pause_and_frame_step_work_while_rendering() {
    run_mpv(90, |dll| {
        let rig = start(&dll);
        rig.open("h264-1080p.mp4");
        let p = &rig.player;
        wait_for(30, "playing", || p.state().position > 0.3);

        p.set_paused(true).unwrap();
        wait_for(10, "paused", || {
            p.state().paused && rig.prop("pause") == "yes"
        });
        let frozen = rig.num("time-pos");
        settle(500);
        assert!(
            (rig.num("time-pos") - frozen).abs() < 0.001,
            "time moved while paused"
        );

        let restarts = rig.rec.restarts.load(Ordering::SeqCst);
        p.seek_absolute_with(5.0, SeekPrecision::Exact).unwrap();
        // Wait for the playback restart too: a frame step issued before it is swallowed by mpv.
        wait_for(20, "exact seek to 5s", || {
            (rig.num("time-pos") - 5.0).abs() < 0.05
                && rig.rec.restarts.load(Ordering::SeqCst) > restarts
        });
        assert_eq!(rig.prop("vo-configured"), "yes");

        let before = rig.num("time-pos");
        p.frame_step().unwrap();
        wait_for(10, "frame step forward", || {
            rig.num("time-pos") > before + 0.001
        });
        let after = rig.num("time-pos");
        assert!(
            after - before < 0.2,
            "a frame step moved {}s",
            after - before
        );
        assert!(p.state().paused, "frame-step must leave playback paused");
        p.frame_back_step().unwrap();
        wait_for(10, "frame step back", || {
            rig.num("time-pos") < after - 0.001
        });
        assert!(p.state().paused);

        // Seeking while playing keeps presenting frames.
        p.set_paused(false).unwrap();
        p.seek_absolute(10.0).unwrap();
        wait_for(20, "playing after the seek", || {
            rig.num("time-pos") > 10.5 && !rig.player.state().paused
        });
        wait_for(10, "frames after the seek", || {
            rig.num("estimated-vf-fps") > 0.0
        });
        assert_eq!(rig.prop("vo-configured"), "yes");
        rig.finish();
    });
}

// --- 360 ---------------------------------------------------------------------------------------

/// Reads an 8 or 16-bit RGB(A) PNG written without compression and without filtering.
fn read_png(path: &Path) -> (usize, usize, Vec<[u8; 3]>) {
    let b = std::fs::read(path).unwrap();
    assert_eq!(&b[..8], b"\x89PNG\r\n\x1a\n", "not a PNG");
    let (mut pos, mut w, mut h, mut bpp, mut depth, mut idat) =
        (8, 0usize, 0usize, 0usize, 1usize, Vec::new());
    while pos + 8 <= b.len() {
        let len = u32::from_be_bytes(b[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = &b[pos + 4..pos + 8];
        let data = &b[pos + 8..pos + 8 + len];
        match kind {
            b"IHDR" => {
                w = u32::from_be_bytes(data[0..4].try_into().unwrap()) as usize;
                h = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
                depth = usize::from(data[8]) / 8;
                assert!(depth == 1 || depth == 2, "bit depth {}", data[8]);
                bpp = match data[9] {
                    2 => 3,
                    6 => 4,
                    t => panic!("PNG colour type {t}"),
                } * depth;
            }
            b"IDAT" => idat.extend_from_slice(data),
            _ => {}
        }
        pos += 12 + len;
    }
    // zlib: 2 header bytes, then stored blocks (BTYPE 0) only.
    let mut raw = Vec::new();
    let mut i = 2;
    loop {
        let hdr = idat[i];
        assert_eq!(
            (hdr >> 1) & 3,
            0,
            "PNG is compressed; screenshot-png-compression=0 not honoured"
        );
        let len = u16::from_le_bytes([idat[i + 1], idat[i + 2]]) as usize;
        raw.extend_from_slice(&idat[i + 5..i + 5 + len]);
        i += 5 + len;
        if hdr & 1 == 1 {
            break;
        }
    }
    let stride = w * bpp;
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        assert_eq!(row[0], 0, "PNG row filter {}", row[0]);
        for x in 0..w {
            px.push([
                row[1 + x * bpp],
                row[1 + x * bpp + depth],
                row[1 + x * bpp + 2 * depth],
            ]);
        }
    }
    (w, h, px)
}

/// Mean colour of the square around the centre of a window screenshot.
fn centre_colour(rig: &Rig, file: &Path) -> (usize, usize, [f64; 3]) {
    let _ = std::fs::remove_file(file);
    rig.player
        .mpv_command(&["screenshot-to-file", file.to_str().unwrap(), "window"])
        .unwrap();
    let (w, h, px) = read_png(file);
    let (cx, cy, r) = (w / 2, h / 2, 12);
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for y in cy - r..=cy + r {
        for x in cx - r..=cx + r {
            for c in 0..3 {
                sum[c] += f64::from(px[y * w + x][c]);
            }
            n += 1.0;
        }
    }
    (w, h, [sum[0] / n, sum[1] / n, sum[2] / n])
}

fn is_red(c: [f64; 3]) -> bool {
    c[0] > 120.0 && c[0] > c[1] + 40.0 && c[0] > c[2] + 40.0
}

fn is_green(c: [f64; 3]) -> bool {
    c[1] > 90.0 && c[1] > c[0] + 40.0 && c[1] > c[2] + 40.0
}

fn is_blue(c: [f64; 3]) -> bool {
    c[2] > 120.0 && c[2] > c[0] + 60.0 && c[2] > c[1] + 40.0
}

fn is_yellow(c: [f64; 3]) -> bool {
    c[0] > 180.0 && c[1] > 110.0 && c[0] > c[2] + 100.0 && c[1] > c[2] + 60.0
}

fn is_purple(c: [f64; 3]) -> bool {
    c[0] > 70.0 && c[2] > 110.0 && c[0] > c[1] + 30.0 && c[2] > c[1] + 60.0
}

/// The grey-blue DOWN face of the test cube.
fn is_grey(c: [f64; 3]) -> bool {
    let (lo, hi) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    lo > 40.0 && hi < 140.0 && hi - lo < 45.0
}

/// Takes window screenshots until the centre colour satisfies `ok` (a changed view needs a redraw).
fn wait_for_centre(rig: &Rig, file: &Path, what: &str, ok: impl Fn([f64; 3]) -> bool) {
    let mut last = [0.0; 3];
    let end = Instant::now() + Duration::from_secs(15);
    while Instant::now() < end {
        let (w, h, c) = centre_colour(rig, file);
        assert_eq!(
            (w, h),
            (WIN_W as usize, WIN_H as usize),
            "window screenshot size"
        );
        last = c;
        if ok(c) {
            eprintln!("{what}: centre colour {c:?}");
            return;
        }
        settle(100);
    }
    panic!("{what}: centre colour stayed {last:?}");
}

#[test]
fn projection_360_renders_the_perspective_view_and_set_view_changes_it() {
    run_mpv(120, |dll| {
        let rig = start(&dll);
        let info = rig.open("360-equirect-mono.mp4");
        assert_eq!(info.projection.kind, ProjectionKind::Equirectangular);
        // The shader is installed and the view pushed to it.
        wait_for(15, "shader options", || {
            rig.prop("glsl-shader-opts").contains("eq_fov")
        });
        assert!(
            !rig.prop("glsl-shaders").is_empty(),
            "the projection shader is not active"
        );
        wait_for(30, "playback started", || {
            rig.rec.restarts.load(Ordering::SeqCst) > 0
        });
        rig.player.set_paused(true).unwrap();
        wait_for(10, "paused", || rig.prop("pause") == "yes");

        let shot = rig.data.path().join("window.png");
        rig.player.set_view(0.0, 0.0, 90.0).unwrap();
        wait_for_centre(&rig, &shot, "yaw 0 (north face)", is_red);
        assert_eq!(rig.prop("vo-configured"), "yes");

        rig.player.set_view(90.0, 0.0, 90.0).unwrap();
        wait_for_centre(&rig, &shot, "yaw 90 (east face)", is_green);

        rig.player.set_view(0.0, 0.0, 90.0).unwrap();
        wait_for_centre(&rig, &shot, "yaw 0 again", is_red);
        let (took, _) = rig.finish();
        eprintln!("shutdown+drop took {took:?}");
        assert!(took < Duration::from_secs(8), "shutdown took {took:?}");
    });
}

/// Levelling the horizon only turns dual fisheye videos: an equirectangular video draws exactly the
/// same pixels with the setting on and off.
#[test]
fn levelling_the_horizon_leaves_equirectangular_videos_untouched() {
    run_mpv(120, |dll| {
        let rig = start(&dll);
        let info = rig.open("360-equirect-mono.mp4");
        assert_eq!(info.projection.kind, ProjectionKind::Equirectangular);
        wait_for(15, "shader options", || {
            rig.prop("glsl-shader-opts").contains("eq_fov")
        });
        wait_for(30, "playback started", || {
            rig.rec.restarts.load(Ordering::SeqCst) > 0
        });
        rig.player.set_paused(true).unwrap();
        wait_for(10, "paused", || rig.prop("pause") == "yes");
        let shot = rig.data.path().join("window.png");
        rig.player.set_view(30.0, 10.0, 90.0).unwrap();
        wait_for_centre(&rig, &shot, "yaw 30", is_red);
        let take = |on: bool| {
            rig.player
                .update_settings(Settings {
                    level_horizon: on,
                    ..Settings::default()
                })
                .unwrap();
            settle(500);
            let opts = rig.prop("glsl-shader-opts");
            let _ = std::fs::remove_file(&shot);
            rig.player
                .mpv_command(&["screenshot-to-file", shot.to_str().unwrap(), "window"])
                .unwrap();
            (opts, read_png(&shot))
        };
        let (on_opts, on_px) = take(true);
        let (off_opts, off_px) = take(false);
        assert_eq!(on_opts, off_opts);
        assert_eq!(on_px.0, WIN_W as usize);
        assert!(
            on_px == off_px,
            "the picture changed when levelling was turned off"
        );
        rig.finish();
    });
}

/// The synthetic Insta360 preview (both lens circles side by side, known geometry: lens 1 looks at the
/// north face of the test cube, lens 2 at the south face) seen through the dual-fisheye shader: every
/// direction shows the matching face.
#[test]
fn dual_fisheye_insta360_preview_shows_the_matching_cube_faces() {
    cube_faces_of("insta360/LRV_20990101_000000_11_001.insv");
}

/// The same check with both lenses merged from two files, whichever of the two the user opens.
#[test]
fn dual_fisheye_insta360_pair_shows_the_matching_cube_faces() {
    cube_faces_of("insta360/VID_20990101_000000_00_001.insv");
    cube_faces_of("insta360/VID_20990101_000000_10_001.insv");
}

/// And with the two video tracks of one file.
#[test]
fn dual_fisheye_insta360_two_tracks_show_the_matching_cube_faces() {
    cube_faces_of("insta360/VID_20990101_000001_00_002.insv");
}

fn cube_faces_of(name: &'static str) {
    if !sample_or_skip(name, true) {
        return;
    }
    run_mpv(120, move |dll| {
        let rig = start(&dll);
        let info = rig.open(name);
        assert_eq!(info.projection.kind, ProjectionKind::DualFisheye);
        wait_for(15, "shader options", || {
            rig.prop("glsl-shader-opts").contains("eq_mode=1")
        });
        assert!(
            !rig.prop("glsl-shaders").is_empty(),
            "the projection shader is not active"
        );
        assert_eq!(rig.prop("keepaspect"), "no");
        wait_for(30, "playback started", || {
            rig.rec.restarts.load(Ordering::SeqCst) > 0
        });
        rig.player.set_paused(true).unwrap();
        wait_for(10, "paused", || rig.prop("pause") == "yes");

        let shot = rig.data.path().join("window.png");
        type Face = (f64, f64, &'static str, fn([f64; 3]) -> bool);
        let faces: [Face; 6] = [
            (0.0, 0.0, "yaw 0: north (lens 1)", is_red),
            (90.0, 0.0, "yaw 90: east (across the seam)", is_green),
            (180.0, 0.0, "yaw 180: south (lens 2)", is_blue),
            (
                -90.0,
                0.0,
                "yaw -90: west (across the other seam)",
                is_yellow,
            ),
            (0.0, 60.0, "pitch 60: up", is_purple),
            (0.0, -60.0, "pitch -60: down", is_grey),
        ];
        for (yaw, pitch, what, ok) in faces {
            rig.player.set_view(yaw, pitch, 90.0).unwrap();
            wait_for_centre(&rig, &shot, what, ok);
        }
        // A screenshot of the merged picture works too.
        let still = rig.data.path().join("still.png");
        rig.player.screenshot(&still).unwrap();
        wait_for(10, "screenshot file", || {
            std::fs::metadata(&still).is_ok_and(|m| m.len() > 1000)
        });
        rig.finish();
    });
}

/// A GoPro MAX file (the synthetic one: the test cube converted into the two cubemap tracks, N =
/// the front face) seen through the cubemap shader: every direction shows the matching face, also
/// across the stitch lines (yaw +-90, pitch +-60 over the faces that hold two halves).
#[test]
fn gopro_max_shows_the_matching_cube_faces() {
    let name = "gopro-max/GS010001.360";
    if !sample_or_skip(name, true) {
        return;
    }
    run_mpv(120, move |dll| {
        let rig = start(&dll);
        let info = rig.open(name);
        assert_eq!(info.projection.kind, ProjectionKind::Eac);
        wait_for(15, "shader options", || {
            rig.prop("glsl-shader-opts").contains("eq_mode=2")
        });
        assert!(
            !rig.prop("glsl-shaders").is_empty(),
            "the projection shader is not active"
        );
        wait_for(30, "playback started", || {
            rig.rec.restarts.load(Ordering::SeqCst) > 0
        });
        rig.player.set_paused(true).unwrap();
        wait_for(10, "paused", || rig.prop("pause") == "yes");
        let shot = rig.data.path().join("window.png");
        type Face = (f64, f64, &'static str, fn([f64; 3]) -> bool);
        let faces: [Face; 6] = [
            (0.0, 0.0, "yaw 0: north (front)", is_red),
            (90.0, 0.0, "yaw 90: east (right, stitch line)", is_green),
            (180.0, 0.0, "yaw 180: south (back)", is_blue),
            (-90.0, 0.0, "yaw -90: west (left, stitch line)", is_yellow),
            (0.0, 60.0, "pitch 60: up", is_purple),
            (0.0, -60.0, "pitch -60: down", is_grey),
        ];
        for (yaw, pitch, what, ok) in faces {
            rig.player.set_view(yaw, pitch, 90.0).unwrap();
            wait_for_centre(&rig, &shot, what, ok);
        }
        rig.finish();
    });
}

/// Saves screenshots of a real GoPro MAX file and measures its playback: only when
/// `LANTERNA_MAX_SHOTS` names a folder for the pictures and `LANTERNA_MAX_FILE` the file.
#[test]
fn gopro_max_real_file_shots_and_playback_figures() {
    let (Some(dir), Some(file)) = (
        std::env::var_os("LANTERNA_MAX_SHOTS"),
        std::env::var_os("LANTERNA_MAX_FILE"),
    ) else {
        eprintln!("SKIPPED: LANTERNA_MAX_SHOTS / LANTERNA_MAX_FILE not set");
        return;
    };
    let (dir, file) = (PathBuf::from(dir), PathBuf::from(file));
    std::fs::create_dir_all(&dir).unwrap();
    run_mpv(240, move |dll| {
        let rig = start(&dll);
        let before = rig.rec.loaded.lock().unwrap().len();
        rig.player.open(&file).unwrap();
        wait_for(30, "file loaded", || {
            rig.rec.loaded.lock().unwrap().len() > before
        });
        let info = rig.rec.loaded.lock().unwrap().last().unwrap().clone();
        assert_eq!(info.projection.kind, ProjectionKind::Eac);
        wait_for(30, "vo-configured", || rig.prop("vo-configured") == "yes");
        wait_for(30, "playback started", || {
            rig.rec.restarts.load(Ordering::SeqCst) > 0
        });
        // Real-time figures: 20 s of playback from the start.
        let t0 = Instant::now();
        let p0 = rig.num("time-pos");
        // A counter mpv does not offer (no decoder statistics while a filter graph runs) shows as
        // "unavailable", never folded into a sum.
        let counter = |name: &str| {
            let v = rig.prop(name);
            if v.parse::<f64>().is_ok() {
                v
            } else {
                "unavailable".to_string()
            }
        };
        let mut report = String::new();
        for _ in 0..4 {
            settle(5000);
            report.push_str(&format!(
                "t={:.1}s pos={:.2} fps={:.1} vo-drops={} decoder-drops={} delayed={} avsync={} hwdec-current={:?}\n",
                t0.elapsed().as_secs_f64(),
                rig.num("time-pos"),
                rig.num("estimated-vf-fps"),
                counter("frame-drop-count"),
                counter("decoder-frame-drop-count"),
                counter("vo-delayed-frame-count"),
                rig.prop("avsync"),
                rig.prop("hwdec-current"),
            ));
        }
        let wall = t0.elapsed().as_secs_f64();
        let played = rig.num("time-pos") - p0;
        report.push_str(&format!(
            "wall={wall:.2}s played={played:.2}s speed={:.3} slow-notices={}\n",
            played / wall,
            rig.rec.slow.load(Ordering::SeqCst)
        ));
        std::fs::write(dir.join("playback.txt"), &report).unwrap();
        eprintln!("{report}");

        // The screenshot command while playing, as the apps run it.
        let played_shot = dir.join("player-screenshot.png");
        let _ = std::fs::remove_file(&played_shot);
        let began = Instant::now();
        let result = rig.player.screenshot(&played_shot);
        eprintln!("screenshot took {:?}", began.elapsed());
        let size = std::fs::metadata(&played_shot)
            .map(|m| m.len())
            .unwrap_or(0);
        eprintln!("player screenshot while playing: {result:?} {size} bytes");
        assert!(result.is_ok() && size > 1000, "{result:?} {size}");

        // Pictures from a fixed moment.
        rig.player.set_paused(true).unwrap();
        wait_for(10, "paused", || rig.prop("pause") == "yes");
        rig.player
            .seek_absolute_with(60.0, SeekPrecision::Exact)
            .unwrap();
        settle(1500);
        let views: [(&str, f64, f64); 14] = [
            ("front", 0.0, 0.0),
            ("right", 90.0, 0.0),
            ("back", 180.0, 0.0),
            ("left", -90.0, 0.0),
            ("up", 0.0, 90.0),
            ("down", 0.0, -90.0),
            ("seam-left-front", -45.0, 0.0),
            ("seam-front-right", 45.0, 0.0),
            ("seam-right-back", 135.0, 0.0),
            ("seam-back-left", -135.0, 0.0),
            ("seam-front-up", 0.0, 45.0),
            ("seam-front-down", 0.0, -45.0),
            ("corner-front-right-up", 45.0, 35.0),
            ("corner-back-left-down", -135.0, -35.0),
        ];
        for (name, yaw, pitch) in views {
            rig.player.set_view(yaw, pitch, 90.0).unwrap();
            settle(700);
            let out = dir.join(format!("{name}.png"));
            let _ = std::fs::remove_file(&out);
            rig.player
                .mpv_command(&["screenshot-to-file", out.to_str().unwrap(), "window"])
                .unwrap();
            wait_for(10, "screenshot file", || {
                std::fs::metadata(&out).is_ok_and(|m| m.len() > 1000)
            });
        }
        rig.finish();
    });
}

/// The screenshot command of the apps (`Player::screenshot`): a flat video is saved at its own
/// size; while the 360 view is drawn the picture on screen is saved, at the window size (looking
/// at the red front face). Never an empty file.
#[test]
fn screenshots_are_the_view_for_360_files_and_the_frame_for_flat_ones() {
    let names = [
        "h264-1080p.mp4",
        "360-equirect-mono.mp4",
        "insta360/VID_20990101_000001_00_002.insv",
        "insta360/CAM_20990101000000_0001_D.OSV",
        "gopro-max/GS010001.360",
    ];
    if !names.iter().all(|n| sample_or_skip(n, true)) {
        return;
    }
    run_mpv(180, move |dll| {
        let rig = start(&dll);
        for name in names {
            let before = rig.rec.restarts.load(Ordering::SeqCst);
            rig.open(name);
            wait_for(30, "playback started", || {
                rig.rec.restarts.load(Ordering::SeqCst) > before
            });
            rig.player.set_paused(true).unwrap();
            let _ = rig.player.set_view(0.0, 0.0, 90.0);
            settle(1500);
            let out = rig
                .data
                .path()
                .join(format!("{}.png", name.replace('/', "_")));
            let began = Instant::now();
            let result = rig.player.screenshot(&out);
            eprintln!("{name}: {result:?} in {:?}", began.elapsed());
            assert!(result.is_ok(), "{name}: {result:?}");
            if let Some(keep) = std::env::var_os("LANTERNA_KEEP_SHOTS") {
                let _ = std::fs::copy(
                    &out,
                    std::path::Path::new(&keep).join(out.file_name().unwrap()),
                );
            }
            let (w, h, px) = read_png(&out);
            if name == "h264-1080p.mp4" {
                assert_eq!((w, h), (1920, 1080), "{name}");
            } else {
                assert_eq!((w, h), (WIN_W as usize, WIN_H as usize), "{name}");
                // The camera samples are the test cube: the front face is red (grid lines and its
                // letter are paler), so the median colour of the picture is red.
                let median = |c: usize| {
                    let mut v: Vec<u8> = px.iter().map(|p| p[c]).collect();
                    v.sort_unstable();
                    f64::from(v[v.len() / 2])
                };
                let red = is_red([median(0), median(1), median(2)]);
                assert!(
                    !(name.starts_with("insta360/") || name.starts_with("gopro-max/")) || red,
                    "{name}: the front face is not on screen"
                );
            }
        }
        rig.finish();
    });
}

/// Depth and colour type of a PNG, and the second byte of its data: how hard zlib was told to try.
fn png_kind(path: &Path) -> (u8, u8, u8) {
    let b = std::fs::read(path).unwrap();
    let data = b.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
    (b[24], b[25], b[data + 1])
}

/// A large picture takes ten times longer with mpv's own choices: 16 bits with alpha for everything
/// `gpu-next` draws, and a slow compression.
#[test]
fn a_screenshot_has_the_depth_of_its_source_and_is_compressed_fast() {
    run_mpv(120, |dll| {
        let rig = start_with(&dll, tempfile::tempdir().unwrap(), |cfg| {
            cfg.mpv_options
                .retain(|(name, _)| !name.starts_with("screenshot-"));
        });
        let file = |name: &str| rig.data.path().join(name);
        image::RgbImage::from_fn(640, 400, |x, y| image::Rgb([x as u8, y as u8, 90]))
            .save(file("photo.bmp"))
            .unwrap();
        image::ImageBuffer::<image::Rgb<u16>, _>::from_fn(64, 40, |x, y| {
            image::Rgb([x as u16 * 1000, y as u16 * 1500, 9000])
        })
        .save(file("deep.png"))
        .unwrap();
        write_bars8(&file("clip.y4m"), &[60, 120, 200], true);
        write_bars(&file("deep.y4m"), &[240, 480, 800], true);
        // The first one again at the end: what a deep picture needed is gone.
        for (name, depth) in [
            ("photo.bmp", 8),
            ("deep.png", 16),
            ("clip.y4m", 8),
            ("deep.y4m", 16),
            ("photo.bmp", 8),
        ] {
            rig.open_path(&file(name));
            let out = file("shot.png");
            rig.player.screenshot(&out).unwrap();
            let (seen, colour, effort) = png_kind(&out);
            eprintln!("{name}: {seen} bits, colour type {colour}, zlib {effort:#x}");
            assert_eq!(seen, depth, "{name}");
            assert_eq!(effort >> 6, 0, "{name}: the fastest level of zlib");
        }
        rig.finish();
    });
}

#[test]
fn dropping_the_player_releases_the_window() {
    run_mpv(60, |dll| {
        let rig = start(&dll);
        rig.open("h264-1080p.mp4");
        settle(500);
        assert!(
            rig.win.has_child(),
            "mpv should have created its video window inside ours"
        );
        let Rig {
            player,
            win,
            rec,
            data,
        } = rig;
        let t = Instant::now();
        drop(player); // no explicit shutdown: Drop must do it
        let took = t.elapsed();
        eprintln!("drop took {took:?}");
        assert!(took < Duration::from_secs(8), "drop took {took:?}");
        wait_for(10, "mpv's child window to go away", || !win.has_child());
        let hwnd = win.0;
        drop(win);
        // SAFETY: handle query only.
        assert!(unsafe { !IsWindow(Some(hwnd)).as_bool() });
        drop((rec, data));
    });
}

// --- log colours -------------------------------------------------------------------------------------

/// Writes a small 8-bit 4:2:0 clip like [`write_bars`]: one bar per luma code, neutral chroma.
fn write_bars8(path: &Path, codes: &[u8], full_range: bool) {
    const BAR: usize = 40;
    let (w, h) = (BAR * codes.len(), 36);
    let mut frame = Vec::new();
    for _ in 0..h {
        for x in 0..w {
            frame.push(codes[x / BAR]);
        }
    }
    frame.extend(std::iter::repeat_n(128u8, (w / 2) * (h / 2) * 2));
    let mut out = format!(
        "YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420 XCOLORRANGE={}\n",
        if full_range { "FULL" } else { "LIMITED" }
    )
    .into_bytes();
    for _ in 0..6 {
        out.extend_from_slice(b"FRAME\n");
        out.extend_from_slice(&frame);
    }
    std::fs::write(path, out).unwrap();
}

/// Writes a small 10-bit 4:2:2 clip (six frames) of vertical bars, one per luma code, with neutral chroma
/// and the given range tag, so the test controls every code value that reaches the hook.
fn write_bars(path: &Path, codes: &[u16], full_range: bool) {
    const BAR: usize = 40;
    let (w, h) = (BAR * codes.len(), 36);
    let mut frame = Vec::new();
    for _ in 0..h {
        for x in 0..w {
            frame.extend_from_slice(&codes[x / BAR].to_le_bytes());
        }
    }
    for _ in 0..2 {
        for _ in 0..(w / 2) * h {
            frame.extend_from_slice(&512u16.to_le_bytes());
        }
    }
    let mut out = format!(
        "YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C422p10 XCOLORRANGE={}\n",
        if full_range { "FULL" } else { "LIMITED" }
    )
    .into_bytes();
    for _ in 0..6 {
        out.extend_from_slice(b"FRAME\n");
        out.extend_from_slice(&frame);
    }
    std::fs::write(path, out).unwrap();
}

impl Rig {
    fn open_path(&self, path: &Path) -> MediaInfo {
        let before = self.rec.loaded.lock().unwrap().len();
        self.player.open(path).unwrap();
        wait_for(30, "file loaded", || {
            self.rec.loaded.lock().unwrap().len() > before
        });
        let info = self.rec.loaded.lock().unwrap().last().unwrap().clone();
        wait_for(30, "vo-configured", || self.prop("vo-configured") == "yes");
        wait_for(30, "first frame", || {
            self.rec.restarts.load(Ordering::SeqCst) > before
        });
        settle(300);
        info
    }

    /// The saved video frame at the centre of each of `bars` equal vertical bars.
    fn bar_colours(&self, bars: usize) -> Vec<[u8; 3]> {
        let file = self.data.path().join("bars.png");
        let _ = std::fs::remove_file(&file);
        self.player.screenshot(&file).unwrap();
        let (w, h, px) = read_png(&file);
        (0..bars)
            .map(|i| px[(h / 2) * w + (i * 2 + 1) * w / (bars * 2)])
            .collect()
    }
}

fn assert_close(got: [u8; 3], want: [f64; 3], tolerance: f64, what: &str) {
    let want = want.map(|c| (c * 255.0).round());
    for c in 0..3 {
        assert!(
            (f64::from(got[c]) - want[c]).abs() <= tolerance,
            "{what}: got {got:?}, wanted about {want:?}"
        );
    }
}

/// Bars for scene light 0, 2 %, 18 % (the grey card), 50 %, 90 % (white) and two highlights of the format.
fn codes_for(profile: LogProfile) -> Vec<u16> {
    [0.0, 0.02, 0.18, 0.5, 0.9, 3.0, 12.0]
        .iter()
        .map(|light| (profile.encode(*light) * 1023.0).round().clamp(0.0, 1023.0) as u16)
        .collect()
}

fn expected_bars(profile: LogProfile, codes: &[u16]) -> Vec<[f64; 3]> {
    codes
        .iter()
        .map(|c| log_video::convert(profile, [f64::from(*c) / 1023.0; 3]))
        .collect()
}

#[test]
fn every_log_profile_turns_its_grey_card_into_the_rec709_value() {
    run_mpv(180, |dll| {
        let rig = start(&dll);
        for profile in LogProfile::ALL {
            let codes = codes_for(profile);
            let want = expected_bars(profile, &codes);
            let clip = rig.data.path().join(format!("{}.y4m", profile.id()));
            write_bars(&clip, &codes, true);
            rig.open_path(&clip);
            let flat = rig.bar_colours(codes.len());
            rig.player
                .set_log_colors(LogColors::Profile(profile))
                .unwrap();
            settle(500);
            let got = rig.bar_colours(codes.len());
            for (i, (g, w)) in got.iter().zip(&want).enumerate() {
                assert_close(
                    *g,
                    *w,
                    3.0,
                    &format!("{profile:?} bar {i} (code {})", codes[i]),
                );
                assert!(
                    g[0].abs_diff(g[1]) <= 2 && g[1].abs_diff(g[2]) <= 2,
                    "{profile:?} bar {i} has a cast: {g:?}"
                );
            }
            // The 18 % grey card is the third bar: the tone curve puts it at about 0.43, so the check is that the conversion is what the numbers say, not the input.
            let grey = log_video::convert(profile, [f64::from(codes[2]) / 1023.0; 3]);
            assert!((grey[0] - 0.43).abs() < 0.015, "{profile:?}: {grey:?}");
            assert_ne!(flat, got, "{profile:?}: the picture did not change");
            // Highlights keep their steps instead of clipping: the last three bars all differ.
            assert!(
                got[4][0] < got[5][0] || got[5][0] < 255,
                "{profile:?}: {got:?}"
            );
            assert!(
                got[5][0] < got[6][0] || got[6][0] >= 250,
                "{profile:?}: {got:?}"
            );
            assert_eq!(rig.player.log_colors(), LogColors::Profile(profile));
        }
        rig.finish();
    });
}

#[test]
fn a_limited_range_file_gives_the_same_picture_as_a_full_range_one() {
    run_mpv(120, |dll| {
        let rig = start(&dll);
        let profile = LogProfile::SLog3;
        let codes = codes_for(profile);
        let want = expected_bars(profile, &codes);
        let clip = rig.data.path().join("limited.y4m");
        // The camera stored the same code values; only the range tag differs.
        write_bars(&clip, &codes, false);
        rig.open_path(&clip);
        rig.player
            .set_log_colors(LogColors::Profile(profile))
            .unwrap();
        settle(500);
        for (i, (g, w)) in rig.bar_colours(codes.len()).iter().zip(&want).enumerate() {
            assert_close(*g, *w, 3.0, &format!("limited bar {i}"));
        }
        // And it stays right when the file is opened again with the choice remembered.
        rig.open_path(&clip);
        for (i, (g, w)) in rig.bar_colours(codes.len()).iter().zip(&want).enumerate() {
            assert_close(*g, *w, 3.0, &format!("limited reopened bar {i}"));
        }
        rig.finish();
    });
}

#[test]
fn the_choice_is_per_file() {
    run_mpv(120, |dll| {
        let rig = start(&dll);
        let profile = LogProfile::VLog;
        let codes = codes_for(profile);
        let (a, b) = (rig.data.path().join("a.y4m"), rig.data.path().join("b.y4m"));
        write_bars(&a, &codes, true);
        write_bars(&b, &codes, true);
        rig.open_path(&a);
        let flat = rig.bar_colours(codes.len());
        rig.player
            .set_log_colors(LogColors::Profile(profile))
            .unwrap();
        settle(400);
        let converted = rig.bar_colours(codes.len());
        assert_ne!(flat, converted);
        rig.open_path(&b);
        assert_eq!(rig.player.log_colors(), LogColors::Off);
        assert_eq!(
            rig.bar_colours(codes.len()),
            flat,
            "another file is shown as recorded"
        );
        rig.open_path(&a);
        assert_eq!(rig.player.log_colors(), LogColors::Profile(profile));
        assert_eq!(
            rig.bar_colours(codes.len()),
            converted,
            "the first file comes back converted"
        );
        rig.player.set_log_colors(LogColors::Off).unwrap();
        settle(400);
        assert_eq!(rig.bar_colours(codes.len()), flat);
        assert_eq!(rig.player.log_colors(), LogColors::Off);
        rig.finish();
    });
}

fn write_cube(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

fn inverting_cube_3d() -> String {
    let mut s = String::from("LUT_3D_SIZE 2\n");
    for b in 0..2 {
        for g in 0..2 {
            for r in 0..2 {
                s.push_str(&format!("{} {} {}\n", 1 - r, 1 - g, 1 - b));
            }
        }
    }
    s
}

#[test]
fn a_user_cube_file_is_applied_and_a_bad_one_changes_nothing() {
    run_mpv(120, |dll| {
        let rig = start(&dll);
        let codes: Vec<u16> = vec![100, 300, 512, 700, 900];
        let clip = rig.data.path().join("bars.y4m");
        write_bars(&clip, &codes, true);
        rig.open_path(&clip);
        let flat = rig.bar_colours(codes.len());

        let invert3 = rig.data.path().join("invert3.cube");
        write_cube(&invert3, &inverting_cube_3d());
        rig.player
            .set_log_colors(LogColors::Lut(invert3.clone()))
            .unwrap();
        settle(500);
        for (i, g) in rig.bar_colours(codes.len()).iter().enumerate() {
            let want = 255.0 - f64::from(codes[i]) / 1023.0 * 255.0;
            assert!(
                (f64::from(g[1]) - want).abs() <= 3.0,
                "3D bar {i}: {g:?} vs {want}"
            );
        }

        // A 1D table with a shaper: out = 1 - in.
        let invert1 = rig.data.path().join("invert1.cube");
        write_cube(&invert1, "LUT_1D_SIZE 2\n1 1 1\n0 0 0\n");
        rig.player.set_log_colors(LogColors::Lut(invert1)).unwrap();
        settle(500);
        for (i, g) in rig.bar_colours(codes.len()).iter().enumerate() {
            let want = 255.0 - f64::from(codes[i]) / 1023.0 * 255.0;
            assert!(
                (f64::from(g[1]) - want).abs() <= 3.0,
                "1D bar {i}: {g:?} vs {want}"
            );
        }

        // A damaged table is an error with a reason, and the picture stays as it was.
        let before = rig.bar_colours(codes.len());
        let bad = rig.data.path().join("bad.cube");
        write_cube(&bad, "LUT_3D_SIZE 3\n0 0 0\n");
        let err = rig
            .player
            .set_log_colors(LogColors::Lut(bad))
            .unwrap_err()
            .to_string();
        assert!(err.contains("entries"), "{err}");
        let missing = rig.data.path().join("missing.cube");
        assert!(rig.player.set_log_colors(LogColors::Lut(missing)).is_err());
        settle(300);
        assert_eq!(rig.bar_colours(codes.len()), before);
        assert_ne!(before, flat);

        // Off takes it out again.
        rig.player.set_log_colors(LogColors::Off).unwrap();
        settle(400);
        assert_eq!(rig.bar_colours(codes.len()), flat);
        rig.finish();
    });
}

#[test]
fn a_remembered_cube_file_that_is_gone_plays_without_it_and_says_so() {
    run_mpv(120, |dll| {
        let rig = start(&dll);
        let codes: Vec<u16> = vec![100, 300, 512, 700, 900];
        let clip = rig.data.path().join("bars.y4m");
        write_bars(&clip, &codes, true);
        rig.open_path(&clip);
        let flat = rig.bar_colours(codes.len());
        let cube = rig.data.path().join("look.cube");
        write_cube(&cube, &inverting_cube_3d());
        rig.player
            .set_log_colors(LogColors::Lut(cube.clone()))
            .unwrap();
        settle(300);
        assert_ne!(rig.bar_colours(codes.len()), flat);
        std::fs::remove_file(&cube).unwrap();
        rig.open_path(&clip);
        assert_eq!(rig.bar_colours(codes.len()), flat, "plays as recorded");
        let notices = rig.rec.log_notices.lock().unwrap().clone();
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert_eq!(notices[0].0, "look.cube");
        assert_eq!(notices[0].1, "", "the apps word a missing file themselves");
        // The picture has no conversion now (the menu shows that), while the file still remembers the table:
        // the file coming back makes the conversion work again.
        assert_eq!(rig.player.log_colors(), LogColors::Off);
        write_cube(&cube, &inverting_cube_3d());
        rig.open_path(&clip);
        assert_ne!(rig.bar_colours(codes.len()), flat);
        assert_eq!(rig.rec.log_notices.lock().unwrap().len(), 1);
        rig.finish();
    });
}

#[test]
fn log_colors_keep_hardware_decoding_and_retag_an_hdr_tagged_file() {
    run_mpv(120, |dll| {
        let rig = start(&dll);
        if !sample_or_skip("hevc10-hdr10-2160p.mp4", true) {
            return;
        }
        rig.open("hevc10-hdr10-2160p.mp4");
        let hw = rig.prop("hwdec-current");
        rig.player
            .set_log_colors(LogColors::Profile(LogProfile::SLog3))
            .unwrap();
        settle(800);
        assert_eq!(rig.prop("hwdec-current"), hw, "hardware decoding is kept");
        // The file says PQ and BT.2020; the picture is a Rec.709 signal after the conversion, so mpv
        // must not tone-map it as HDR.
        assert_eq!(rig.prop("video-out-params/gamma"), "bt.1886");
        assert_eq!(rig.prop("video-out-params/primaries"), "bt.709");
        assert_eq!(rig.prop("vo-configured"), "yes");
        rig.player.set_log_colors(LogColors::Off).unwrap();
        settle(500);
        assert_eq!(rig.prop("video-out-params/gamma"), "pq");
        assert_eq!(rig.prop("hwdec-current"), hw);
        rig.finish();
    });
}

/// A real log recording, for measuring what the conversion costs. Set `LANTERNA_LOG_SAMPLE` to a file;
/// without it the test is skipped. Run with `--nocapture` to see the figures.
#[test]
fn the_conversion_adds_no_dropped_frames_on_a_real_recording() {
    let Some(sample) = std::env::var_os("LANTERNA_LOG_SAMPLE").map(PathBuf::from) else {
        eprintln!("SKIPPED: LANTERNA_LOG_SAMPLE names no file");
        return;
    };
    run_mpv(240, move |dll| {
        let rig = start(&dll);
        let mut figures = Vec::new();
        for (label, choice) in [
            ("flat", LogColors::Off),
            ("converted", LogColors::Profile(LogProfile::SLog3)),
            ("flat again", LogColors::Off),
            ("converted again", LogColors::Profile(LogProfile::SLog3)),
        ] {
            // The choice is remembered for the file, so it is in place from the first frame.
            rig.open_path(&sample);
            rig.player.set_log_colors(choice.clone()).unwrap();
            rig.open_path(&sample);
            assert_eq!(rig.player.log_colors(), choice);
            let t0 = Instant::now();
            wait_for(60, "end of the clip", || {
                rig.player.state().eof_reached || t0.elapsed() > Duration::from_secs(20)
            });
            let dropped = rig.num("frame-drop-count");
            let decoder = rig.num("decoder-frame-drop-count");
            let delayed = rig.num("vo-delayed-frame-count");
            let hw = rig.prop("hwdec-current");
            eprintln!(
                "{label}: vo drops {dropped}, decoder drops {decoder}, delayed {delayed}, hwdec {hw}, {:.1} fps",
                rig.num("estimated-vf-fps")
            );
            figures.push(dropped + decoder);
        }
        rig.finish();
        // Within a few frames of each other, whichever way: the conversion is not what costs frames.
        let flat = figures[0].max(figures[2]);
        let converted = figures[1].max(figures[3]);
        assert!(
            converted <= flat + 6.0,
            "converted playback dropped {converted} frames against {flat}"
        );
    });
}

fn identity_cube_2() -> String {
    let n = 5;
    let mut s = format!("LUT_3D_SIZE {n}\n");
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                let d = f64::from(n - 1);
                s.push_str(&format!(
                    "{} {} {}\n",
                    f64::from(r) / d,
                    f64::from(g) / d,
                    f64::from(b) / d
                ));
            }
        }
    }
    s
}

#[test]
fn an_identity_table_changes_nothing_at_8_and_10_bits_in_both_ranges() {
    run_mpv(240, |dll| {
        let rig = start(&dll);
        let cube = rig.data.path().join("identity.cube");
        write_cube(&cube, &identity_cube_2());
        for bits in [8, 10] {
            for full in [false, true] {
                let clip = rig.data.path().join(format!("id{bits}{full}.y4m"));
                let bars = if bits == 8 {
                    let codes: Vec<u8> = if full {
                        vec![10, 60, 110, 160, 210, 250]
                    } else {
                        vec![20, 60, 110, 160, 200, 230]
                    };
                    write_bars8(&clip, &codes, full);
                    codes.len()
                } else {
                    let codes: Vec<u16> = if full {
                        vec![40, 240, 440, 640, 840, 1000]
                    } else {
                        vec![80, 240, 440, 640, 840, 930]
                    };
                    write_bars(&clip, &codes, full);
                    codes.len()
                };
                rig.open_path(&clip);
                // The conversion retags the picture as Rec.709; the same retag without any table is the
                // reference, so only the table is measured.
                rig.player
                    .mpv_command(&["vf", "add", "@ref:format=primaries=bt.709:gamma=bt.1886"])
                    .unwrap();
                settle(400);
                let flat = rig.bar_colours(bars);
                rig.player.mpv_command(&["vf", "remove", "@ref"]).unwrap();
                rig.player
                    .set_log_colors(LogColors::Lut(cube.clone()))
                    .unwrap();
                settle(500);
                for (i, (g, f)) in rig.bar_colours(bars).iter().zip(&flat).enumerate() {
                    for c in 0..3 {
                        assert!(
                            g[c].abs_diff(f[c]) <= 2,
                            "{bits} bit, full {full}, bar {i}: {g:?} against {f:?}"
                        );
                    }
                }
                rig.player.set_log_colors(LogColors::Off).unwrap();
            }
        }
        rig.finish();
    });
}

#[test]
fn a_built_in_conversion_reads_an_8_bit_limited_file_by_its_own_depth() {
    run_mpv(120, |dll| {
        let rig = start(&dll);
        let profile = LogProfile::SLog3;
        // The camera stored these 8-bit codes; the signal is code / 255.
        let codes: Vec<u8> = vec![20, 60, 100, 140, 180, 220];
        let want: Vec<[f64; 3]> = codes
            .iter()
            .map(|c| log_video::convert(profile, [f64::from(*c) / 255.0; 3]))
            .collect();
        let clip = rig.data.path().join("eight.y4m");
        write_bars8(&clip, &codes, false);
        rig.open_path(&clip);
        rig.player
            .set_log_colors(LogColors::Profile(profile))
            .unwrap();
        settle(500);
        for (i, (g, w)) in rig.bar_colours(codes.len()).iter().zip(&want).enumerate() {
            assert_close(*g, *w, 4.0, &format!("8 bit bar {i}"));
        }
        rig.finish();
    });
}

#[test]
fn a_data_folder_with_spaces_accents_and_the_list_separator_still_converts() {
    run_mpv(120, |dll| {
        let separator = if cfg!(windows) { ";" } else { ":" };
        let data = tempfile::Builder::new()
            .prefix(&format!("lög d{separator}ata é "))
            .tempdir()
            .unwrap();
        let rig = start_in(&dll, data);
        let profile = LogProfile::VLog;
        let codes = codes_for(profile);
        let want = expected_bars(profile, &codes);
        let clip = rig.data.path().join("bars.y4m");
        write_bars(&clip, &codes, true);
        rig.open_path(&clip);
        rig.player
            .set_log_colors(LogColors::Profile(profile))
            .unwrap();
        settle(500);
        for (i, (g, w)) in rig.bar_colours(codes.len()).iter().zip(&want).enumerate() {
            assert_close(*g, *w, 3.0, &format!("bar {i}"));
        }
        let list = rig.prop("glsl-shaders");
        assert!(list.contains("log-shaders"), "{list}");
        // Off takes the entry out whole, and a second conversion goes in cleanly.
        rig.player.set_log_colors(LogColors::Off).unwrap();
        assert_eq!(rig.prop("glsl-shaders"), "");
        rig.player
            .set_log_colors(LogColors::Profile(LogProfile::DLog))
            .unwrap();
        assert!(rig.prop("glsl-shaders").contains("log-shaders"));
        rig.finish();
    });
}

#[test]
fn a_choice_for_a_file_that_has_been_replaced_is_dropped() {
    run_mpv(120, |dll| {
        let rig = start(&dll);
        let codes = codes_for(LogProfile::SLog3);
        let (a, b) = (rig.data.path().join("a.y4m"), rig.data.path().join("b.y4m"));
        write_bars(&a, &codes, true);
        write_bars(&b, &codes, true);
        let first = rig.open_path(&a);
        rig.open_path(&b);
        // The first file's menu or dialog answers now: the second file does not take it.
        rig.player
            .set_log_colors_for_load(first.loaded_at, LogColors::Profile(LogProfile::SLog3))
            .unwrap();
        assert_eq!(rig.player.log_colors(), LogColors::Off);
        rig.player
            .set_log_colors_for_generation(
                rig.player.file_generation() - 1,
                LogColors::Profile(LogProfile::SLog3),
            )
            .unwrap();
        assert_eq!(rig.player.log_colors(), LogColors::Off);
        rig.player
            .set_log_colors_for_generation(
                rig.player.file_generation(),
                LogColors::Profile(LogProfile::SLog3),
            )
            .unwrap();
        assert_eq!(
            rig.player.log_colors(),
            LogColors::Profile(LogProfile::SLog3)
        );
        rig.finish();
    });
}

/// The first picture of `name`, paused at the same time, as a PNG's pixels.
fn still_of(rig: &Rig, path: &Path, name: &str) -> (usize, usize, Vec<[u8; 3]>) {
    rig.open_path(path);
    rig.player.set_mpv_property("pause", "yes").unwrap();
    rig.player
        .mpv_command(&["seek", "0.2", "absolute+exact"])
        .unwrap();
    settle(700);
    let file = rig.data.path().join(format!("{name}.png"));
    let _ = std::fs::remove_file(&file);
    rig.player.screenshot(&file).unwrap();
    read_png(&file)
}

#[test]
fn spatial_video_shows_the_same_picture_as_software_decoding() {
    let files = ["multiview.mov", "pico-mv-hevc.mp4"];
    if files.iter().any(|name| !sample_or_skip(name, true)) {
        return;
    }
    run_mpv(240, move |dll| {
        // The app's own settings: hardware decoding on. The reference has it off.
        let app = start(&dll);
        let reference = start_with(&dll, tempfile::tempdir().unwrap(), |cfg| {
            cfg.settings.hardware_decoding = false;
        });
        for name in files {
            let path = sample(name, true);
            let (w, h, got) = still_of(&app, &path, "app");
            assert_eq!(
                app.prop("hwdec-current"),
                "no",
                "{name}: multilayer HEVC is decoded in software"
            );
            let (rw, rh, want) = still_of(&reference, &path, "reference");
            assert_eq!((w, h), (rw, rh), "{name}");
            let mut sum = 0u64;
            let mut count = 0u64;
            for (a, b) in got.iter().zip(&want).step_by(5) {
                for c in 0..3 {
                    sum += u64::from(a[c].abs_diff(b[c]));
                    count += 1;
                }
            }
            let mean = sum as f64 / count as f64;
            assert!(
                mean < 1.0,
                "{name}: mean difference {mean:.2} from software decoding"
            );
        }
        // An ordinary file afterwards decodes in hardware again: the choice is per file.
        if sample_or_skip("h264-1080p.mp4", false) {
            app.open_path(&sample("h264-1080p.mp4", false));
            assert_ne!(
                app.prop("hwdec-current"),
                "no",
                "the next file uses the setting"
            );
        }
        reference.finish();
        app.finish();
    });
}

/// The picture's own track, its turn and its colours have to be back on the real output before the
/// capture, and the rendering after it.
#[test]
fn a_screenshot_of_a_heic_shown_in_hdr_is_the_picture_without() {
    use heif_files::{GainMap, Turned, gain_map_heif};
    run_mpv(120, |dll| {
        let turned = Turned {
            left_turns: 3,
            mirror: None,
        };
        for tiles in [true, false] {
            let rig = start(&dll);
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("a.heic");
            std::fs::write(&path, gain_map_heif(tiles, turned, GainMap::default())).unwrap();
            rig.open_path(&path);
            let gamma = || rig.prop("video-out-params/gamma");
            wait_for(20, "the picture on screen", || {
                !gamma().is_empty() && gamma() != "pq"
            });
            settle(300);
            let shot = |name: &str| {
                let file = dir.path().join(name);
                let began = Instant::now();
                rig.player.screenshot(&file).unwrap();
                (image::open(&file).unwrap().into_rgb8(), began.elapsed())
            };
            let (plain, _) = shot("plain.png");
            assert_eq!(plain.dimensions(), turned.seen().dimensions());

            let screen = HdrScreen::new(100.0, 400.0);
            rig.player.set_hdr_screen(screen).unwrap();
            wait_for(30, "the HDR rendering on screen", || gamma() == "pq");
            for name in ["first.png", "second.png"] {
                let (seen, took) = shot(name);
                assert_eq!(
                    seen.dimensions(),
                    plain.dimensions(),
                    "tiles {tiles}: {name}"
                );
                let mut pairs = seen.iter().zip(plain.iter());
                let same = pairs.all(|(a, b)| a.abs_diff(*b) <= 1);
                assert!(same, "tiles {tiles}: {name} is another picture");
                eprintln!("tiles {tiles}: {name} in {took:?}");
                // Longer means that the wait for the picture ran out of patience.
                assert!(took < Duration::from_millis(1800), "{name} took {took:?}");
                wait_for(10, "the rendering again", || gamma() == "pq");
            }
            rig.player.set_hdr_screen(None).unwrap();
            wait_for(10, "the picture back", || {
                gamma() != "pq" && !gamma().is_empty()
            });
            rig.finish();
        }
    });
}
