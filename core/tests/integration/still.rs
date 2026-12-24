//! Screenshots of a player drawn through the render API: the pictures the host draws
//! (`RenderHost::save_still`), checked pixel by pixel in an offscreen OpenGL context (macOS).
//!
//! The test thread is the GL thread: it draws the frames mpv has and the stills it is asked for, while
//! another thread takes the screenshot, as in the app.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::common::mpv::run_mpv;
use crate::common::paths::sample_or_skip;
use crate::orientation;
use crate::support::*;
use lanterna_core::media::log_video::{LogColors, LogProfile};
use lanterna_core::{Player, ProjectionOverride, RenderHost, StereoLayout, Still};

#[link(name = "OpenGL", kind = "framework")]
unsafe extern "C" {
    fn CGLChoosePixelFormat(a: *const c_int, pix: *mut *mut c_void, n: *mut c_int) -> c_int;
    fn CGLCreateContext(pix: *mut c_void, share: *mut c_void, ctx: *mut *mut c_void) -> c_int;
    fn CGLSetCurrentContext(ctx: *mut c_void) -> c_int;
    fn CGLDestroyContext(ctx: *mut c_void) -> c_int;
    fn CGLDestroyPixelFormat(pix: *mut c_void) -> c_int;
    fn glGenFramebuffers(n: i32, ids: *mut u32);
    fn glDeleteFramebuffers(n: i32, ids: *const u32);
    fn glBindFramebuffer(target: u32, id: u32);
    fn glGenRenderbuffers(n: i32, ids: *mut u32);
    fn glDeleteRenderbuffers(n: i32, ids: *const u32);
    fn glBindRenderbuffer(target: u32, id: u32);
    fn glRenderbufferStorage(target: u32, format: u32, w: i32, h: i32);
    fn glFramebufferRenderbuffer(target: u32, attachment: u32, kind: u32, id: u32);
    fn glCheckFramebufferStatus(target: u32) -> u32;
    fn glReadPixels(x: i32, y: i32, w: i32, h: i32, fmt: u32, ty: u32, data: *mut c_void);
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

const FRAMEBUFFER: u32 = 0x8D40;
const RENDERBUFFER: u32 = 0x8D41;
const COLOR_ATTACHMENT0: u32 = 0x8CE0;
const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const RGBA8: u32 = 0x8058;
const RGBA: u32 = 0x1908;
const UNSIGNED_BYTE: u32 = 0x1401;

/// An offscreen OpenGL context, current on the thread that made it.
struct Context(*mut c_void);

impl Context {
    fn new() -> Option<Context> {
        // kCGLPFAOpenGLProfile (99) = 3.2 core, kCGLPFAAccelerated (73), end.
        let attributes: [c_int; 5] = [99, 0x3200, 73, 0, 0];
        let (mut pix, mut n, mut ctx) = (std::ptr::null_mut(), 0, std::ptr::null_mut());
        // SAFETY: plain CGL calls with valid out-pointers.
        unsafe {
            if CGLChoosePixelFormat(attributes.as_ptr(), &mut pix, &mut n) != 0 || pix.is_null() {
                eprintln!("SKIPPED: no OpenGL pixel format (headless machine?)");
                return None;
            }
            assert_eq!(CGLCreateContext(pix, std::ptr::null_mut(), &mut ctx), 0);
            CGLDestroyPixelFormat(pix);
            assert_eq!(CGLSetCurrentContext(ctx), 0);
        }
        Some(Context(ctx))
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: the context is ours and nothing uses it any more.
        unsafe {
            CGLSetCurrentContext(std::ptr::null_mut());
            CGLDestroyContext(self.0);
        }
    }
}

/// Runs `draw` on a framebuffer of `w` x `h` pixels and returns its RGBA pixels, first row first.
fn pixels_of(w: i32, h: i32, draw: impl FnOnce(i32)) -> Vec<u8> {
    let (mut fbo, mut buffer) = (0, 0);
    let mut px = vec![0u8; (w * h * 4) as usize];
    // SAFETY: the context is current, every pointer is valid and `px` holds w*h RGBA bytes.
    unsafe {
        glGenRenderbuffers(1, &mut buffer);
        glBindRenderbuffer(RENDERBUFFER, buffer);
        glRenderbufferStorage(RENDERBUFFER, RGBA8, w, h);
        glGenFramebuffers(1, &mut fbo);
        glBindFramebuffer(FRAMEBUFFER, fbo);
        glFramebufferRenderbuffer(FRAMEBUFFER, COLOR_ATTACHMENT0, RENDERBUFFER, buffer);
        assert_eq!(glCheckFramebufferStatus(FRAMEBUFFER), FRAMEBUFFER_COMPLETE);
        draw(fbo as i32);
        glBindFramebuffer(FRAMEBUFFER, fbo);
        glReadPixels(0, 0, w, h, RGBA, UNSIGNED_BYTE, px.as_mut_ptr().cast());
        glBindFramebuffer(FRAMEBUFFER, 0);
        glDeleteFramebuffers(1, &fbo);
        glDeleteRenderbuffers(1, &buffer);
    }
    px
}

type Request = (Still, Sender<Vec<u8>>);

struct Host {
    ready: AtomicBool,
    requests: Mutex<Sender<Request>>,
}

impl RenderHost for Host {
    fn get_proc_address(&self, name: String) -> u64 {
        let Ok(c) = CString::new(name) else { return 0 };
        // SAFETY: `c` is a C string; -2 is RTLD_DEFAULT, which searches the loaded images.
        unsafe { dlsym(-2isize as *mut c_void, c.as_ptr()) as u64 }
    }
    fn on_frame_ready(&self) {
        self.ready.store(true, Ordering::SeqCst);
    }
    /// The "file" is the raw pixels: what is tested here is the picture.
    fn save_still(&self, still: Still, path: String) -> bool {
        let (reply, picture) = channel();
        self.requests.lock().unwrap().send((still, reply)).unwrap();
        picture
            .recv_timeout(Duration::from_secs(20))
            .is_ok_and(|px| std::fs::write(path, px).is_ok())
    }
}

/// The surface of the pretended window.
const WINDOW: (i32, i32) = (640, 480);

/// What the macOS app sets on an HDR screen.
const HDR: [(&str, &str); 4] = [
    ("target-trc", "pq"),
    ("target-prim", "display-p3"),
    ("target-peak", "1600"),
    ("dither-depth", "no"),
];

struct Stage {
    f: Fixture,
    host: Arc<Host>,
    requests: Receiver<Request>,
}

impl Stage {
    fn new(dll: &Path) -> Stage {
        Stage::with_options(dll, Vec::new())
    }

    fn with_options(dll: &Path, options: Vec<(String, String)>) -> Stage {
        let (tx, requests) = channel();
        let host = Arc::new(Host {
            ready: AtomicBool::new(false),
            requests: Mutex::new(tx),
        });
        let f = start(dll, |c| {
            c.render_api = true;
            c.mpv_options = options;
        });
        f.player.attach_gl_renderer(host.clone()).expect("attach");
        Stage { f, host, requests }
    }

    fn player(&self) -> &Arc<Player> {
        &self.f.player
    }

    /// The surface as the window shows it now.
    fn window(&self) -> Vec<u8> {
        let mut new = false;
        let px = pixels_of(WINDOW.0, WINDOW.1, |fbo| {
            new = self
                .player()
                .render_frame(fbo, WINDOW.0, WINDOW.1, false)
                .unwrap();
        });
        if new {
            self.player().report_swap();
        }
        px
    }

    /// Draws what mpv has, for `time`.
    fn run(&self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            if self.host.ready.swap(false, Ordering::SeqCst) {
                self.window();
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Opens `name` and pauses it at `at` seconds.
    fn open_paused(&self, name: &str, at: f64) {
        open_and_wait(&self.f, name);
        self.player().set_paused(true).unwrap();
        self.run(Duration::from_millis(300));
        self.player()
            .set_mpv_property("time-pos", &at.to_string())
            .unwrap();
        self.run(Duration::from_millis(700));
    }

    /// Takes a screenshot as the app does; the window goes on drawing meanwhile.
    fn screenshot(&self) -> (Still, Vec<u8>) {
        let path: PathBuf = self.f.data.path().join("still.raw");
        let (player, target) = (self.player().clone(), path.clone());
        let shot = std::thread::spawn(move || player.screenshot(&target));
        let mut asked = None;
        while !shot.is_finished() {
            if let Ok((still, reply)) = self.requests.try_recv() {
                let (w, h) = match still {
                    Still::View => WINDOW,
                    Still::Frame { width, height } => (width as i32, height as i32),
                };
                let px = pixels_of(w, h, |fbo| {
                    self.player().render_still(still, fbo, w, h).unwrap();
                });
                asked = Some(still);
                let _ = reply.send(px);
            }
            if self.host.ready.swap(false, Ordering::SeqCst) {
                self.window();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        shot.join().unwrap().expect("screenshot");
        (
            asked.expect("the host was asked for the picture"),
            std::fs::read(path).unwrap(),
        )
    }

    fn close(self) {
        self.player().detach_renderer();
        self.player().shutdown();
    }
}

/// Mean difference of two pictures per colour channel, in 8-bit steps.
fn difference(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let sum: u64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    sum as f64 / a.len() as f64
}

/// A colour table that turns every colour into its opposite.
fn invert_table(dir: &Path) -> LogColors {
    let mut text = String::from("LUT_3D_SIZE 2\n");
    for b in [1, 0] {
        for g in [1, 0] {
            for r in [1, 0] {
                text += &format!("{r} {g} {b}\n");
            }
        }
    }
    let path = dir.join("invert.cube");
    std::fs::write(&path, text).unwrap();
    LogColors::Lut(path)
}

#[test]
fn a_still_of_a_log_video_has_the_conversion_and_not_the_window() {
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        stage.open_paused("h264-1080p.mp4", 1.0);
        let still = Still::Frame {
            width: 1920,
            height: 1080,
        };
        let plain = pixels_of(1920, 1080, |fbo| {
            stage.player().render_still(still, fbo, 1920, 1080).unwrap();
        });
        let table = invert_table(stage.f.data.path());
        stage.player().set_log_colors(table).unwrap();
        stage.run(Duration::from_millis(400));
        let (asked, converted) = stage.screenshot();
        assert_eq!(asked, still);
        let opposite: Vec<u8> = plain
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [255 - p[0], 255 - p[1], 255 - p[2], 255])
            .collect();
        let off = difference(&converted, &opposite);
        assert!(off < 2.0, "not the converted picture: {off:.2}");

        // What the window does to the picture stays out of the file, and comes back after it.
        for (name, value) in [
            ("panscan", "1"),
            ("video-zoom", "0.5"),
            ("video-pan-x", "0.2"),
        ] {
            stage.player().set_mpv_property(name, value).unwrap();
        }
        stage.run(Duration::from_millis(300));
        let window = stage.window();
        let (_, again) = stage.screenshot();
        let off = difference(&again, &converted);
        assert!(off < 0.2, "the window's crop is in the file: {off:.2}");
        stage.run(Duration::from_millis(300));
        let off = difference(&stage.window(), &window);
        assert!(off < 0.2, "the window changed: {off:.2}");
        for (name, value) in [("panscan", 1.0), ("video-zoom", 0.5), ("video-pan-x", 0.2)] {
            let now: f64 = stage.player().mpv_property(name).unwrap().parse().unwrap();
            assert!((now - value).abs() < 1e-6, "{name} is {now}");
        }

        // A turned picture is saved upright.
        stage
            .player()
            .set_mpv_property("video-rotate", "90")
            .unwrap();
        stage.run(Duration::from_millis(400));
        let (asked, turned) = stage.screenshot();
        assert_eq!(
            asked,
            Still::Frame {
                width: 1080,
                height: 1920
            }
        );
        let at = |x: usize, y: usize| (y * 1920 + x) * 4;
        // Clockwise: the pixel (x, y) of the frame is at column 1079 - y, row x.
        let sample: Vec<u8> = (0..1080)
            .step_by(7)
            .flat_map(|y| (0..1920).step_by(7).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let i = (x * 1080 + (1079 - y)) * 4;
                let j = at(x, y);
                [0, 1, 2].map(|c| turned[i + c].abs_diff(converted[j + c]))
            })
            .collect();
        let off = sample.iter().map(|v| f64::from(*v)).sum::<f64>() / sample.len() as f64;
        assert!(off < 2.0, "not the turned picture: {off:.2}");

        // Without the conversion too: mpv's own capture would save it lying on its side.
        stage.player().set_log_colors(LogColors::Off).unwrap();
        stage.run(Duration::from_millis(400));
        let (asked, plain_turned) = stage.screenshot();
        assert_eq!(
            asked,
            Still::Frame {
                width: 1080,
                height: 1920
            }
        );
        let (row, column) = (900, 300);
        let (i, j) = (
            (row * 1080 + column) * 4,
            ((1079 - column) * 1920 + row) * 4,
        );
        assert!(plain_turned[i].abs_diff(plain[j]) < 4);
        stage.close();
    });
}

#[test]
fn a_still_of_a_playing_video_leaves_playback_alone() {
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        open_and_wait(&stage.f, "h264-1080p.mp4");
        let table = invert_table(stage.f.data.path());
        stage.player().set_log_colors(table).unwrap();
        stage.run(Duration::from_millis(500));
        for _ in 0..5 {
            let began = Instant::now();
            let (_, px) = stage.screenshot();
            assert_eq!(px.len(), 1920 * 1080 * 4);
            assert!(px.iter().any(|b| *b != px[0]), "an empty picture");
            assert!(began.elapsed() < Duration::from_secs(3));
            stage.run(Duration::from_millis(60));
        }
        let position = |s: &Stage| -> f64 {
            s.player()
                .mpv_property("time-pos")
                .unwrap()
                .parse()
                .unwrap()
        };
        let before = position(&stage);
        stage.run(Duration::from_millis(600));
        assert!(position(&stage) > before, "playback stopped");
        stage.close();
    });
}

#[test]
fn a_still_has_no_subtitles_and_the_window_keeps_them() {
    if !sample_or_skip("multi-audio-subs.mkv", true) {
        return;
    }
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        open_and_wait(&stage.f, "multi-audio-subs.mkv");
        stage.player().set_paused(true).unwrap();
        stage.run(Duration::from_millis(300));
        let still = Still::Frame {
            width: 1280,
            height: 720,
        };
        let draw = |s: &Stage| {
            pixels_of(1280, 720, |fbo| {
                s.player().render_still(still, fbo, 1280, 720).unwrap();
            })
        };
        // A moment of the clip where the window shows a subtitle.
        let shown = (1..20).find_map(|i| {
            let at = f64::from(i) * 0.5;
            stage
                .player()
                .set_mpv_property("time-pos", &at.to_string())
                .ok()?;
            stage.player().select_subtitle(None).ok()?;
            stage.run(Duration::from_millis(250));
            let without = stage.window();
            stage.player().select_subtitle(Some(1)).ok()?;
            stage.run(Duration::from_millis(350));
            (difference(&stage.window(), &without) > 0.05).then_some(without)
        });
        let without = shown.expect("no subtitle found in the clip");
        let window = stage.window();
        assert!(difference(&window, &without) > 0.05);
        let with_track = draw(&stage);
        assert_eq!(
            stage.player().mpv_property("sub-visibility").unwrap(),
            "yes"
        );
        stage.run(Duration::from_millis(300));
        assert!(
            difference(&stage.window(), &window) < 0.01,
            "the window lost its subtitles"
        );
        stage.player().select_subtitle(None).unwrap();
        stage.run(Duration::from_millis(300));
        let off = difference(&with_track, &draw(&stage));
        assert!(off < 0.01, "the subtitle is in the file: {off:.3}");
        stage.close();
    });
}

/// A recording with wide primaries and the ordinary curve has the curve the retagging filter gives
/// before the filter is there: only its primaries tell when the conversion is complete.
#[test]
fn waiting_for_log_colors_waits_for_the_primaries_too() {
    let clip = "wide-gamut-bt709.mp4";
    if !sample_or_skip(clip, true) {
        return;
    }
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        stage.open_paused(clip, 3.0);
        let primaries = |s: &Stage| {
            s.player()
                .mpv_property("video-out-params/primaries")
                .unwrap()
        };
        assert_eq!(primaries(&stage), "bt.2020");
        for (choice, expected) in [
            (LogColors::Profile(LogProfile::SLog3), "bt.709"),
            (LogColors::Off, "bt.2020"),
        ] {
            stage.player().set_log_colors(choice).unwrap();
            // The window goes on drawing, as in the app: mpv's video thread waits for it.
            let player = stage.player().clone();
            let wait = std::thread::spawn(move || player.wait_for_log_colors());
            while !wait.is_finished() {
                stage.run(Duration::from_millis(5));
            }
            wait.join().unwrap();
            assert_eq!(primaries(&stage), expected);
        }
        stage.close();
    });
}

#[test]
fn an_hdr_output_does_not_reach_the_still() {
    if !sample_or_skip("360-equirect-mono-audio.mp4", true) {
        return;
    }
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        stage.open_paused("360-equirect-mono-audio.mp4", 0.5);
        let (asked, ordinary) = stage.screenshot();
        assert_eq!(asked, Still::View);
        for (name, value) in HDR {
            stage.player().set_mpv_property(name, value).unwrap();
        }
        stage.run(Duration::from_millis(300));
        let window = stage.window();
        let (_, still) = stage.screenshot();
        let off = difference(&still, &ordinary);
        assert!(off < 0.5, "HDR colours in the file: {off:.2}");
        for (name, value) in HDR {
            assert_eq!(stage.player().mpv_property(name).unwrap(), value);
        }
        stage.run(Duration::from_millis(300));
        assert!(difference(&stage.window(), &window) < 0.2);
        stage.close();
    });
}

/// How often mpv's video thread gave up waiting for the GL thread, from mpv's log: each time it and
/// whoever sets an option stood still for 200 ms.
fn waits_given_up(log: &Path) -> usize {
    std::fs::read_to_string(log)
        .unwrap()
        .lines()
        .filter(|line| {
            line.contains("mpv_render_context_render() not being called")
                || line.contains("mpv_render_report_swap() not being called")
        })
        .count()
}

#[test]
fn a_still_of_a_playing_video_does_not_hold_the_gl_thread_up() {
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let logs = tempfile::tempdir().unwrap();
        let log = logs.path().join("mpv.log");
        let options = vec![("log-file".into(), log.to_str().unwrap().into())];
        let stage = Stage::with_options(&dll, options);
        open_and_wait(&stage.f, "h264-1080p.mp4");
        let table = invert_table(stage.f.data.path());
        stage.player().set_log_colors(table).unwrap();
        for (name, value) in HDR {
            stage.player().set_mpv_property(name, value).unwrap();
        }
        stage.run(Duration::from_millis(500));
        // The first one also builds the shaders.
        stage.screenshot();
        let before = waits_given_up(&log);
        // The options above were set on this thread, which took no frame meanwhile.
        assert!(before > 0, "mpv's log no longer tells of these waits");
        for _ in 0..8 {
            stage.screenshot();
            stage.run(Duration::from_millis(45));
        }
        // Not the time: a still waits for some frames of the video, longer on a busy machine.
        assert_eq!(waits_given_up(&log), before, "mpv waited in vain");
        stage.close();
    });
}

#[test]
fn options_the_user_changes_during_a_still_are_kept() {
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        stage.open_paused("h264-1080p.mp4", 1.0);
        let table = invert_table(stage.f.data.path());
        stage.player().set_log_colors(table).unwrap();
        stage.run(Duration::from_millis(300));
        let stop = Arc::new(AtomicBool::new(false));
        let (player, stopped) = (stage.player().clone(), stop.clone());
        let user = std::thread::spawn(move || {
            while !stopped.load(Ordering::SeqCst) {
                player.set_fill_screen(true).unwrap();
                player.set_subtitle_visibility(false).unwrap();
                let sphere = ProjectionOverride::Equirectangular {
                    stereo: StereoLayout::Mono,
                };
                player.set_projection(Some(sphere)).unwrap();
                player
                    .set_projection(Some(ProjectionOverride::Flat))
                    .unwrap();
                player.set_fill_screen(false).unwrap();
                player.set_subtitle_visibility(true).unwrap();
            }
        });
        let still = Still::Frame {
            width: 640,
            height: 360,
        };
        for _ in 0..60 {
            pixels_of(640, 360, |fbo| {
                stage.player().render_still(still, fbo, 640, 360).unwrap();
            });
            stage.run(Duration::from_millis(3));
        }
        stop.store(true, Ordering::SeqCst);
        while !user.is_finished() {
            stage.run(Duration::from_millis(5));
        }
        user.join().unwrap();
        for (name, value) in [
            ("keepaspect", "yes"),
            ("sub-visibility", "yes"),
            ("panscan", "0.000000"),
        ] {
            assert_eq!(stage.player().mpv_property(name).unwrap(), value, "{name}");
        }
        stage.close();
    });
}

/// A 24-bit BMP of `w` x `h` pixels with another colour in each quarter: red, green above blue, white.
fn quarters(w: u32, h: u32) -> Vec<u8> {
    let row = (w * 3).div_ceil(4) * 4;
    let mut out = b"BM".to_vec();
    for v in [
        54 + row * h,
        0,
        54,
        40,
        w,
        h,
        1 | 24 << 16,
        0,
        row * h,
        0,
        0,
        0,
        0,
    ] {
        out.extend(v.to_le_bytes());
    }
    // Rows from the bottom, colours as blue, green, red.
    for y in (0..h).rev() {
        let start = out.len();
        for x in 0..w {
            out.extend(match (x < w / 2, y < h / 2) {
                (true, true) => [0, 0, 255],
                (false, true) => [0, 255, 0],
                (true, false) => [255, 0, 0],
                (false, false) => [255, 255, 255],
            });
        }
        out.resize(start + row as usize, 0);
    }
    out
}

impl Stage {
    /// Opens a picture file of 1600 x 800 pixels, turned a quarter to the right.
    fn open_turned_picture(&self) {
        let path = self.f.data.path().join("quarters.bmp");
        std::fs::write(&path, quarters(1600, 800)).unwrap();
        self.player().open(&path).unwrap();
        self.run(Duration::from_millis(800));
        self.player().set_rotation(90).unwrap();
        self.run(Duration::from_millis(400));
    }
}

#[test]
fn a_turned_picture_is_saved_upright_and_keeps_its_zoom() {
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        stage.open_turned_picture();
        stage.player().zoom_image(3.0, None).unwrap();
        stage.player().pan_image(30.0, 200.0).unwrap();
        stage.run(Duration::from_millis(400));
        let (window, view) = (stage.window(), stage.player().image_view());
        // As large as this it could not be panned in a window of the still's size.
        assert!(view.unwrap().pannable, "{view:?}");
        for _ in 0..5 {
            let (asked, px) = stage.screenshot();
            let (width, height) = (800, 1600);
            assert_eq!(asked, Still::Frame { width, height });
            let at = |x: usize, y: usize| &px[(y * 800 + x) * 4..][..3];
            let near =
                |got: &[u8], want: [u8; 3]| got.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 12);
            // Clockwise: the left half is at the top, the upper half on the right.
            assert!(near(at(4, 4), [0, 0, 255]), "{:?}", at(4, 4));
            assert!(near(at(790, 4), [255, 0, 0]), "{:?}", at(790, 4));
            assert!(near(at(4, 1590), [255, 255, 255]), "{:?}", at(4, 1590));
            assert!(near(at(790, 1590), [0, 255, 0]), "{:?}", at(790, 1590));
            stage.run(Duration::from_millis(150));
        }
        assert_eq!(stage.player().image_view(), view);
        let off = difference(&stage.window(), &window);
        assert!(off < 0.01, "the window changed: {off:.3}");
        stage.close();
    });
}

/// The pass of the photo editor reads the picture mpv drew for it: every orientation must come out as
/// the same scene, mirrored files included.
#[test]
fn the_pass_of_the_photo_editor_shows_every_orientation_upright() {
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        let player = stage.player();
        for orientation in 1..=8u8 {
            let path = stage.f.data.path().join(format!("{orientation}.jpg"));
            std::fs::write(&path, orientation::jpeg(orientation)).unwrap();
            player.open(&path).unwrap();
            stage.run(Duration::from_millis(600));
            let ready = stage.f.rec.edit_ready.lock().unwrap().len();
            player.edit_begin().unwrap();
            for _ in 0..200 {
                stage.run(Duration::from_millis(50));
                if stage.f.rec.edit_ready.lock().unwrap().len() > ready {
                    break;
                }
            }
            assert_eq!(stage.f.rec.edit_ready.lock().unwrap().last(), Some(&true));
            for (mirror, expected) in [(false, [0, 1, 2, 3]), (true, [1, 0, 3, 2])] {
                let adjustments = lanterna_core::image::edit::Adjustments {
                    mirror,
                    ..Default::default()
                };
                player.edit_set(adjustments).unwrap();
                let (sw, sh) = WINDOW;
                let pass = player.edit_pass(sw as u32, sh as u32).unwrap();
                let (w, h) = (pass.picture.0 as i32, pass.picture.1 as i32);
                let px = pixels_of(w, h, |fbo| {
                    player.render_frame(fbo, w, h, false).unwrap();
                });
                let [a, b, c, d, e, f] = ["a", "b", "c", "d", "e", "f"].map(|letter| {
                    let name = format!("edit_map_{letter}");
                    let found = pass.uniforms.iter().find(|(n, _)| *n == name);
                    f64::from(found.unwrap().1)
                });
                // The middle of each quarter: a small picture is not enlarged and lies in the centre.
                let (qw, qh) = (
                    orientation::WIDTH as f64 / 4.0,
                    orientation::HEIGHT as f64 / 4.0,
                );
                let corners = [(-qw, -qh), (qw, -qh), (-qw, qh), (qw, qh)].map(|(x, y)| {
                    let (u, v) = (0.5 + x / f64::from(sw), 0.5 + y / f64::from(sh));
                    let (u, v) = (a * u + b * v + c, d * u + e * v + f);
                    let (x, y) = ((u * f64::from(w)) as usize, (v * f64::from(h)) as usize);
                    let got = &px[(y * w as usize + x) * 4..][..3];
                    let off = |i: &usize| -> u32 {
                        let colour = orientation::QUARTERS[*i];
                        got.iter()
                            .zip(colour)
                            .map(|(a, b)| u32::from(a.abs_diff(b)))
                            .sum()
                    };
                    (0..4usize).min_by_key(off).unwrap()
                });
                assert_eq!(
                    corners, expected,
                    "orientation {orientation}, mirror {mirror}"
                );
            }
            player.edit_end().unwrap();
        }
        stage.close();
    });
}

#[test]
fn a_zoom_of_a_picture_during_a_still_is_kept() {
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        stage.open_turned_picture();
        let still = Still::Frame {
            width: 200,
            height: 400,
        };
        let number =
            |name: &str| -> f64 { stage.player().mpv_property(name).unwrap().parse().unwrap() };
        for round in 0..40u32 {
            // The view thread hands the zoom to mpv at any moment of the stills.
            let factor = if round % 2 == 0 { 5.0 } else { 0.4 };
            let player = stage.player().clone();
            let user = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_micros(u64::from(round) * 700));
                player.zoom_image(factor, None).unwrap();
            });
            for _ in 0..12 {
                pixels_of(200, 400, |fbo| {
                    stage.player().render_still(still, fbo, 200, 400).unwrap();
                });
            }
            user.join().unwrap();
            stage.run(Duration::from_millis(60));
            // The picture fits the window at 480 / 1600.
            let scale = stage.player().image_view().unwrap().scale;
            let (zoom, wanted) = (number("video-zoom"), (scale / 0.3).log2());
            assert!(
                (zoom - wanted).abs() < 1e-3,
                "round {round}: {zoom} {wanted}"
            );
        }
        stage.close();
    });
}

/// A slideshow opens the next picture whenever it likes.
#[test]
fn the_values_of_a_still_do_not_reach_the_next_picture() {
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        stage.open_turned_picture();
        let still = Still::Frame {
            width: 200,
            height: 400,
        };
        let next = stage.f.data.path().join("next.bmp");
        std::fs::write(&next, quarters(1600, 1200)).unwrap();
        let first = stage.f.data.path().join("quarters.bmp");
        for round in 0..16 {
            stage.player().zoom_image(5.0, None).unwrap();
            stage.run(Duration::from_millis(100));
            let file = if round % 2 == 0 { &next } else { &first };
            stage.player().open(file).unwrap();
            for _ in 0..12 {
                pixels_of(200, 400, |fbo| {
                    stage.player().render_still(still, fbo, 200, 400).unwrap();
                });
            }
            stage.run(Duration::from_millis(400));
            assert!(stage.player().image_view().unwrap().fit);
            let zoom: f64 = stage
                .player()
                .mpv_property("video-zoom")
                .unwrap()
                .parse()
                .unwrap();
            // Both pictures are larger than the window: mpv's own fit.
            let wanted = 0.0;
            assert!(
                (zoom - wanted).abs() < 1e-3,
                "round {round}: {zoom} {wanted}"
            );
        }
        stage.close();
    });
}

/// A large PNG of noise takes a while to write: the picture is zoomed and the next file opens meanwhile.
#[test]
fn nobody_waits_for_a_large_capture_to_be_written() {
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        let (large, next) = (
            stage.f.data.path().join("large.bmp"),
            stage.f.data.path().join("next.bmp"),
        );
        let mut noise = quarters(6000, 4000);
        let mut seed = 1u32;
        for byte in &mut noise[54..] {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *byte = seed as u8;
        }
        std::fs::write(&large, noise).unwrap();
        std::fs::write(&next, quarters(400, 200)).unwrap();
        stage.player().open(&large).unwrap();
        stage.run(Duration::from_millis(2000));
        let zoom = || -> f64 {
            let text = stage.player().mpv_property("video-zoom").unwrap();
            text.parse().unwrap()
        };
        assert_eq!(zoom(), 0.0);

        let (player, path) = (
            stage.player().clone(),
            stage.f.data.path().join("large.png"),
        );
        let shot = std::thread::spawn(move || player.screenshot(&path));
        stage.run(Duration::from_millis(100));
        assert!(!shot.is_finished(), "the capture is too fast for this test");
        let began = Instant::now();
        stage.player().zoom_image(4.0, None).unwrap();
        while zoom() == 0.0 {
            assert!(!shot.is_finished(), "the zoom waited for the capture");
            stage.run(Duration::from_millis(5));
        }
        let zoomed = began.elapsed();
        let before = stage.f.rec.loaded.lock().unwrap().len();
        stage.player().open(&next).unwrap();
        while stage.f.rec.loaded.lock().unwrap().len() == before {
            assert!(!shot.is_finished(), "the next file waited for the capture");
            stage.run(Duration::from_millis(5));
        }
        eprintln!(
            "zoomed after {zoomed:?}, next file after {:?}",
            began.elapsed()
        );
        while !shot.is_finished() {
            stage.run(Duration::from_millis(20));
        }
        eprintln!(
            "written after {:?}: {:?}",
            began.elapsed(),
            shot.join().unwrap()
        );
        stage.close();
    });
}

#[test]
fn a_sphere_without_a_picture_is_not_saved() {
    if !sample_or_skip("360-equirect-mono-audio.mp4", true) {
        return;
    }
    run_mpv(60, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        stage.open_paused("360-equirect-mono-audio.mp4", 0.5);
        stage.player().set_mpv_property("vid", "no").unwrap();
        stage.run(Duration::from_millis(300));
        let path = stage.f.data.path().join("none.png");
        assert!(stage.player().screenshot(&path).is_err());
        assert!(stage.requests.try_recv().is_err(), "the host was asked");
        assert!(!path.exists());
        stage.close();
    });
}

/// At the end of a file mpv has no next frame: it decodes the last one again, and until then the picture
/// has the conversion without its tag.
#[test]
fn log_colours_changed_at_the_end_of_an_hdr_file_are_complete_in_the_still() {
    if !sample_or_skip("hevc10-hdr10-2160p.mp4", true) {
        return;
    }
    run_mpv(120, |dll| {
        let Some(_gl) = Context::new() else { return };
        let stage = Stage::new(&dll);
        let info = open_and_wait(&stage.f, "hevc10-hdr10-2160p.mp4");
        let near_end = (info.duration - 0.4).to_string();
        stage.run(Duration::from_millis(500));
        stage
            .player()
            .set_mpv_property("time-pos", &near_end)
            .unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        while stage.player().mpv_property("eof-reached").unwrap() != "yes" {
            assert!(Instant::now() < end, "the end did not come");
            stage.run(Duration::from_millis(50));
        }
        for round in 0..3 {
            let choice = LogColors::from_id("slog3").unwrap();
            stage.player().set_log_colors(choice).unwrap();
            let (_, at_once) = stage.screenshot();
            assert_eq!(
                stage
                    .player()
                    .mpv_property("video-out-params/gamma")
                    .unwrap(),
                "bt.1886"
            );
            stage.run(Duration::from_millis(1500));
            let (_, settled) = stage.screenshot();
            let off = difference(&at_once, &settled);
            assert!(off < 0.5, "round {round}: half converted: {off:.2}");
            stage.player().set_log_colors(LogColors::Off).unwrap();
            stage.run(Duration::from_millis(1000));
        }
        stage.close();
    });
}

#[test]
fn a_host_that_cannot_draw_leaves_no_file() {
    if !sample_or_skip("360-equirect-mono-audio.mp4", true) {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |c| c.render_api = true);
        open_and_wait(&f, "360-equirect-mono-audio.mp4");
        let path = f.data.path().join("none.png");
        assert!(f.player.screenshot(&path).is_err());
        assert!(!path.exists());
        f.player.shutdown();
    });
}
