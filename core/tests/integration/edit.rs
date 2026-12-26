//! The photo editor's session on the real libmpv: what it puts into mpv and takes out again, what
//! ends it, what it saves. What the preview looks like is in `tests/edit_preview.rs`, which needs a
//! graphics card.
//!
//! The photos are written into a temporary folder; nothing here touches a file of the repository
//! or of the sample folders.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::common::mpv::run_mpv;
use crate::common::paths::sample_or_skip;
use crate::support::*;
use crate::ultra_hdr::{Announce, Numbers, Photo, build};
use lanterna_core::image::edit::{Adjustments, Crop};
use lanterna_core::image::save::{EditError, Refusal};
use lanterna_core::media::log_video::{LogColors, LogProfile};
use lanterna_core::{EditEnd, EditSave, HdrScreen, ProjectionOverride, StereoLayout};

const W: u32 = 64;
const H: u32 = 40;

fn colour(x: u32, y: u32) -> [u8; 3] {
    [(x * 3) as u8, (y * 5) as u8, 90]
}

fn write_png(path: &Path) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut encoder = png::Encoder::new(file, W, H);
    encoder.set_color(png::ColorType::Rgb);
    let data: Vec<u8> = (0..H)
        .flat_map(|y| (0..W).flat_map(move |x| colour(x, y)))
        .collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&data).unwrap();
}

fn write_jpeg(path: &Path) {
    let picture = image::RgbImage::from_fn(W, H, |x, y| image::Rgb(colour(x, y)));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95)
        .encode_image(&picture)
        .unwrap();
    std::fs::write(path, out).unwrap();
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

fn open_wait(f: &Fixture, path: &Path) {
    let before = f.rec.loaded.lock().unwrap().len();
    f.player.open(path).unwrap();
    wait_for(20, "file loaded", || {
        f.rec.loaded.lock().unwrap().len() > before
    });
    wait_for(20, "the first picture", || {
        !prop(f, "video-params/w").is_empty()
    });
}

fn prop(f: &Fixture, name: &str) -> String {
    f.player.mpv_property(name).unwrap_or_default()
}

/// Everything a session touches.
fn touched(f: &Fixture) -> Vec<(&'static str, String)> {
    [
        "glsl-shaders",
        "glsl-shader-opts",
        "gamut-mapping-mode",
        "sigmoid-slope",
        "video-rotate",
        "keepaspect",
        "video-zoom",
        "video-pan-x",
        "video-pan-y",
        "video-params/dw",
        "video-params/dh",
        "vid",
    ]
    .map(|name| (name, prop(f, name)))
    .to_vec()
}

fn exposed(exposure: f32) -> Adjustments {
    Adjustments {
        exposure,
        ..Adjustments::default()
    }
}

fn begin(f: &Fixture) -> lanterna_core::EditStart {
    let ready = f.rec.edit_ready.lock().unwrap().len();
    let start = f.player.edit_begin().unwrap();
    wait_for(20, "the picture read", || {
        f.rec.edit_ready.lock().unwrap().len() > ready
    });
    assert_eq!(f.rec.edit_ready.lock().unwrap().last(), Some(&true));
    start
}

fn save(f: &Fixture, to: EditSave) -> lanterna_core::image::save::Saved {
    let before = f.rec.edit_saved.lock().unwrap().len();
    f.player.edit_save(to).unwrap();
    wait_for(20, "the save", || {
        f.rec.edit_saved.lock().unwrap().len() > before
    });
    match f.rec.edit_saved.lock().unwrap().last().unwrap() {
        Ok(saved) => saved.clone(),
        Err(e) => panic!("{e}"),
    }
}

/// The folder of the sessions' files.
fn session_files(f: &Fixture) -> PathBuf {
    f.data.path().join("edit")
}

fn no_session_files(f: &Fixture) -> bool {
    std::fs::read_dir(session_files(f)).map_or(true, |d| d.count() == 0)
}

#[test]
fn edit_leaves_everything_as_it_was() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let (png, jpg) = (dir.path().join("a.png"), dir.path().join("b.jpg"));
        for (path, turned) in [(&png, 0), (&png, 90), (&jpg, 0), (&jpg, 180)] {
            // New ones: a turn of the case before is in the JPEG.
            write_png(&png);
            write_jpeg(&jpg);
            let f = start(&dll, |_| {});
            f.player.simulate_viewport(1000.0, 800.0);
            // An entry and an option of someone else stay where they are.
            f.player
                .set_mpv_property("glsl-shader-opts", "other/x=1")
                .unwrap();
            open_wait(&f, path);
            f.player.set_rotation(turned).unwrap();
            f.player.zoom_image(31.0, Some((200.0, 300.0))).unwrap();
            f.player.pan_image(40.0, -25.0).unwrap();
            wait_for(10, "the view in mpv", || {
                prop(&f, "video-zoom") != "0.000000"
                    && prop(&f, "video-pan-x") != "0.000000"
                    && prop(&f, "video-params/rotate") == turned.to_string()
            });
            let (before, view) = (touched(&f), f.player.image_view());

            let start = begin(&f);
            wait_for(10, "the hooks", || {
                prop(&f, "glsl-shaders").contains("geometry.glsl")
                    && prop(&f, "glsl-shaders").contains("colour-")
            });
            assert_eq!(prop(&f, "gamut-mapping-mode"), "clip");
            assert!(prop(&f, "glsl-shader-opts").starts_with("other/x=1,edit_"));
            assert_eq!(f.player.image_view(), view, "opening moves nothing");
            assert!(
                f.player.edit_pass(640, 400).is_none(),
                "mpv draws the changes itself: no pass for a host"
            );
            f.player
                .edit_set(Adjustments {
                    exposure: 0.5,
                    turns: (start.adjustments.turns + 1) % 4,
                    mirror: true,
                    straighten: 3.0,
                    crop: Crop {
                        x: 0.1,
                        y: 0.1,
                        width: 0.5,
                        height: 0.4,
                    },
                    ..Adjustments::default()
                })
                .unwrap();
            f.player.edit_commit().unwrap();
            wait_for(10, "the shape in mpv", || {
                prop(&f, "keepaspect") == "no" && prop(&f, "video-rotate") != before[4].1
            });
            f.player.zoom_image(2.0, None).unwrap();
            assert!(!no_session_files(&f));

            f.player.edit_end().unwrap();
            assert_eq!(f.player.edit_state(), None);
            wait_for(10, "everything back", || touched(&f) == before);
            std::thread::sleep(Duration::from_millis(200));
            assert_eq!(touched(&f), before, "{path:?} {turned}");
            assert_eq!(f.player.image_view(), view, "{path:?} {turned}");
            assert!(no_session_files(&f));
            assert!(f.rec.edit_ended.lock().unwrap().is_empty());
            // The view still follows the user.
            f.player.set_rotation((turned + 90) % 360).unwrap();
            wait_for(10, "turned again", || {
                prop(&f, "video-params/rotate") == ((turned + 90) % 360).to_string()
            });
            f.player.shutdown();
        }
    });
}

#[test]
fn edit_ends_when_another_file_opens() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.png"), dir.path().join("b.png"));
        write_png(&a);
        write_png(&b);
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &b);
        let fresh = touched(&f);
        open_wait(&f, &a);
        begin(&f);
        f.player
            .edit_set(Adjustments {
                turns: 1,
                crop: Crop {
                    x: 0.0,
                    y: 0.0,
                    width: 0.5,
                    height: 1.0,
                },
                ..exposed(1.0)
            })
            .unwrap();
        wait_for(10, "the shape in mpv", || prop(&f, "video-rotate") == "90");
        // Not saved: it opens all the same.
        open_wait(&f, &b);
        wait_for(10, "told", || {
            *f.rec.edit_ended.lock().unwrap() == [EditEnd::OtherFile]
        });
        assert_eq!(f.player.edit_state(), None);
        wait_for(10, "nothing left in mpv", || touched(&f) == fresh);
        assert!(no_session_files(&f));
        // Calls that come late do nothing.
        f.player.edit_set(exposed(1.0)).unwrap();
        f.player.edit_end().unwrap();
        assert_eq!(touched(&f), fresh);
        assert!(f.player.edit_undo().unwrap().is_none());

        // The player ends with a session open.
        begin(&f);
        f.player.shutdown();
        assert!(no_session_files(&f));
    });
}

#[test]
fn edit_ends_when_the_file_changes_on_disk() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        write_png(&path);
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        begin(&f);
        write_jpeg(&path);
        wait_for(10, "told", || {
            *f.rec.edit_ended.lock().unwrap() == [EditEnd::FileChanged]
        });
        assert_eq!(f.player.edit_state(), None);
        assert_eq!(prop(&f, "glsl-shaders"), "");
        f.player.shutdown();
    });
}

#[test]
fn edit_is_refused_for_what_is_not_a_still_picture() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        write_png(&path);
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        let refusal = |f: &Fixture| match f.player.edit_begin() {
            Err(EditError::NotEditable(why)) => why,
            other => panic!("{other:?}"),
        };
        assert_eq!(refusal(&f), Refusal::NotAPicture, "nothing is open");
        if sample_or_skip("h264-1080p.mp4", true) {
            open_and_wait(&f, "h264-1080p.mp4");
            assert_eq!(refusal(&f), Refusal::NotAPicture, "a video");
        }
        open_wait(&f, &path);
        f.player
            .set_projection(Some(ProjectionOverride::Equirectangular {
                stereo: StereoLayout::Mono,
            }))
            .unwrap();
        wait_for(10, "the sphere", || {
            prop(&f, "glsl-shader-opts").contains("eq_fov")
        });
        assert_eq!(refusal(&f), Refusal::SphereView);
        f.player.set_projection(None).unwrap();
        begin(&f);

        // The viewer's own controls rest while the editor is open.
        f.player.set_rotation(90).unwrap();
        f.player
            .set_projection(Some(ProjectionOverride::Equirectangular {
                stereo: StereoLayout::Mono,
            }))
            .unwrap();
        assert!(!f.player.set_slideshow(true).unwrap());
        assert!(!f.player.play_motion().unwrap());
        assert_eq!(prop(&f, "video-rotate"), "0");
        assert!(!f.player.projection().is_360());
        f.player.edit_end().unwrap();
        f.player.shutdown();
    });
}

#[test]
fn edit_starts_from_the_turn_of_the_view() {
    run_mpv(90, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let (png, jpg) = (dir.path().join("a.png"), dir.path().join("b.jpg"));
        write_png(&png);
        write_jpeg(&jpg);
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);

        // A JPEG's turn is written first, so the file is what the session starts from.
        open_wait(&f, &jpg);
        f.player.set_rotation(90).unwrap();
        let start = begin(&f);
        let on_disk = lanterna_core::image::sniff(&jpg).unwrap().orientation;
        assert_eq!(on_disk, 6, "written before the session");
        assert_eq!(start.size, (H, W));
        assert_eq!(start.adjustments, Adjustments::default());
        assert_eq!(prop(&f, "video-rotate"), "90", "the view stays turned");
        let shot = dir.path().join("shot.png");
        f.player.screenshot(&shot).unwrap();
        let (w, h, _) = read_png(&shot);
        assert_eq!((w, h), (H, W));
        let saved = save(&f, EditSave::Overwrite);
        assert_eq!(saved.size, (H, W));
        f.player.edit_end().unwrap();

        // The other formats turn on the view only: it is the session's first value.
        open_wait(&f, &png);
        f.player.set_rotation(270).unwrap();
        let start = begin(&f);
        assert_eq!(start.size, (W, H));
        assert_eq!(start.adjustments.turns, 3);
        let state = f.player.edit_state().unwrap();
        assert!(!state.dirty && !state.can_undo);
        assert_eq!(state.output_size, (H, W));
        assert_eq!(save(&f, EditSave::Copy).size, (H, W));
        f.player.shutdown();
    });
}

#[test]
fn edit_saves_a_copy_and_over_the_original() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        write_png(&path);
        let original = std::fs::read(&path).unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        let start = begin(&f);
        assert_eq!(start.can_overwrite, Ok(()));
        f.player.edit_set(exposed(-1.0)).unwrap();
        f.player.edit_commit().unwrap();
        assert!(f.player.edit_state().unwrap().dirty);

        let copy = save(&f, EditSave::Copy);
        assert_ne!(copy.path, path);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let state = f.player.edit_state().unwrap();
        assert!(!state.dirty && !state.saving && state.can_undo);
        // What a screenshot gives is what was saved.
        let shot = dir.path().join("shot.png");
        f.player.screenshot(&shot).unwrap();
        assert_eq!(read_png(&shot), read_png(&copy.path));
        f.player.edit_compare(true).unwrap();
        f.player.screenshot(&shot).unwrap();
        assert_eq!(read_png(&shot), read_png(&path), "the original's colours");
        f.player.edit_compare(false).unwrap();

        let loads = f.rec.loaded.lock().unwrap().len();
        assert_eq!(
            save(&f, EditSave::Overwrite).path.file_name(),
            path.file_name()
        );
        assert_eq!(read_png(&path), read_png(&copy.path));
        // A second save starts from the original pixels again, not from the darker ones.
        f.player.edit_undo().unwrap();
        assert!(f.player.edit_state().unwrap().dirty);
        save(&f, EditSave::Overwrite);
        assert_eq!(read_png(&path).2, {
            std::fs::write(&shot, &original).unwrap();
            read_png(&shot).2
        });
        f.player
            .edit_set(Adjustments {
                turns: 1,
                ..Adjustments::default()
            })
            .unwrap();
        save(&f, EditSave::Overwrite);
        std::thread::sleep(Duration::from_millis(1500));
        assert!(
            f.rec.edit_ended.lock().unwrap().is_empty(),
            "our own change of the file is none"
        );
        assert_eq!(f.rec.loaded.lock().unwrap().len(), loads);

        f.player.edit_end().unwrap();
        wait_for(20, "the new file on screen", || {
            f.rec.loaded.lock().unwrap().len() > loads
                && prop(&f, "video-params/w") == H.to_string()
        });
        assert_eq!(prop(&f, "video-rotate"), "0");
        assert_eq!(prop(&f, "glsl-shaders"), "");
        assert!(no_session_files(&f));
        assert!(f.rec.errors.lock().unwrap().is_empty());
        f.player.shutdown();
    });
}

#[test]
fn edit_measures_the_picture() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        write_png(&path);
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        assert!(f.player.edit_histogram().is_none(), "no session");
        begin(&f);
        assert!(f.player.edit_state().unwrap().analysis_ready);
        let neutral = f.player.edit_histogram().unwrap();
        f.player.edit_set(exposed(1.0)).unwrap();
        f.player.edit_commit().unwrap();
        assert_ne!(*f.player.edit_histogram().unwrap(), *neutral);
        f.player.edit_undo().unwrap();

        let white = f.player.edit_auto_white().unwrap().unwrap();
        assert!(white.temperature != 0.0 || white.tint != 0.0);
        f.player.edit_undo().unwrap();
        let picked = f.player.edit_white_at(0.9, 0.9).unwrap().unwrap();
        assert!(picked.temperature != 0.0 || picked.tint != 0.0);
        f.player.edit_undo().unwrap();
        assert_ne!(
            f.player.edit_enhance().unwrap().unwrap(),
            Adjustments::default()
        );
        f.player.edit_reset().unwrap();
        assert!(!f.player.edit_state().unwrap().dirty);
        f.player.shutdown();
    });
}

#[test]
fn edit_shows_an_hdr_photo_as_the_sdr_picture_it_is() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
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
        photo.announce = Announce::Mpf;
        photo.orientation = 6;
        let path = dir.path().join("hdr.jpg");
        std::fs::write(&path, build(&photo)).unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        f.player
            .set_hdr_screen(HdrScreen::new(100.0, 400.0))
            .unwrap();
        open_wait(&f, &path);
        let changes = || f.rec.hdr_changes.lock().unwrap().clone();
        wait_for(20, "the HDR picture", || changes() == [true]);
        wait_for(10, "its colours", || prop(&f, "video-params/gamma") == "pq");
        let shape = prop(&f, "keepaspect");
        begin(&f);
        wait_for(20, "the SDR picture", || changes() == [true, false]);
        wait_for(10, "its colours", || {
            !["", "pq"].contains(&prop(&f, "video-params/gamma").as_str())
        });
        assert_eq!(prop(&f, "keepaspect"), shape);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(changes(), [true, false], "it stays while editing");
        f.player.edit_set(exposed(0.5)).unwrap();
        let lost = f.player.edit_will_lack().unwrap();
        assert!(!lost.is_empty(), "the gain map is told before the save");
        assert_eq!(save(&f, EditSave::Copy).dropped, lost);
        f.player.edit_end().unwrap();
        assert_eq!(f.player.edit_will_lack().unwrap(), []);
        wait_for(20, "HDR again", || changes() == [true, false, true]);
        f.player.shutdown();
    });
}

#[test]
fn edit_keeps_the_log_colours_of_the_picture() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        write_png(&path);
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        f.player
            .set_log_colors(LogColors::Profile(LogProfile::SLog3Cine))
            .unwrap();
        let before = prop(&f, "glsl-shaders");
        begin(&f);
        let during = prop(&f, "glsl-shaders");
        assert!(during.starts_with(&before) && during.contains("geometry.glsl"));
        f.player.edit_end().unwrap();
        assert_eq!(prop(&f, "glsl-shaders"), before);
        f.player.shutdown();
    });
}
