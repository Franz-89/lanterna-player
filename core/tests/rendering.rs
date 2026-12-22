//! Integration tests with real video output: a visible Win32 window, `wid`, `vo=gpu-next`,
//! `gpu-api=d3d11` and hardware decoding, set up the way the Windows app does it. Windows only.
//! Skipped (with a message) when libmpv is missing. Run with `--test-threads=1`.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lanterna_core::{
    EndReason, MediaInfo, PlaybackState, Player, PlayerConfig, PlayerListener, ProjectionKind,
    SeekPrecision, Settings,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GW_CHILD, GetWindow, IsWindow, MSG,
    PM_REMOVE, PeekMessageW, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};
use windows::core::w;

mod common;
use common::mpv::run_mpv;
use common::paths::{sample, sample_or_skip};
use common::poll::poll_until;

const WIN_W: i32 = 640;
const WIN_H: i32 = 360;

/// Drains the calling thread's message queue.
fn pump() {
    // SAFETY: plain message loop on the thread that owns the window.
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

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

/// A small visible top-left window (not minimised, not activated) mpv renders into.
struct TestWindow(HWND);

impl TestWindow {
    fn new() -> TestWindow {
        // SAFETY: creating a window of the built-in STATIC class on the calling thread.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("lanterna rendering test"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                WIN_W,
                WIN_H,
                None,
                None,
                None,
                None,
            )
        }
        .expect("create window");
        // SAFETY: valid window handle.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        pump();
        TestWindow(hwnd)
    }

    fn wid(&self) -> i64 {
        self.0.0 as i64
    }

    /// True while mpv still has a child window inside ours.
    fn has_child(&self) -> bool {
        // SAFETY: valid handle.
        unsafe { GetWindow(self.0, GW_CHILD).is_ok() }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread.
        unsafe {
            if IsWindow(Some(self.0)).as_bool() {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

#[derive(Default)]
struct Recorder {
    loaded: Mutex<Vec<MediaInfo>>,
    errors: Mutex<Vec<String>>,
    restarts: AtomicUsize,
    slow: AtomicUsize,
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
    let win = TestWindow::new();
    let data = tempfile::tempdir().unwrap();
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
