//! The turn of a JPEG photo saved in its file, against the real libmpv: the view turns at once and
//! never reloads, the file says the turn a moment later (at once when it is left or the player
//! ends), and the file opened again shows the same picture with no turn of the view.
//!
//! The photos are written into a temporary folder; nothing here touches a file of the repository
//! or of the sample folders.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::common::mpv::run_mpv;
use crate::support::*;
use crate::ultra_hdr::{Announce, Numbers, Photo, build};
use lanterna_core::{HdrScreen, ImageFormat, MediaInfo, MediaKind};

const CLIP: &[u8] = include_bytes!("../fixtures/image/motion-clip.mov");
const SCREEN: HdrScreen = HdrScreen {
    white_nits: 100.0,
    peak_nits: 400.0,
};

fn jpeg_pixels(width: u32, height: u32) -> Vec<u8> {
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            data.extend_from_slice(&[(x * 255 / width) as u8, (y * 255 / height) as u8, 90]);
        }
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95)
        .encode(&data, width, height, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

/// An EXIF segment with only the orientation, in the byte order asked for.
fn exif_segment(big: bool, orientation: u8) -> Vec<u8> {
    let short = |v: u16| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let long = |v: u32| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let mut tiff = if big {
        b"MM\0\x2A".to_vec()
    } else {
        b"II\x2A\0".to_vec()
    };
    tiff.extend_from_slice(&long(8));
    tiff.extend_from_slice(&short(1));
    tiff.extend_from_slice(&short(0x0112));
    tiff.extend_from_slice(&short(3));
    tiff.extend_from_slice(&long(1));
    tiff.extend_from_slice(&short(u16::from(orientation)));
    tiff.extend_from_slice(&[0, 0]);
    tiff.extend_from_slice(&long(0));
    let payload = [b"Exif\0\0".as_slice(), &tiff].concat();
    let mut segment = vec![0xFF, 0xE1];
    segment.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    segment.extend_from_slice(&payload);
    segment
}

/// A gradient photo, with an EXIF block that says `orientation` or with none.
fn plain_jpeg(orientation: Option<u8>) -> Vec<u8> {
    let data = jpeg_pixels(64, 40);
    match orientation {
        Some(o) => [&data[..2], &exif_segment(true, o), &data[2..]].concat(),
        None => data,
    }
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn photo_with_map(dir: &Path, name: &str, tweak: impl FnOnce(&mut Photo)) -> PathBuf {
    let mut photo = Photo::flat(
        188,
        255,
        Numbers::Xmp {
            min: 0.0,
            max: 2.0,
            capacity_min: 0.0,
            capacity_max: 2.0,
        },
    );
    photo.base = Box::new(|x, y| [(x * 4) as u8, (y * 5) as u8, 100]);
    photo.announce = Announce::Mpf;
    tweak(&mut photo);
    write(dir, name, &build(&photo))
}

fn open_wait(f: &Fixture, path: &Path) -> MediaInfo {
    let before = f.rec.loaded.lock().unwrap().len();
    f.player.open(path).unwrap();
    wait_for(20, "file loaded", || {
        f.rec.loaded.lock().unwrap().len() > before
    });
    f.rec.loaded.lock().unwrap().last().unwrap().clone()
}

fn prop(f: &Fixture, name: &str) -> String {
    f.player.mpv_property(name).unwrap_or_default()
}

/// The orientation the file says, 0 while it cannot be read: Windows holds the name for a moment when
/// a copy takes the place of the original.
fn on_disk(path: &Path) -> u8 {
    lanterna_core::image::sniff(path).map_or(0, |s| s.orientation)
}

fn notices(f: &Fixture) -> Vec<bool> {
    f.rec.rotation_saved.lock().unwrap().clone()
}

fn read_png(path: &Path) -> (u32, u32, Vec<u8>) {
    let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
        .read_info()
        .unwrap();
    let info = reader.info().clone();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut data).unwrap();
    (info.width, info.height, data)
}

fn shot(f: &Fixture, dir: &Path, name: &str) -> (u32, u32, Vec<u8>) {
    let path = dir.join(name);
    f.player.screenshot(&path).unwrap();
    read_png(&path)
}

#[test]
fn rotation_is_saved_a_moment_after_the_turn_and_the_view_never_reloads() {
    run_mpv(90, |dll| {
        for (what, orientation) in [("a tag in place", Some(1)), ("no exif, a copy", None)] {
            let dir = tempfile::tempdir().unwrap();
            let bytes = plain_jpeg(orientation);
            let path = write(dir.path(), "a.jpg", &bytes);
            let f = start(&dll, |_| {});
            f.player.simulate_viewport(1000.0, 800.0);
            let info = open_wait(&f, &path);
            assert_eq!(info.kind, MediaKind::Image);
            assert_eq!(on_disk(&path), 1);
            let (loads, tracks) = (
                f.rec.loaded.lock().unwrap().len(),
                prop(&f, "track-list/count"),
            );

            let turned = Instant::now();
            f.player.set_rotation(90).unwrap();
            wait_for(20, "the view turned", || {
                prop(&f, "video-params/rotate") == "90"
            });
            let view = (f.player.image_view(), prop(&f, "video-params/rotate"));
            std::thread::sleep(Duration::from_millis(300));
            let early = on_disk(&path);
            // On a busy machine this moment can come after the delay: then there is nothing to see.
            assert!(
                early == 1 || turned.elapsed() >= Duration::from_millis(600),
                "{what}: not written before the delay"
            );
            wait_for(20, "the turn written", || on_disk(&path) == 6);
            let took = turned.elapsed();
            eprintln!("{what}: written {took:?} after the turn");
            assert!(took >= Duration::from_millis(600), "{what}: {took:?}");
            wait_for(20, "the listener told", || notices(&f) == [true]);

            // Nothing moved on screen: the picture mpv holds is the one it loaded.
            assert_eq!(f.rec.loaded.lock().unwrap().len(), loads, "{what}");
            assert_eq!(prop(&f, "track-list/count"), tracks);
            assert_eq!(
                (f.player.image_view(), prop(&f, "video-params/rotate")),
                view
            );
            assert_eq!(prop(&f, "video-rotate"), "90");
            assert!(f.rec.errors.lock().unwrap().is_empty());
            assert_eq!(
                lanterna_core::image::sniff(&path).unwrap().format,
                ImageFormat::Jpeg
            );
            let after = std::fs::read(&path).unwrap();
            assert!(image::load_from_memory(&after).is_ok(), "{what}");
            only_the_file(dir.path());
            f.player.shutdown();
        }
    });
}

fn only_the_file(dir: &Path) {
    let names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names.len(), 1, "a copy was left behind: {names:?}");
}

#[test]
fn rotation_back_to_the_start_writes_nothing_and_only_the_net_turn_is_written() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "a.jpg", &plain_jpeg(Some(1)));
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        f.player.set_rotation(90).unwrap();
        f.player.set_rotation(180).unwrap();
        f.player.set_rotation(0).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(on_disk(&path), 1);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            before
        );
        assert!(notices(&f).is_empty());

        // Three quick turns are one write of the net one.
        for degrees in [90, 180, 270] {
            f.player.set_rotation(degrees).unwrap();
        }
        wait_for(20, "the net turn written", || on_disk(&path) == 8);
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(notices(&f), [true], "one write");
        f.player.shutdown();
    });
}

#[test]
fn rotation_is_saved_at_once_when_the_file_is_left_and_the_next_picture_is_not_delayed() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let a = write(dir.path(), "a.jpg", &plain_jpeg(None));
        let b = write(dir.path(), "b.jpg", &plain_jpeg(Some(1)));
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &a);
        f.player.set_rotation(270).unwrap();
        let left = Instant::now();
        let loads = f.rec.loaded.lock().unwrap().len();
        assert!(f.player.next_in_folder().unwrap());
        wait_for(20, "the next picture", || {
            f.rec.loaded.lock().unwrap().len() > loads
        });
        let shown = left.elapsed();
        wait_for(20, "the turn written", || on_disk(&a) == 8);
        let written = left.elapsed();
        eprintln!("next picture after {shown:?}, turn written after {written:?}");
        assert!(written < Duration::from_millis(600), "{written:?}: at once");
        wait_for(20, "told", || notices(&f) == [true]);
        assert_eq!(on_disk(&b), 1);

        // Back to it: shown turned, and the view is not turned on top of that.
        assert!(f.player.previous_in_folder().unwrap());
        wait_for(20, "back", || {
            f.rec.loaded.lock().unwrap().len() > loads + 1
        });
        let info = f.rec.loaded.lock().unwrap().last().unwrap().clone();
        assert_eq!(info.video_rotation, 270);
        wait_for(20, "the turned picture", || {
            prop(&f, "video-params/rotate") == "270"
        });
        assert_eq!(prop(&f, "video-rotate"), "0");
        assert_eq!(f.player.file_preferences().rotation, None);
        f.player.shutdown();
    });
}

#[test]
fn rotation_is_saved_at_once_when_a_3d_model_takes_the_place_of_the_photo() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let photo = write(dir.path(), "a.jpg", &plain_jpeg(None));
        let model = write(dir.path(), "b.obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n");
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &photo);
        f.player.set_rotation(270).unwrap();
        let left = Instant::now();
        assert_eq!(open_wait(&f, &model).kind, MediaKind::Model);
        wait_for(20, "the turn written", || on_disk(&photo) == 8);
        let written = left.elapsed();
        assert!(written < Duration::from_millis(600), "{written:?}: at once");
        wait_for(20, "told", || notices(&f) == [true]);
        f.player.shutdown();
    });
}

#[test]
fn rotation_is_saved_when_the_player_ends() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "a.jpg", &plain_jpeg(None));
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        f.player.set_rotation(180).unwrap();
        assert_eq!(on_disk(&path), 1, "not yet");
        f.player.shutdown();
        assert_eq!(on_disk(&path), 3, "written before shutdown returned");
        only_the_file(dir.path());
    });
}

#[test]
fn rotation_saved_picture_is_the_one_the_view_showed_for_every_orientation() {
    run_mpv(240, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        for start_orientation in 1..=8u8 {
            for degrees in [90, 180, 270] {
                let path = write(dir.path(), "a.jpg", &plain_jpeg(Some(start_orientation)));
                open_wait(&f, &path);
                wait_for(20, "the first frame", || {
                    !prop(&f, "video-params/rotate").is_empty()
                });
                let upright = prop(&f, "video-params/rotate");
                let unturned = shot(&f, dir.path(), "unturned.png");
                // Counted before the turn: on a busy machine the save ends during the screenshot.
                let saved = notices(&f).len() + 1;
                f.player.set_rotation(degrees).unwrap();
                wait_for(20, "turned", || prop(&f, "video-params/rotate") != upright);
                std::thread::sleep(Duration::from_millis(150));
                let live = shot(&f, dir.path(), "live.png");
                assert_ne!(live, unturned, "the turn is on the picture");
                wait_for(30, "written", || notices(&f).len() == saved);
                assert_eq!(notices(&f).last(), Some(&true));
                let expected = on_disk(&path);
                // The same file again: turned in the file, not in the view.
                open_wait(&f, &path);
                assert_eq!(prop(&f, "video-rotate"), "0");
                let reopened = shot(&f, dir.path(), "reopened.png");
                assert_eq!(
                    (live.0, live.1),
                    (reopened.0, reopened.1),
                    "orientation {start_orientation} turned {degrees} (now {expected})"
                );
                assert_eq!(
                    live.2, reopened.2,
                    "orientation {start_orientation} turned {degrees} (now {expected})"
                );
            }
        }
        f.player.shutdown();
    });
}

#[test]
fn rotation_hdr_rendering_made_after_the_save_is_the_same_picture() {
    run_mpv(120, |dll| {
        for (what, orientation) in [("a tag in place", 6u8), ("no exif, bytes inserted", 1)] {
            let dir = tempfile::tempdir().unwrap();
            let path = photo_with_map(dir.path(), "a.jpg", |p| p.orientation = orientation);
            let f = start(&dll, |_| {});
            f.player.simulate_viewport(1000.0, 800.0);
            let info = open_wait(&f, &path);
            assert!(info.image.as_ref().unwrap().hdr);
            f.player.set_rotation(90).unwrap();
            let total = (lanterna_core::image::rotation(orientation) + 90) % 360;
            wait_for(20, "turned", || {
                prop(&f, "video-params/rotate") == total.to_string()
            });
            let (rotate, view) = (prop(&f, "video-params/rotate"), f.player.image_view());
            let before = shot(&f, dir.path(), "before.png");
            wait_for(20, "written", || {
                ![0, orientation].contains(&on_disk(&path))
            });
            wait_for(20, "told", || notices(&f) == [true]);

            // The gain map is where the file has it now, and the orientation of the render is the
            // one the picture was loaded with.
            f.player.set_hdr_screen(Some(SCREEN)).unwrap();
            wait_for(30, "the HDR rendering", || {
                prop(&f, "video-params/gamma") == "pq"
            });
            assert_eq!(prop(&f, "video-params/rotate"), rotate, "{what}");
            assert_eq!(f.player.image_view(), view, "{what}");
            let after = shot(&f, dir.path(), "after.png");
            assert_eq!((before.0, before.1), (after.0, after.1), "{what}");
            assert!(f.rec.errors.lock().unwrap().is_empty());
            f.player.shutdown();
        }
    });
}

#[test]
fn rotation_hdr_rendering_of_the_reopened_file_is_not_the_one_of_the_old_orientation() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = photo_with_map(dir.path(), "a.jpg", |p| p.orientation = 6);
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        f.player.set_hdr_screen(Some(SCREEN)).unwrap();
        wait_for(30, "the HDR rendering", || {
            prop(&f, "video-params/gamma") == "pq"
        });
        let upright = prop(&f, "video-params/rotate");
        f.player.set_rotation(90).unwrap();
        wait_for(20, "written", || on_disk(&path) == 3);
        // The same file again: the rendering is made for the file as it is now.
        open_wait(&f, &path);
        wait_for(30, "the HDR rendering again", || {
            prop(&f, "video-params/gamma") == "pq"
        });
        assert_eq!(prop(&f, "video-rotate"), "0");
        assert_eq!(prop(&f, "video-params/rotate"), "180");
        assert_ne!(upright, "180");
        f.player.shutdown();
    });
}

#[test]
fn rotation_motion_clip_plays_from_the_file_after_the_save_and_a_turn_during_it_is_saved() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = photo_with_map(dir.path(), "a.jpg", |p| {
            p.trailer = CLIP.to_vec();
            p.primary_attributes = format!(
                "GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"{}\"",
                CLIP.len()
            );
        });
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let info = open_wait(&f, &path);
        assert!(info.image.as_ref().unwrap().motion);
        f.player.set_rotation(90).unwrap();
        wait_for(20, "written", || on_disk(&path) == 6);
        wait_for(20, "told", || notices(&f) == [true]);
        // The clip is found where the file has it now (36 bytes later).
        assert!(f.player.play_motion().unwrap());
        wait_for(20, "the clip on screen", || f.player.state().motion);
        // A turn during the clip is saved the same way.
        f.player.set_rotation(180).unwrap();
        wait_for(20, "written", || on_disk(&path) == 3);
        wait_for(15, "the clip to end", || !f.player.state().motion);
        assert!(f.player.play_motion().unwrap());
        wait_for(15, "the clip to end", || !f.player.state().motion);
        assert!(f.rec.errors.lock().unwrap().is_empty());
        assert_eq!(notices(&f), [true, true]);
        f.player.shutdown();
    });
}

#[test]
fn rotation_read_only_file_is_told_and_the_view_stays_turned() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let bytes = plain_jpeg(Some(1));
        let path = write(dir.path(), "a.jpg", &bytes);
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        f.player.set_rotation(90).unwrap();
        wait_for(20, "told", || notices(&f) == [false]);
        assert_eq!(prop(&f, "video-rotate"), "90");
        assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        // Not tried again by itself.
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(notices(&f), [false]);
        f.player.shutdown();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&path, permissions).unwrap();
    });
}

#[test]
fn rotation_file_changed_by_someone_else_is_not_written_over() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "a.jpg", &plain_jpeg(Some(1)));
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        // Someone saves the file again (same bytes, written later).
        std::thread::sleep(Duration::from_millis(50));
        let theirs = [plain_jpeg(Some(1)), b"trailer".to_vec()].concat();
        std::fs::write(&path, &theirs).unwrap();
        f.player.set_rotation(90).unwrap();
        wait_for(20, "told", || notices(&f) == [false]);
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
        f.player.shutdown();
    });
}

#[test]
fn rotation_of_other_formats_turns_the_view_only() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 30, 20);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let pixels: Vec<u8> = (0..30 * 20 * 3).map(|i| (i % 251) as u8).collect();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        f.player.set_rotation(90).unwrap();
        wait_for(20, "turned", || prop(&f, "video-rotate") == "90");
        std::thread::sleep(Duration::from_millis(1500));
        assert!(notices(&f).is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        f.player.shutdown();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    });
}

#[test]
fn rotation_a_turn_while_a_save_runs_is_saved_after_it() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        // A big file makes the save last: the second turn comes while it writes.
        let mut big = plain_jpeg(None);
        let at = big.len() - 2;
        big.splice(at..at, std::iter::repeat_n(0x55u8, 40 * 1024 * 1024));
        let path = write(dir.path(), "a.jpg", &big);
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        f.player.set_rotation(90).unwrap();
        wait_for(20, "the first save began", || {
            std::fs::read_dir(dir.path()).unwrap().count() > 1 || on_disk(&path) == 6
        });
        f.player.set_rotation(180).unwrap();
        wait_for(20, "the last turn written", || on_disk(&path) == 3);
        wait_for(20, "told", || notices(&f).len() == 2);
        assert_eq!(notices(&f), [true, true]);
        f.player.shutdown();
        only_the_file(dir.path());
    });
}
