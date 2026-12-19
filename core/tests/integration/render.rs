//! Render-API mode and the offscreen OpenGL renderer.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::common::mpv::run_mpv;
use crate::common::paths::sample_or_skip;
use crate::support::*;
use lanterna_core::{CoreError, ProjectionOverride, RenderHost, StereoLayout, ViewState};

/// Renders the 360 view to images in `core/target-360-check/` through a real (minimised) mpv window.
/// Run by hand: `cargo test -p lanterna-core --test integration -- --ignored --test-threads=1 render_360`.
#[test]
#[ignore = "opens an mpv window and writes images; run by hand"]
fn render_360_check_images() {
    if !sample_or_skip("360-equirect-mono.mp4", true) {
        return;
    }
    run_mpv(180, |dll| {
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target-360-check");
        std::fs::create_dir_all(&out).unwrap();
        let f = start(&dll, |c| {
            for (k, v) in [
                ("vo", "gpu-next"),
                ("force-window", "yes"),
                ("geometry", "1280x720"),
                ("window-minimized", "yes"),
                ("hwdec", "auto-safe"),
            ] {
                c.mpv_options.push((k.into(), v.into()));
            }
        });
        let shot = |f: &Fixture, name: &str, yaw: f64, pitch: f64, fov: f64| {
            f.player.set_view(yaw, pitch, fov).unwrap();
            let want = format!("eq_fov={:.4}", f.player.view().fov);
            wait_for(5, "view pushed", || {
                f.player
                    .mpv_property("glsl-shader-opts")
                    .unwrap_or_default()
                    .contains(&want)
            });
            std::thread::sleep(Duration::from_millis(400));
            f.player.screenshot(&out.join(name)).unwrap();
        };
        open_and_wait(&f, "360-equirect-mono.mp4");
        f.player.set_paused(true).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        for (name, yaw, pitch, fov) in [
            ("mono-yaw000-pitch00-fov90.png", 0.0, 0.0, 90.0),
            ("mono-yaw090-pitch00-fov90.png", 90.0, 0.0, 90.0),
            ("mono-yaw180-pitch00-fov90.png", 180.0, 0.0, 90.0),
            ("mono-yaw-090-pitch00-fov90.png", -90.0, 0.0, 90.0),
            ("mono-yaw000-pitch45-fov60.png", 0.0, 45.0, 60.0),
            ("mono-yaw000-pitch-45-fov100.png", 0.0, -45.0, 100.0),
            ("mono-yaw000-pitch90-fov100.png", 0.0, 90.0, 100.0),
            ("mono-yaw000-pitch-90-fov100.png", 0.0, -90.0, 100.0),
            ("mono-yaw180-pitch00-fov120-seam.png", 180.0, 0.0, 120.0),
            ("mono-yaw045-pitch20-fov30-zoomed.png", 45.0, 20.0, 30.0),
            ("mono-yaw000-pitch00-fov120-wide.png", 0.0, 0.0, 120.0),
        ] {
            shot(&f, name, yaw, pitch, fov);
        }
        // Roll from a forced override is not exposed by the setters; stereo and the MKV/V1 files:
        open_and_wait(&f, "360-equirect-stereo-tb.mp4");
        f.player.set_paused(true).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        shot(&f, "stereo-tb-yaw000-pitch00-fov90.png", 0.0, 0.0, 90.0);
        open_and_wait(&f, "360-equirect-v1.mp4");
        f.player.set_paused(true).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        f.player.reset_view().unwrap();
        shot(
            &f,
            "v1-initial-heading90.png",
            f.player.view().yaw,
            0.0,
            90.0,
        );
        // A flat file with metadata missing, forced to 360 and back.
        open_and_wait(&f, "360-equirect-nometa.mp4");
        f.player.set_paused(true).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        f.player
            .screenshot(&out.join("nometa-flat-before-override.png"))
            .unwrap();
        f.player
            .set_projection(Some(ProjectionOverride::Equirectangular {
                stereo: StereoLayout::Mono,
            }))
            .unwrap();
        shot(&f, "nometa-forced-360-yaw000.png", 0.0, 0.0, 90.0);
        f.player.set_projection(None).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        f.player
            .screenshot(&out.join("nometa-flat-after-override.png"))
            .unwrap();
        f.player.shutdown();
    });
}

/// Render API mode without a renderer attached: mpv holds the video output back but the demuxer
/// still opens the file, so `FileLoaded` (with duration and tracks) is reported.
#[test]
fn render_mode_loads_file_without_renderer() {
    run_mpv(60, |dll| {
        let f = start(&dll, |c| c.render_api = true);
        let info = open_and_wait(&f, "h264-1080p.mp4");
        assert!(
            (info.duration - 30.0).abs() < 1.0,
            "duration {}",
            info.duration
        );
        // Drawing and attaching need a renderer / the right config.
        assert!(matches!(
            f.player.render_frame(0, 64, 64, false),
            Err(CoreError::InvalidArgument(_))
        ));
        f.player.detach_renderer();
        f.player.report_swap();
        f.player.shutdown();
    });
}

/// The shell can switch output options at runtime (the macOS EDR path sets mpv's target colour space) and
/// read them back; a bad value is an error, not a panic.
#[test]
fn mpv_property_can_be_set_at_runtime() {
    run_mpv(30, |dll| {
        let f = start(&dll, |c| c.render_api = true);
        f.player.set_mpv_property("target-trc", "pq").unwrap();
        f.player.set_mpv_property("target-peak", "1600").unwrap();
        assert_eq!(f.player.mpv_property("target-trc").unwrap(), "pq");
        assert_eq!(f.player.mpv_property("target-peak").unwrap(), "1600");
        f.player.set_mpv_property("target-trc", "auto").unwrap();
        assert_eq!(f.player.mpv_property("target-trc").unwrap(), "auto");
        assert!(
            f.player
                .set_mpv_property("target-trc", "not-a-curve")
                .is_err()
        );
        f.player.shutdown();
        assert!(f.player.set_mpv_property("target-trc", "pq").is_err());
    });
}

/// In render API mode the host projects 360 video: the core detects and reports the projection and keeps
/// the view, but sets no shader and no output option in mpv. The sample has a (silent) audio track because
/// without a renderer mpv only gets as far as loading when there is audio to play.
#[test]
fn render_mode_reports_projection_without_shader() {
    if !sample_or_skip("360-equirect-mono-audio.mp4", true) {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |c| c.render_api = true);
        let info = open_and_wait(&f, "360-equirect-mono-audio.mp4");
        assert!(info.projection.is_360());
        assert_eq!(f.player.projection(), info.projection);
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        // No shader, but the sphere still needs mpv's own aspect, zoom and pan out of the way.
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "no");
        f.player.set_view(40.0, 10.0, 60.0).unwrap();
        assert_eq!(
            f.player.view(),
            ViewState {
                yaw: 40.0,
                pitch: 10.0,
                roll: 0.0,
                fov: 60.0
            }
        );
        f.player.rotate_view(10.0, 0.0).unwrap();
        assert_eq!(f.player.view().yaw, 50.0);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(f.player.mpv_property("glsl-shaders").unwrap(), "");
        f.player
            .set_projection(Some(ProjectionOverride::Flat))
            .unwrap();
        wait_for(10, "projection notice", || {
            !f.rec.projections.lock().unwrap().is_empty()
        });
        assert!(!f.player.projection().is_360());
        assert_eq!(f.player.mpv_property("keepaspect").unwrap(), "yes");
        f.player.shutdown();
    });
}

struct NoopHost;
impl RenderHost for NoopHost {
    fn get_proc_address(&self, _name: String) -> u64 {
        0
    }
    fn on_frame_ready(&self) {}
}

#[test]
fn renderer_needs_render_api_mode() {
    run_mpv(30, |dll| {
        let f = start(&dll, |_| {});
        assert!(matches!(
            f.player.attach_gl_renderer(Arc::new(NoopHost)),
            Err(CoreError::InvalidArgument(_))
        ));
        f.player.shutdown();
    });
}

#[cfg(target_os = "macos")]
mod gl {
    //! Offscreen OpenGL context through CGL (test-only FFI), used to drive the real render API.
    use super::*;
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Instant;

    #[link(name = "OpenGL", kind = "framework")]
    unsafe extern "C" {
        fn CGLChoosePixelFormat(
            attribs: *const c_int,
            pix: *mut *mut c_void,
            npix: *mut c_int,
        ) -> c_int;
        fn CGLCreateContext(pix: *mut c_void, share: *mut c_void, ctx: *mut *mut c_void) -> c_int;
        fn CGLSetCurrentContext(ctx: *mut c_void) -> c_int;
        fn CGLDestroyContext(ctx: *mut c_void) -> c_int;
        fn CGLDestroyPixelFormat(pix: *mut c_void) -> c_int;
        fn glGenFramebuffers(n: i32, ids: *mut u32);
        fn glBindFramebuffer(target: u32, id: u32);
        fn glGenTextures(n: i32, ids: *mut u32);
        fn glBindTexture(target: u32, id: u32);
        fn glTexImage2D(
            t: u32,
            level: i32,
            internal: i32,
            w: i32,
            h: i32,
            border: i32,
            fmt: u32,
            ty: u32,
            data: *const c_void,
        );
        fn glFramebufferTexture2D(
            target: u32,
            attachment: u32,
            textarget: u32,
            tex: u32,
            level: i32,
        );
        fn glCheckFramebufferStatus(target: u32) -> u32;
        fn glReadPixels(x: i32, y: i32, w: i32, h: i32, fmt: u32, ty: u32, data: *mut c_void);
        fn glFinish();
        fn glClearColor(r: f32, g: f32, b: f32, a: f32);
        fn glClear(mask: u32);
    }
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    const GL_FRAMEBUFFER: u32 = 0x8D40;
    const GL_TEXTURE_2D: u32 = 0x0DE1;
    const GL_RGBA: u32 = 0x1908;
    const GL_UNSIGNED_BYTE: u32 = 0x1401;
    const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
    const GL_COLOR_BUFFER_BIT: u32 = 0x4000;
    const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
    const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

    struct Host {
        ready: AtomicBool,
        calls: AtomicUsize,
    }
    impl RenderHost for Host {
        fn get_proc_address(&self, name: String) -> u64 {
            let Ok(c) = CString::new(name) else { return 0 };
            // SAFETY: `c` is a valid C string; RTLD_DEFAULT searches the loaded images.
            unsafe { dlsym(RTLD_DEFAULT, c.as_ptr()) as u64 }
        }
        fn on_frame_ready(&self) {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.ready.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn renders_a_frame_into_an_offscreen_fbo_and_detaches_cleanly() {
        run_mpv(90, |dll| {
            // kCGLPFAOpenGLProfile (99) = kCGLOGLPVersion_3_2_Core, kCGLPFAAccelerated (73), end.
            let attribs: [c_int; 5] = [99, 0x3200, 73, 0, 0];
            let (mut pix, mut n, mut ctx) = (std::ptr::null_mut(), 0, std::ptr::null_mut());
            // SAFETY: plain CGL calls with valid out-pointers; the context is made current on this
            // thread only and destroyed at the end.
            unsafe {
                if CGLChoosePixelFormat(attribs.as_ptr(), &mut pix, &mut n) != 0 || pix.is_null() {
                    eprintln!("SKIPPED: no OpenGL pixel format (headless machine?)");
                    return;
                }
                assert_eq!(
                    CGLCreateContext(pix, std::ptr::null_mut(), &mut ctx),
                    0,
                    "CGLCreateContext"
                );
                CGLDestroyPixelFormat(pix);
                assert_eq!(CGLSetCurrentContext(ctx), 0);
            }
            let (w, h) = (640, 360);
            let (mut fbo, mut tex) = (0u32, 0u32);
            // SAFETY: GL context is current; out-pointers are valid; null texture data is allowed.
            unsafe {
                glGenTextures(1, &mut tex);
                glBindTexture(GL_TEXTURE_2D, tex);
                glTexImage2D(
                    GL_TEXTURE_2D,
                    0,
                    GL_RGBA as i32,
                    w,
                    h,
                    0,
                    GL_RGBA,
                    GL_UNSIGNED_BYTE,
                    std::ptr::null(),
                );
                glGenFramebuffers(1, &mut fbo);
                glBindFramebuffer(GL_FRAMEBUFFER, fbo);
                glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, tex, 0);
                assert_eq!(
                    glCheckFramebufferStatus(GL_FRAMEBUFFER),
                    GL_FRAMEBUFFER_COMPLETE
                );
            }

            let f = start(&dll, |c| c.render_api = true);
            let host = Arc::new(Host {
                ready: AtomicBool::new(false),
                calls: AtomicUsize::new(0),
            });
            f.player.attach_gl_renderer(host.clone()).expect("attach");
            assert!(
                f.player.attach_gl_renderer(host.clone()).is_err(),
                "second attach must fail"
            );
            open_and_wait(&f, "h264-1080p.mp4");

            let mut drawn = false;
            let end = Instant::now() + Duration::from_secs(20);
            while Instant::now() < end && !drawn {
                if host.ready.swap(false, Ordering::SeqCst) {
                    drawn = f
                        .player
                        .render_frame(fbo as i32, w, h, true)
                        .expect("render");
                    if drawn {
                        f.player.report_swap();
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(drawn, "no frame was drawn");
            assert!(host.calls.load(Ordering::SeqCst) > 0);
            let mut px = vec![0u8; (w * h * 4) as usize];
            // SAFETY: `px` holds w*h RGBA bytes; the FBO is bound and complete.
            unsafe {
                glFinish();
                glBindFramebuffer(GL_FRAMEBUFFER, fbo);
                glReadPixels(
                    0,
                    0,
                    w,
                    h,
                    GL_RGBA,
                    GL_UNSIGNED_BYTE,
                    px.as_mut_ptr().cast(),
                );
            }
            assert!(px.iter().any(|b| *b != 0), "framebuffer is still empty");

            // A second render with no new frame must still draw (mpv redraws the last frame):
            // clear the FBO to a known colour, render again, the colour must be gone.
            // SAFETY: the FBO is bound and complete; `px` holds w*h RGBA bytes.
            unsafe {
                glClearColor(1.0, 0.0, 1.0, 1.0);
                glClear(GL_COLOR_BUFFER_BIT);
            }
            let again = f
                .player
                .render_frame(fbo as i32, w, h, true)
                .expect("redraw");
            let mut px2 = vec![0u8; (w * h * 4) as usize];
            // SAFETY: as above.
            unsafe {
                glFinish();
                glBindFramebuffer(GL_FRAMEBUFFER, fbo);
                glReadPixels(
                    0,
                    0,
                    w,
                    h,
                    GL_RGBA,
                    GL_UNSIGNED_BYTE,
                    px2.as_mut_ptr().cast(),
                );
            }
            let magenta = (0..px2.len() / 4)
                .filter(|i| px2[i * 4] == 255 && px2[i * 4 + 1] == 0 && px2[i * 4 + 2] == 255)
                .count();
            assert!(
                magenta < px2.len() / 4 / 2,
                "redraw without a new frame left the cleared colour ({again})"
            );

            f.player.detach_renderer();
            let calls = host.calls.load(Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(
                host.calls.load(Ordering::SeqCst),
                calls,
                "host called after detach"
            );
            assert!(matches!(
                f.player.render_frame(fbo as i32, w, h, true),
                Err(CoreError::InvalidArgument(_))
            ));
            let t = Instant::now();
            f.player.shutdown();
            assert!(
                t.elapsed() < Duration::from_secs(10),
                "shutdown took {:?}",
                t.elapsed()
            );
            // SAFETY: the context was created above and nothing uses it any more.
            unsafe {
                CGLSetCurrentContext(std::ptr::null_mut());
                CGLDestroyContext(ctx);
            }
        });
    }
}
