//! Integration tests for still and animated images against the real libmpv.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::common::mpv::run_mpv;
use crate::common::paths::sample_or_skip;
use crate::support::*;
use lanterna_core::library::recent_tracker::RecentTracker;
use lanterna_core::{
    CoreError, EndReason, ImageFormat, MediaInfo, MediaKind, ProjectionOverride, Repeat,
    ResumeStore, SeekPrecision, StereoLayout,
};

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + u32::from(b)) % 65_521;
        s2 = (s2 + s1) % 65_521;
    }
    (s2 << 16) | s1
}

pub(crate) fn png_chunk(ctype: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(ctype);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(ctype);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    out
}

/// Builds a valid uncompressed (zlib-stored) RGB24 PNG of size `w`x`h`.
pub(crate) fn make_png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut row = Vec::with_capacity(1 + 3 * (w as usize));
    row.push(0); // filter: None
    for _ in 0..w {
        row.extend_from_slice(&rgb);
    }
    let mut raw = Vec::with_capacity((h as usize) * row.len());
    for _ in 0..h {
        raw.extend_from_slice(&row);
    }
    assert!(raw.len() <= u16::MAX as usize);
    let len = raw.len() as u16;
    let mut zlib = Vec::with_capacity(2 + 5 + raw.len() + 4);
    zlib.extend_from_slice(&[0x78, 0x01]);
    zlib.push(0x01); // BFINAL=1, BTYPE=00 (stored)
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    out.extend_from_slice(&png_chunk(b"IDAT", &zlib));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}

/// Builds a valid 24-bit uncompressed BMP of size `w`x`h`.
pub(crate) fn make_bmp(w: u32, h: u32, bgr: [u8; 3]) -> Vec<u8> {
    let row_bytes = (w * 3).div_ceil(4) * 4;
    let img_size = row_bytes * h;
    let file_size = 54 + img_size;
    let mut out = Vec::with_capacity(file_size as usize);
    // BITMAPFILEHEADER
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    // BITMAPINFOHEADER
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&24u16.to_le_bytes()); // bpp
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&img_size.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    for _ in 0..h {
        for _ in 0..w {
            out.extend_from_slice(&bgr);
        }
        let pad = (row_bytes - w * 3) as usize;
        out.extend(std::iter::repeat_n(0u8, pad));
    }
    out
}

/// Builds an ICO containing two PNG entries: `(w1, h1)` first, `(w2, h2)` second.
pub(crate) fn make_ico_two_sizes(w1: u8, h1: u8, w2: u8, h2: u8) -> Vec<u8> {
    let png1 = make_png(u32::from(w1), u32::from(h1), [0x10, 0x20, 0x30]);
    let png2 = make_png(u32::from(w2), u32::from(h2), [0xC0, 0x40, 0x20]);
    let off1 = 6u32 + 32;
    let off2 = off1 + png1.len() as u32;

    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0, 2, 0]); // ICO, 2 images
    // Entry 1
    out.extend_from_slice(&[w1, h1, 0, 0, 1, 0, 24, 0]);
    out.extend_from_slice(&(png1.len() as u32).to_le_bytes());
    out.extend_from_slice(&off1.to_le_bytes());
    // Entry 2
    out.extend_from_slice(&[w2, h2, 0, 0, 1, 0, 24, 0]);
    out.extend_from_slice(&(png2.len() as u32).to_le_bytes());
    out.extend_from_slice(&off2.to_le_bytes());
    out.extend_from_slice(&png1);
    out.extend_from_slice(&png2);
    out
}

/// Builds a valid 2x1 animated GIF89a with `frames` frames, `delay_cs` hundredths per frame, and
/// optional NETSCAPE2.0 raw loop count (`Some(0)` = forever, `None` = 1 pass, `Some(n)` = n+1 passes).
pub(crate) fn make_gif(frames: usize, delay_cs: u16, netscape_loop: Option<u16>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"GIF89a");
    // Logical Screen Descriptor: 2x1, GCT flag + 2-color table (size=0 -> 2 entries)
    out.extend_from_slice(&[2, 0, 1, 0, 0x80, 0, 0]);
    // Global Color Table: color 0 = red, color 1 = blue
    out.extend_from_slice(&[0xFF, 0x00, 0x00, 0x00, 0x00, 0xFF]);
    if let Some(loops) = netscape_loop {
        out.extend_from_slice(&[0x21, 0xFF, 0x0B]);
        out.extend_from_slice(b"NETSCAPE2.0");
        out.extend_from_slice(&[0x03, 0x01]);
        out.extend_from_slice(&loops.to_le_bytes());
        out.push(0x00);
    }
    for i in 0..frames {
        out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00]);
        out.extend_from_slice(&delay_cs.to_le_bytes());
        out.extend_from_slice(&[0x00, 0x00]);
        // Image Descriptor: 2x1 at (0, 0), no LCT
        out.extend_from_slice(&[0x2C, 0, 0, 0, 0, 2, 0, 1, 0, 0]);
        // LZW min_code_size=2, 2-byte sub-block encoding [Clear=4, p0, p1, EOI=5]
        let payload = if i % 2 == 0 {
            [0x02, 0x02, 0x44, 0x0A, 0x00]
        } else {
            [0x02, 0x02, 0x0C, 0x0A, 0x00]
        };
        out.extend_from_slice(&payload);
    }
    out.push(0x3B);
    out
}

fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn open_path_and_wait(f: &Fixture, path: &Path) -> MediaInfo {
    let before = f.rec.loaded.lock().unwrap().len();
    f.player.open(path).unwrap();
    wait_for(20, "file loaded", || {
        f.rec.loaded.lock().unwrap().len() > before
    });
    f.rec.loaded.lock().unwrap().last().unwrap().clone()
}

#[test]
fn still_image_stays_on_screen_and_has_no_cast_or_recent_or_resume() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let bmp = write_file(
            dir.path(),
            "still.bmp",
            &make_bmp(32, 24, [0x20, 0x80, 0xE0]),
        );
        let f = start(&dll, |cfg| cfg.resume_rules = TEST_RESUME_RULES);
        let info = open_path_and_wait(&f, &bmp);

        assert_eq!(info.kind, MediaKind::Image);
        assert_eq!((info.video_width, info.video_height), (32, 24));
        assert_eq!(info.duration, 0.0);
        let details = info.image.as_ref().expect("image details");
        assert_eq!(details.format, Some(ImageFormat::Bmp));
        assert!(!details.animated);

        // Casting an image is unsupported.
        assert!(matches!(
            f.player.cast_media(),
            Err(CoreError::Unsupported(_))
        ));

        // Stays on screen for 1.5 s without ending.
        std::thread::sleep(Duration::from_millis(1500));
        assert!(
            f.rec.eof.lock().unwrap().is_empty(),
            "still image must stay on screen: {:?}",
            f.rec.eof.lock().unwrap()
        );
        assert_eq!(f.player.state().position, 0.0);
        assert_eq!(f.player.state().duration, 0.0);

        // RecentTracker does not track or list an image.
        let mut tracker = RecentTracker::default();
        let loaded = tracker.loaded(&info, true, Duration::ZERO);
        assert_eq!(loaded.current, None);
        assert_eq!(tracker.current(), None);

        // No resume entry written after shutdown.
        f.player.shutdown();
        let store = ResumeStore::load(f.data.path());
        assert_eq!(store.resume_position(&info.path, &TEST_RESUME_RULES), None);
        assert!(!f.data.path().join("resume.json").exists());
    });
}

#[test]
fn short_looping_gif_keeps_position_at_zero() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        // 3 frames x 0.1 s = 0.3 s pass, infinite loop.
        let gif = write_file(dir.path(), "loop.gif", &make_gif(3, 10, Some(0)));
        let f = start(&dll, |_| {});
        let info = open_path_and_wait(&f, &gif);

        assert_eq!(info.kind, MediaKind::Image);
        assert_eq!(info.duration, 0.0);
        let details = info.image.as_ref().expect("image details");
        assert_eq!(details.format, Some(ImageFormat::Gif));
        assert!(details.animated);
        assert_eq!(details.frame_count, Some(3));
        assert_eq!(details.loop_count, Some(0));

        // Wait across several loops (~1 s): stays playing, no EOF, position & duration remain 0.
        std::thread::sleep(Duration::from_secs(1));
        assert!(f.rec.eof.lock().unwrap().is_empty());
        let st = f.player.state();
        assert_eq!(st.position, 0.0);
        assert_eq!(st.duration, 0.0);
        assert!(!st.eof_reached);
        f.player.shutdown();
    });
}

#[test]
fn finite_gif_rests_without_end_of_file_and_restarts_on_play() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        // 2 frames x 0.1 s = 0.2 s pass, no NETSCAPE2.0 -> 1 pass.
        let gif = write_file(dir.path(), "once.gif", &make_gif(2, 10, None));
        let f = start(&dll, |_| {});
        let info = open_path_and_wait(&f, &gif);

        assert_eq!(info.kind, MediaKind::Image);
        assert_eq!(info.image.as_ref().unwrap().loop_count, Some(1));

        // Wait until mpv parks at EOF on the last frame.
        wait_for(10, "finite gif reaches end", || {
            f.player.state().eof_reached
        });
        assert!(
            f.rec.eof.lock().unwrap().is_empty(),
            "on_end_of_file(Eof) must not fire for images"
        );

        // Playing again restarts it without error.
        let restarts_before = f.rec.restarts.load(Ordering::SeqCst);
        f.player.set_paused(false).unwrap();
        wait_for(10, "restarted after end", || {
            f.rec.restarts.load(Ordering::SeqCst) > restarts_before
        });
        assert!(f.rec.eof.lock().unwrap().is_empty());
        f.player.shutdown();
    });
}

#[test]
fn png_named_jpg_opens_as_png_image() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let misnamed = write_file(
            dir.path(),
            "disguised.jpg",
            &make_png(20, 10, [0x40, 0x90, 0x20]),
        );
        let f = start(&dll, |_| {});
        let info = open_path_and_wait(&f, &misnamed);

        assert_eq!(info.kind, MediaKind::Image);
        assert_eq!((info.video_width, info.video_height), (20, 10));
        assert_eq!(info.image.as_ref().unwrap().format, Some(ImageFormat::Png));
        f.player.shutdown();
    });
}

#[test]
fn truncated_png_reports_error_and_player_stays_usable() {
    if !sample_or_skip("multi-audio-subs.mkv", true) {
        return;
    }
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let mut bad = make_png(16, 16, [0xFF, 0x00, 0x00]);
        bad.truncate(24);
        let bad_png = write_file(dir.path(), "broken.png", &bad);
        let f = start(&dll, |_| {});
        f.player.open(&bad_png).unwrap();

        wait_for(20, "error reported for truncated png", || {
            !f.rec.errors.lock().unwrap().is_empty()
                && f.rec.eof.lock().unwrap().contains(&EndReason::Error)
        });

        // The player opens a video next without trouble.
        let video = open_and_wait(&f, "multi-audio-subs.mkv");
        assert_eq!(video.kind, MediaKind::Video);
        f.player.shutdown();
    });
}

#[test]
fn ico_selects_the_largest_size() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let ico = write_file(dir.path(), "app.ico", &make_ico_two_sizes(16, 16, 64, 64));
        let f = start(&dll, |_| {});
        let info = open_path_and_wait(&f, &ico);

        assert_eq!(info.kind, MediaKind::Image);
        let details = info.image.as_ref().unwrap();
        assert_eq!(details.format, Some(ImageFormat::Ico));
        assert!(details.converted);
        assert_eq!((info.video_width, info.video_height), (64, 64));
        f.player.shutdown();
    });
}

#[test]
fn user_speed_on_video_returns_after_an_image() {
    if !sample_or_skip("h264-1080p.mp4", true) || !sample_or_skip("multi-audio-subs.mkv", true) {
        return;
    }
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let vid1 = dir.path().join("01.mp4");
        let img = write_file(dir.path(), "02.png", &make_png(16, 16, [0x10, 0x80, 0xC0]));
        let vid2 = dir.path().join("03.mkv");
        std::fs::copy(crate::common::paths::sample("h264-1080p.mp4", true), &vid1).unwrap();
        std::fs::copy(
            crate::common::paths::sample("multi-audio-subs.mkv", true),
            &vid2,
        )
        .unwrap();

        let f = start(&dll, |_| {});
        f.player.open_files([&vid1, &img, &vid2]).unwrap();
        wait_for(20, "first video loaded", || {
            f.rec.loaded.lock().unwrap().len() == 1
        });
        f.player.set_speed(1.5).unwrap();
        wait_for(10, "speed 1.5 applied", || {
            (f.player.state().speed - 1.5).abs() < 0.01
        });

        // Step to the image: file-local speed=1, global speed untouched.
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "image loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        assert_eq!(f.rec.loaded.lock().unwrap()[1].kind, MediaKind::Image);
        assert!((f.player.state().speed - 1.0).abs() < 0.01);

        // Step to the second video: user speed 1.5 comes back.
        let began = Instant::now();
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "second video loaded", || {
            f.rec.loaded.lock().unwrap().len() == 3
        });
        assert_eq!(f.rec.loaded.lock().unwrap()[2].kind, MediaKind::Video);
        wait_for(10, "speed 1.5 restored", || {
            (f.player.state().speed - 1.5).abs() < 0.01
        });
        assert!(began.elapsed() < Duration::from_secs(20));
        f.player.shutdown();
    });
}

fn mpv_f64(f: &Fixture, prop: &str) -> f64 {
    f.player
        .mpv_property(prop)
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(f64::NAN)
}

fn wait_mpv_f64(f: &Fixture, prop: &str, expected: f64) {
    wait_for(10, &format!("{prop} ~= {expected}"), || {
        let v = mpv_f64(f, prop);
        v.is_finite() && (v - expected).abs() < 1e-3
    });
}

#[test]
fn image_zoom_pan_rotation_360_and_video_reset() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let small = write_file(
            dir.path(),
            "small.bmp",
            &make_bmp(200, 200, [0x20, 0x80, 0xE0]),
        );
        let rect = write_file(
            dir.path(),
            "rect.bmp",
            &make_bmp(200, 100, [0xE0, 0x80, 0x20]),
        );
        let f = start(&dll, |_| {});

        // Under headless vo=null mpv reports osd-dimensions as 0x0; inject the viewport via the test seam.
        let osd_w = f.player.mpv_property("osd-dimensions/w").ok();
        let osd_h = f.player.mpv_property("osd-dimensions/h").ok();
        assert!(
            matches!(osd_w.as_deref(), None | Some("0"))
                && matches!(osd_h.as_deref(), None | Some("0")),
            "unexpected vo=null osd-dimensions: {osd_w:?}x{osd_h:?}"
        );
        f.player.simulate_viewport(1000.0, 800.0);

        // Small 200x200 image in 1000x800 viewport: mpv_fit=4.0, fit_scale=1.0 -> video-zoom=-2.0.
        // A crop chosen for a video does not reach the image, and is there again for the next video.
        f.player.set_fill_screen(true).unwrap();
        open_path_and_wait(&f, &small);
        let iv = f.player.image_view().expect("image view active");
        assert_eq!(mpv_f64(&f, "panscan"), 0.0);
        assert!(iv.fit && !iv.pannable && (iv.scale - 1.0).abs() < 1e-6);
        wait_mpv_f64(&f, "video-zoom", -2.0);
        wait_mpv_f64(&f, "video-pan-x", 0.0);
        wait_mpv_f64(&f, "video-pan-y", 0.0);

        // Toggle actual size on a small picture jumps to 2.0 (video-zoom = -1.0).
        f.player.toggle_image_actual_size(None).unwrap();
        let iv = f.player.image_view().unwrap();
        assert!(!iv.fit && !iv.pannable && (iv.scale - 2.0).abs() < 1e-6);
        wait_mpv_f64(&f, "video-zoom", -1.0);

        // Zoom in 4x -> scale 8.0 (1600x1600 > 1000x800, pannable), video-zoom = +1.0.
        f.player.zoom_image(4.0, None).unwrap();
        let iv = f.player.image_view().unwrap();
        assert!(!iv.fit && iv.pannable && (iv.scale - 8.0).abs() < 1e-6);
        f.player.pan_image(160.0, -80.0).unwrap();
        wait_mpv_f64(&f, "video-zoom", 1.0);
        wait_mpv_f64(&f, "video-pan-x", 0.1);
        wait_mpv_f64(&f, "video-pan-y", -0.05);

        // Invalid arguments are rejected.
        assert!(f.player.zoom_image(0.0, None).is_err());
        assert!(f.player.zoom_image(f64::NAN, None).is_err());
        assert!(f.player.pan_image(f64::INFINITY, 0.0).is_err());

        // Rotation resets the image view back to Fit.
        f.player.set_rotation(90).unwrap();
        let iv = f.player.image_view().unwrap();
        assert!(iv.fit && !iv.pannable && (iv.scale - 1.0).abs() < 1e-6);
        wait_mpv_f64(&f, "video-zoom", -2.0);
        wait_mpv_f64(&f, "video-pan-x", 0.0);
        wait_mpv_f64(&f, "video-pan-y", 0.0);

        // Switching to 360 hides image_view and ignores image commands; switching back returns to Fit.
        f.player.zoom_image(4.0, None).unwrap();
        wait_mpv_f64(&f, "video-zoom", 0.0);
        f.player
            .set_projection(Some(ProjectionOverride::Equirectangular {
                stereo: StereoLayout::Mono,
            }))
            .unwrap();
        assert_eq!(f.player.image_view(), None);
        f.player.zoom_image(2.0, None).unwrap();
        f.player.pan_image(50.0, 50.0).unwrap();
        f.player.set_projection(None).unwrap();
        let iv = f.player.image_view().unwrap();
        assert!(iv.fit && (iv.scale - 1.0).abs() < 1e-6);
        wait_mpv_f64(&f, "video-zoom", -2.0);

        // Rectangular 200x100 in 100x200 viewport: fit_scale = 0.5; rotating 90 deg makes it 100x200 (fit_scale = 1.0).
        f.player.simulate_viewport(100.0, 200.0);
        open_path_and_wait(&f, &rect);
        let iv = f.player.image_view().unwrap();
        assert!(iv.fit && (iv.scale - 0.5).abs() < 1e-6);
        wait_mpv_f64(&f, "video-zoom", 0.0);
        f.player.toggle_image_actual_size(None).unwrap();
        wait_mpv_f64(&f, "video-zoom", 1.0);
        f.player.pan_image(40.0, 0.0).unwrap();
        wait_mpv_f64(&f, "video-pan-x", 0.2);
        f.player.set_rotation(90).unwrap();
        let iv = f.player.image_view().unwrap();
        assert!(iv.fit && (iv.scale - 1.0).abs() < 1e-6);
        wait_mpv_f64(&f, "video-zoom", 0.0);
        wait_mpv_f64(&f, "video-pan-x", 0.0);

        // Zoom again, then open a video: file-local zoom/pan reset to 0 and image_view is None.
        f.player.zoom_image(2.0, None).unwrap();
        wait_mpv_f64(&f, "video-zoom", 1.0);
        if sample_or_skip("h264-1080p.mp4", true) {
            let video = open_and_wait(&f, "h264-1080p.mp4");
            assert_eq!(video.kind, MediaKind::Video);
            assert_eq!(f.player.image_view(), None);
            wait_mpv_f64(&f, "video-zoom", 0.0);
            wait_mpv_f64(&f, "panscan", 1.0);
            wait_mpv_f64(&f, "video-pan-x", 0.0);
            f.player.zoom_image(2.0, None).unwrap();
            f.player.pan_image(20.0, 20.0).unwrap();
            wait_mpv_f64(&f, "video-zoom", 0.0);
        }
        f.player.shutdown();
    });
}

#[test]
fn exif_orientation_is_counted_once() {
    run_mpv(30, |dll| {
        let dir = tempfile::tempdir().unwrap();
        // 200x100 pixels stored, "rotate 90 degrees clockwise to show": 100x200 on screen.
        let mut png = make_png(200, 100, [0x20, 0x80, 0xE0]);
        let exif = [
            b'M', b'M', 0, 42, 0, 0, 0, 8, 0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0,
            0,
        ];
        let after_ihdr = 8 + 25;
        png.splice(after_ihdr..after_ihdr, png_chunk(b"eXIf", &exif));
        let path = write_file(dir.path(), "portrait.png", &png);

        let f = start(&dll, |_| {});
        f.player.simulate_viewport(100.0, 100.0);
        let info = open_path_and_wait(&f, &path);
        assert_eq!(info.video_rotation, 90);
        wait_for(5, "the first frame", || {
            f.player.mpv_property("video-params/rotate").ok().as_deref() == Some("90")
        });
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(f.player.image_view().unwrap().scale, 0.5);
        f.player.toggle_image_actual_size(None).unwrap();
        f.player.pan_image(0.0, 500.0).unwrap();
        // 200 px tall in a 100 px viewport: 50 px each way, a quarter of the height.
        wait_mpv_f64(&f, "video-pan-y", 0.25);
        wait_mpv_f64(&f, "video-pan-x", 0.0);
        f.player.shutdown();
    });
}

#[test]
fn slideshow_advances_stops_wraps_passes_broken_and_stops_on_manual_open() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let p1 = write_file(dir.path(), "01.png", &make_png(16, 16, [0xFF, 0x00, 0x00]));
        let p2 = write_file(dir.path(), "02.png", &make_png(16, 16, [0x00, 0xFF, 0x00]));
        let p3 = write_file(dir.path(), "03.png", &make_png(16, 16, [0x00, 0x00, 0xFF]));
        let mut bad_bytes = make_png(16, 16, [0xAA, 0xBB, 0xCC]);
        bad_bytes.truncate(24);
        let broken = write_file(dir.path(), "broken.png", &bad_bytes);

        let f = start(&dll, |cfg| {
            cfg.settings.slideshow_interval_secs = 1;
        });

        // A single-entry playlist cannot start a slideshow.
        f.player.open_files([&p1]).unwrap();
        wait_for(20, "single image loaded", || {
            f.rec.loaded.lock().unwrap().len() == 1
        });
        assert!(!f.player.set_slideshow(true).unwrap());
        assert!(!f.player.state().slideshow);

        // 1) Three small pictures with 1 s interval advance through all three and stop at the end.
        f.player.open_files([&p1, &p2, &p3]).unwrap();
        wait_for(20, "01 loaded", || f.rec.loaded.lock().unwrap().len() == 2);
        assert!(f.player.set_slideshow(true).unwrap());
        assert!(f.player.state().slideshow);

        wait_for(15, "slideshow reaches 03 and stops", || {
            let loaded = f.rec.loaded.lock().unwrap();
            loaded.len() >= 4
                && Path::new(&loaded.last().unwrap().path) == p3
                && !f.player.state().slideshow
        });
        let loaded_names: Vec<String> = f
            .rec
            .loaded
            .lock()
            .unwrap()
            .iter()
            .skip(1)
            .map(|m| {
                Path::new(&m.path)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(loaded_names, vec!["01.png", "02.png", "03.png"]);
        assert!(!f.player.state().slideshow);

        // 2) With Repeat::Folder, the slideshow wraps back to 01.png and keeps running until manual open.
        f.player.set_repeat(Repeat::Folder).unwrap();
        let before = f.rec.loaded.lock().unwrap().len();
        f.player.open_files([&p1, &p2, &p3]).unwrap();
        wait_for(20, "01 loaded for wrap", || {
            f.rec.loaded.lock().unwrap().len() == before + 1
        });
        assert!(f.player.set_slideshow(true).unwrap());
        wait_for(15, "slideshow wraps to 01", || {
            let loaded = f.rec.loaded.lock().unwrap();
            loaded.len() >= before + 4 && Path::new(&loaded[before + 3].path) == p1
        });
        assert!(f.player.state().slideshow);

        // Opening another file by hand stops the slideshow.
        let before_manual = f.rec.loaded.lock().unwrap().len();
        f.player.open(&p2).unwrap();
        wait_for(20, "manual open loaded", || {
            f.rec.loaded.lock().unwrap().len() > before_manual
        });
        assert!(!f.player.state().slideshow);

        // 3) A broken picture in the middle is passed and the show reaches 03.png and stops.
        f.player.set_repeat(Repeat::Off).unwrap();
        f.rec.errors.lock().unwrap().clear();
        let before_broken = f.rec.loaded.lock().unwrap().len();
        f.player.open_files([&p1, &broken, &p3]).unwrap();
        wait_for(20, "01 loaded before broken", || {
            f.rec.loaded.lock().unwrap().len() == before_broken + 1
        });
        assert!(f.player.set_slideshow(true).unwrap());
        wait_for(15, "slideshow passes broken image and reaches 03", || {
            let loaded = f.rec.loaded.lock().unwrap();
            loaded.len() >= before_broken + 2
                && Path::new(&loaded.last().unwrap().path) == p3
                && !f.player.state().slideshow
        });
        assert!(
            !f.rec.errors.lock().unwrap().is_empty(),
            "broken image should report an error before being passed"
        );
        f.player.shutdown();
    });
}

#[test]
fn slideshow_plays_video_to_end_without_cutting_and_steps_once() {
    if !sample_or_skip("h264-1080p.mp4", true) {
        return;
    }
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let p1 = write_file(dir.path(), "01.png", &make_png(16, 16, [0xFF, 0x00, 0x00]));
        let vid = dir.path().join("02.mp4");
        std::fs::copy(crate::common::paths::sample("h264-1080p.mp4", true), &vid).unwrap();
        let p3 = write_file(dir.path(), "03.png", &make_png(16, 16, [0x00, 0x00, 0xFF]));

        let f = start(&dll, |cfg| {
            cfg.settings.slideshow_interval_secs = 1;
        });
        f.player.set_repeat(Repeat::Folder).unwrap();
        f.player.open_files([&p1, &vid, &p3]).unwrap();
        wait_for(20, "01 loaded", || f.rec.loaded.lock().unwrap().len() == 1);
        assert!(f.player.set_slideshow(true).unwrap());

        // Advances to the video after 1 s.
        wait_for(10, "video loaded", || {
            f.rec.loaded.lock().unwrap().len() == 2
        });
        let video_info = f.rec.loaded.lock().unwrap()[1].clone();
        assert_eq!(video_info.kind, MediaKind::Video);

        // Video must NOT be cut by the 1 s slideshow interval.
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 2);
        assert!(f.player.state().slideshow);

        // Jump near the end of the video: at EOF the slideshow steps once to 03.png and suppresses
        // EndReason::Eof so apps with Repeat::Folder do not double-step.
        f.player
            .seek_absolute_with(video_info.duration - 0.5, SeekPrecision::Exact)
            .unwrap();
        wait_for(15, "slideshow stepped to 03 after video EOF", || {
            f.rec.loaded.lock().unwrap().len() >= 3
        });
        assert_eq!(
            Path::new(&f.rec.loaded.lock().unwrap()[2].path),
            p3.as_path()
        );
        assert!(
            !f.rec.eof.lock().unwrap().contains(&EndReason::Eof),
            "slideshow step on video EOF must not emit EndReason::Eof: {:?}",
            f.rec.eof.lock().unwrap()
        );
        assert!(f.player.state().slideshow);
        f.player.shutdown();
    });
}

#[test]
fn a_video_opened_after_a_finished_animation_plays_at_once() {
    if !sample_or_skip("h264-1080p.mp4", true) {
        return;
    }
    run_mpv(30, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let gif = write_file(dir.path(), "once.gif", &make_gif(3, 10, None));
        let f = start(&dll, |_| {});
        open_path_and_wait(&f, &gif);
        wait_for(5, "the animation rests on its last frame", || {
            f.player.mpv_property("eof-reached").ok().as_deref() == Some("yes")
        });
        open_and_wait(&f, "h264-1080p.mp4");
        wait_for(5, "the video plays", || {
            let s = f.player.state();
            !s.paused && s.position > 0.3
        });
        f.player.shutdown();
    });
}

#[test]
fn an_empty_or_foreign_file_named_as_an_image_reports_an_error() {
    run_mpv(30, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let f = start(&dll, |_| {});
        for (name, bytes) in [
            ("empty.jpg", &b""[..]),
            ("empty.gif", &b""[..]),
            ("zeros.png", &[0u8; 4096][..]),
            ("text.webp", &b"this is not a picture\n"[..]),
        ] {
            let path = write_file(dir.path(), name, bytes);
            let before = f.rec.errors.lock().unwrap().len();
            let opened = f.player.open(&path);
            if opened.is_ok() {
                wait_for(5, name, || f.rec.errors.lock().unwrap().len() > before);
            }
        }
        f.player.shutdown();
    });
}

fn image_fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/image")
        .join(name)
}

#[test]
fn converted_svg_jxl_and_cur_open_with_original_identity_and_details() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let svg = write_file(
            dir.path(),
            "icon.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="16"><rect width="32" height="16" fill="red"/></svg>"#,
        );
        let still_jxl = dir.path().join("still.jxl");
        let anim_jxl = dir.path().join("animated.jxl");
        let cur = dir.path().join("pointer.cur");
        std::fs::copy(image_fixture("still.jxl"), &still_jxl).unwrap();
        std::fs::copy(image_fixture("animated.jxl"), &anim_jxl).unwrap();
        std::fs::copy(image_fixture("pointer.cur"), &cur).unwrap();
        let ico = write_file(dir.path(), "app.ico", &make_ico_two_sizes(16, 16, 64, 64));

        let f = start(&dll, |_| {});
        let cases = [
            (&svg, ImageFormat::Svg, false, "icon.svg"),
            (&still_jxl, ImageFormat::JpegXl, false, "still.jxl"),
            (&anim_jxl, ImageFormat::JpegXl, true, "animated.jxl"),
            (&cur, ImageFormat::Cur, false, "pointer.cur"),
            (&ico, ImageFormat::Ico, false, "app.ico"),
        ];
        for (path, expected_format, expected_animated, expected_name) in cases {
            let info = open_path_and_wait(&f, path);
            assert_eq!(info.kind, MediaKind::Image, "{expected_name}");
            assert_eq!(Path::new(&info.path), path.as_path(), "{expected_name}");
            assert_eq!(info.title.as_deref(), Some(expected_name));
            assert_eq!(
                f.player.state().path.as_deref().map(Path::new),
                Some(path.as_path()),
                "{expected_name}"
            );
            let playlist = f.player.playlist().expect("folder playlist");
            assert_eq!(
                playlist.items()[playlist.index()].as_path(),
                path.as_path(),
                "{expected_name}"
            );
            let details = info.image.as_ref().expect("image details");
            assert_eq!(details.format, Some(expected_format), "{expected_name}");
            assert!(details.converted, "{expected_name}");
            assert_eq!(details.animated, expected_animated, "{expected_name}");
        }
        f.player.shutdown();
    });
}

#[test]
fn truncated_jxl_reports_error_and_video_after_converted_image_keeps_own_path() {
    if !sample_or_skip("h264-1080p.mp4", true) {
        return;
    }
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let raw = std::fs::read(image_fixture("still.jxl")).unwrap();
        let broken = write_file(dir.path(), "broken.jxl", &raw[..raw.len().min(64)]);
        let svg = write_file(
            dir.path(),
            "box.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="blue"/></svg>"#,
        );

        let f = start(&dll, |_| {});
        f.player.open(&broken).unwrap();
        wait_for(20, "error reported for truncated jxl", || {
            !f.rec.errors.lock().unwrap().is_empty()
                && f.rec.eof.lock().unwrap().contains(&EndReason::Error)
        });

        // Open a valid converted SVG, then a video: the video must report its own path, not the SVG's.
        let img = open_path_and_wait(&f, &svg);
        assert!(img.image.as_ref().unwrap().converted);
        assert_eq!(Path::new(&img.path), svg.as_path());

        let video = open_and_wait(&f, "h264-1080p.mp4");
        assert_eq!(video.kind, MediaKind::Video);
        assert!(video.image.is_none());
        let expected_video = crate::common::paths::sample("h264-1080p.mp4", true);
        assert_eq!(Path::new(&video.path), expected_video.as_path());
        assert_eq!(
            f.player.state().path.as_deref().map(Path::new),
            Some(expected_video.as_path())
        );
        f.player.shutdown();
    });
}

const WIDE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="8"><rect width="64" height="8" fill="red"/></svg>"#;

/// Width in pixels of the picture mpv shows now (the video track in use).
fn shown_width(f: &Fixture) -> f64 {
    mpv_f64(f, "current-tracks/video/demux-w")
}

/// Names of the files the image cache holds, as `<folder>/<file>`.
fn cached_pictures(f: &Fixture) -> Vec<String> {
    let mut found = Vec::new();
    for folder in std::fs::read_dir(f.data.path().join("images"))
        .into_iter()
        .flatten()
        .flatten()
    {
        for file in std::fs::read_dir(folder.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            found.push(format!(
                "{}/{}",
                folder.file_name().to_string_lossy(),
                file.file_name().to_string_lossy()
            ));
        }
    }
    found
}

#[test]
fn a_zoomed_drawing_is_drawn_again_in_place_without_a_new_load() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let svg = write_file(dir.path(), "wide.svg", WIDE_SVG.as_bytes());
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let info = open_path_and_wait(&f, &svg);
        assert_eq!((info.video_width, info.video_height), (4096, 512));
        assert_eq!(shown_width(&f), 4096.0);

        // 8 times Fit covers 8000 screen pixels: the drawing is drawn again with 8192.
        f.player.zoom_image(8.0, None).unwrap();
        let view = f.player.image_view().unwrap();
        assert!(!view.fit && view.scale > 1.9);
        wait_mpv_f64(&f, "video-zoom", 3.0);
        let paused = f.player.state().paused;
        let tracks = f.rec.tracks_changed.lock().unwrap().len();
        wait_for(20, "the drawing is drawn again with 8192 pixels", || {
            shown_width(&f) == 8192.0
        });
        wait_mpv_f64(&f, "video-params/dw", 8192.0);

        // The picture stays where it was: same view, same zoom and pan in mpv, no load, no change
        // of tracks or state for the apps.
        assert_eq!(f.player.image_view(), Some(view));
        wait_mpv_f64(&f, "video-zoom", 3.0);
        wait_mpv_f64(&f, "video-pan-x", 0.0);
        wait_mpv_f64(&f, "video-pan-y", 0.0);
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 1);
        assert!(f.rec.eof.lock().unwrap().is_empty());
        assert_eq!(f.rec.tracks_changed.lock().unwrap().len(), tracks);
        assert_eq!(f.player.state().paused, paused);
        assert_eq!(
            f.player.state().path.as_deref().map(Path::new),
            Some(svg.as_path())
        );
        assert_eq!(f.rec.loaded.lock().unwrap()[0].tracks, info.tracks);
        // The rendering replaced is removed right after the new one is selected.
        wait_for(5, "mpv holds the picture and one rendering", || {
            mpv_f64(&f, "track-list/count") == 2.0
        });
        assert!(f.player.statistics().unwrap().is_some());
        assert!(
            cached_pictures(&f)
                .iter()
                .any(|p| p.ends_with("picture-1-8192.png"))
        );

        // Further in: drawn again with 16384, and the 8192 one is gone from mpv.
        f.player.zoom_image(2.0, None).unwrap();
        let view = f.player.image_view().unwrap();
        wait_for(30, "the drawing is drawn again with 16384 pixels", || {
            shown_width(&f) == 16384.0
        });
        assert_eq!(f.player.image_view(), Some(view));
        // The rendering replaced is removed right after the new one is selected.
        wait_for(5, "mpv holds the picture and one rendering", || {
            mpv_f64(&f, "track-list/count") == 2.0
        });
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 1);
        assert_eq!(f.rec.tracks_changed.lock().unwrap().len(), tracks);

        // Zooming out never goes back to a smaller picture.
        f.player.reset_image_view().unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(shown_width(&f), 16384.0);
        f.player.shutdown();
    });
}

/// A drawing with many pixels to draw: 8192 x 2048 once zoomed.
const TALL_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="16"><rect width="64" height="16" fill="red"/></svg>"#;

#[test]
fn a_file_opened_right_after_a_zoom_gets_no_late_swap() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let svg = write_file(dir.path(), "a.svg", TALL_SVG.as_bytes());
        let other = write_file(dir.path(), "b.png", &make_png(16, 16, [0x10, 0x90, 0x30]));
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_path_and_wait(&f, &svg);
        f.player.zoom_image(8.0, None).unwrap();
        // The view has settled and the drawing is on its way (or done) when the other file opens.
        std::thread::sleep(Duration::from_millis(260));
        let info = open_path_and_wait(&f, &other);
        assert_eq!((info.video_width, info.video_height), (16, 16));
        let loaded = f.rec.loaded.lock().unwrap().len();
        // The drawing ends (its file is in the cache), and a late swap would show soon after.
        wait_for(60, "the drawing is made", || {
            cached_pictures(&f)
                .iter()
                .any(|p| p.ends_with("picture-1-8192.png"))
        });
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(400) {
            assert_eq!(shown_width(&f), 16.0, "a late swap reached another file");
            assert_eq!(mpv_f64(&f, "track-list/count"), 1.0);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(f.rec.loaded.lock().unwrap().len(), loaded);
        assert_eq!(f.player.image_view().map(|v| v.fit), Some(true));
        f.player.shutdown();
    });
}

#[test]
fn the_slideshow_has_the_next_drawing_in_the_cache_before_its_turn() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let first = write_file(dir.path(), "1.svg", WIDE_SVG.as_bytes());
        let second = write_file(
            dir.path(),
            "2.svg",
            WIDE_SVG.replace("red", "blue").as_bytes(),
        );
        let f = start(&dll, |cfg| cfg.settings.slideshow_interval_secs = 1);
        f.player.open_files([&first, &second]).unwrap();
        wait_for(20, "first drawing loaded", || {
            f.rec.loaded.lock().unwrap().len() == 1
        });
        assert_eq!(cached_pictures(&f).len(), 1);
        assert!(f.player.set_slideshow(true).unwrap());

        wait_for(10, "the second drawing is converted", || {
            cached_pictures(&f).len() == 2
        });
        assert_eq!(
            f.rec.loaded.lock().unwrap().len(),
            1,
            "the second drawing was not shown yet"
        );
        wait_for(15, "the slideshow shows the second drawing", || {
            let loaded = f.rec.loaded.lock().unwrap();
            loaded.len() == 2 && Path::new(&loaded[1].path) == second
        });
        assert_eq!(cached_pictures(&f).len(), 2);
        assert!(f.player.state().slideshow);
        f.player.shutdown();
    });
}

#[test]
fn a_camera_file_shown_through_its_preview_is_developed_in_place_without_a_new_load() {
    // Needs a folder of camera files (LANTERNA_RAW_SAMPLES) with one whose embedded picture is
    // much smaller than its sensor.
    let source = std::env::var_os("LANTERNA_RAW_SAMPLES")
        .map(|dir| PathBuf::from(dir).join("PANA2370_1x1.RW2"))
        .filter(|path| path.is_file());
    let Some(source) = source else {
        eprintln!("SKIPPED: LANTERNA_RAW_SAMPLES has no PANA2370_1x1.RW2");
        return;
    };
    run_mpv(240, move |dll| {
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let info = open_path_and_wait(&f, &source);
        assert_eq!(info.kind, MediaKind::Image);
        let details = info.image.as_ref().expect("image details");
        assert_eq!(details.format, Some(ImageFormat::Raw));
        assert!(details.converted);
        assert_eq!(Path::new(&info.path), source.as_path());

        // The size is the sensor's from the first frame, the picture mpv shows is the preview.
        wait_for(20, "the preview on screen", || shown_width(&f) > 0.0);
        assert!(shown_width(&f) < f64::from(info.video_width));
        f.player.zoom_image(4.0, None).unwrap();
        let view = f.player.image_view().unwrap();
        assert!(!view.fit);
        let paused = f.player.state().paused;
        let tracks = f.rec.tracks_changed.lock().unwrap().len();

        wait_for(
            200,
            "the development takes the place of the preview",
            || shown_width(&f) == f64::from(info.video_width),
        );
        assert_eq!(f.player.image_view(), Some(view));
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 1);
        assert!(f.rec.eof.lock().unwrap().is_empty());
        assert_eq!(f.rec.tracks_changed.lock().unwrap().len(), tracks);
        assert_eq!(f.player.state().paused, paused);
        assert_eq!(
            f.player.state().path.as_deref().map(Path::new),
            Some(source.as_path())
        );
        assert_eq!(f.rec.loaded.lock().unwrap()[0].tracks, info.tracks);
        // The rendering replaced is removed right after the new one is selected.
        wait_for(5, "mpv holds the picture and one rendering", || {
            mpv_f64(&f, "track-list/count") == 2.0
        });
        let cached = cached_pictures(&f);
        assert!(
            cached.iter().any(|p| p.ends_with("-full.png")),
            "{cached:?}"
        );
        assert!(cached.iter().any(|p| p.contains("-preview-")), "{cached:?}");

        // Opened again, the development is shown at once, with nothing to follow.
        let again = open_path_and_wait(&f, &source);
        wait_for(20, "the development on screen", || {
            shown_width(&f) == f64::from(again.video_width)
        });
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(mpv_f64(&f, "track-list/count"), 1.0);
        f.player.shutdown();
    });
}

/// A TIFF payload with Make, Model, orientation 6 and ISO 200.
fn exif_with_orientation_6() -> Vec<u8> {
    fn entry(out: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: [u8; 4]) {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&value);
    }
    let mut t = b"II\x2A\0\x08\0\0\0".to_vec();
    // IFD0 at 8: four entries end at 62, the EXIF IFD (one entry) at 62 ends at 80.
    t.extend_from_slice(&4u16.to_le_bytes());
    entry(&mut t, 0x010F, 2, 6, 80u32.to_le_bytes());
    entry(&mut t, 0x0110, 2, 13, 86u32.to_le_bytes());
    entry(&mut t, 0x0112, 3, 1, [6, 0, 0, 0]);
    entry(&mut t, 0x8769, 4, 1, 62u32.to_le_bytes());
    t.extend_from_slice(&0u32.to_le_bytes());
    t.extend_from_slice(&1u16.to_le_bytes());
    entry(&mut t, 0x8827, 3, 1, [200, 0, 0, 0]);
    t.extend_from_slice(&0u32.to_le_bytes());
    t.extend_from_slice(b"Canon\0Canon EOS R5\0");
    t
}

fn info_text(rows: &[lanterna_core::InfoRow], field: lanterna_core::InfoField) -> Option<&str> {
    rows.iter()
        .find(|r| r.field == field)
        .and_then(|r| match &r.value {
            lanterna_core::InfoValue::Text(text) => Some(text.as_str()),
            lanterna_core::InfoValue::Present => None,
        })
}

#[test]
fn image_info_reads_the_original_file_and_uses_the_shown_orientation() {
    use lanterna_core::InfoField;
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        // A 24 x 16 JPEG whose EXIF turns it upright to 16 x 24.
        let mut plain = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut plain)
            .encode(
                &[120u8; 24 * 16 * 3],
                24,
                16,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        let exif = exif_with_orientation_6();
        let mut jpeg = plain[..2].to_vec();
        jpeg.extend_from_slice(&[0xFF, 0xE1]);
        jpeg.extend_from_slice(&((exif.len() + 8) as u16).to_be_bytes());
        jpeg.extend_from_slice(b"Exif\0\0");
        jpeg.extend_from_slice(&exif);
        jpeg.extend_from_slice(&plain[2..]);
        let photo = write_file(dir.path(), "photo.jpg", &jpeg);
        let svg = write_file(
            dir.path(),
            "icon.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="16"><rect width="32" height="16" fill="red"/></svg>"#,
        );

        let f = start(&dll, |_| {});
        assert_eq!(f.player.image_info().unwrap(), None);

        open_path_and_wait(&f, &photo);
        let rows = f
            .player
            .image_info()
            .unwrap()
            .expect("rows for a loaded picture");
        assert_eq!(info_text(&rows, InfoField::FileName), Some("photo.jpg"));
        assert_eq!(info_text(&rows, InfoField::Format), Some("JPEG"));
        assert_eq!(info_text(&rows, InfoField::Size), Some("16 \u{d7} 24"));
        assert!(info_text(&rows, InfoField::FileSize).is_some_and(|t| t.ends_with(" B")));
        assert_eq!(info_text(&rows, InfoField::Camera), Some("Canon EOS R5"));
        assert_eq!(info_text(&rows, InfoField::Exposure), Some("ISO 200"));
        assert_eq!(info_text(&rows, InfoField::Taken), None);

        // A converted picture: the rows are those of the SVG, not of the PNG mpv shows.
        open_path_and_wait(&f, &svg);
        let rows = f
            .player
            .image_info()
            .unwrap()
            .expect("rows for a converted picture");
        assert_eq!(info_text(&rows, InfoField::FileName), Some("icon.svg"));
        assert_eq!(info_text(&rows, InfoField::Format), Some("SVG"));
        // The pixels are those of our rendering: a drawing has none.
        assert_eq!(info_text(&rows, InfoField::Size), None);
        assert_eq!(info_text(&rows, InfoField::Camera), None);
        f.player.shutdown();
    });
}

#[test]
fn a_broken_icon_reports_an_error_like_any_converted_format_and_the_player_stays_usable() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let good = make_ico_two_sizes(16, 16, 32, 32);
        let broken = write_file(dir.path(), "broken.ico", &good[..40]);
        let fine = write_file(dir.path(), "fine.bmp", &make_bmp(20, 20, [1, 2, 3]));
        let f = start(&dll, |_| {});
        f.player.open(&broken).unwrap();
        wait_for(20, "the error", || !f.rec.errors.lock().unwrap().is_empty());
        let info = open_path_and_wait(&f, &fine);
        assert_eq!(info.kind, MediaKind::Image);
        f.player.shutdown();
    });
}
