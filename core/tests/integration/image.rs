//! Integration tests for still and animated images against the real libmpv.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::common::mpv::run_mpv;
use crate::common::paths::sample_or_skip;
use crate::support::*;
use lanterna_core::library::recent_tracker::RecentTracker;
use lanterna_core::{CoreError, EndReason, ImageFormat, MediaInfo, MediaKind, ResumeStore};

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

fn png_chunk(ctype: &[u8; 4], data: &[u8]) -> Vec<u8> {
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
fn make_png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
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
fn make_bmp(w: u32, h: u32, bgr: [u8; 3]) -> Vec<u8> {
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
fn make_ico_two_sizes(w1: u8, h1: u8, w2: u8, h2: u8) -> Vec<u8> {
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
fn make_gif(frames: usize, delay_cs: u16, netscape_loop: Option<u16>) -> Vec<u8> {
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
        assert_eq!(info.image.as_ref().unwrap().format, Some(ImageFormat::Ico));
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
