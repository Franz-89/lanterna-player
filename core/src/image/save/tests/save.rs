//! Saving end to end: a real file in a folder, a request, the file that comes out.

use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::common::*;
use crate::common::util::is_writable;
use crate::image::edit::{Adjustments, Chain, ColorSpace, PixelBuf, Samples};
use crate::image::orientation::find_tiff_orientation;
use crate::image::save::jpeg_in::headers;
use crate::image::save::jpeg_out::{Metadata, QUALITY, encode_jpeg};
use crate::image::save::profile::{Profile, display_p3_icc};
use crate::image::save::{
    Dropped, EditError, FileIdentity, Mode, OutputFormat, Refusal, SaveRequest, Saved, save,
};
use image::GenericImageView;

pub(super) fn exposure() -> Adjustments {
    Adjustments {
        exposure: 0.5,
        ..Adjustments::default()
    }
}

pub(super) fn run(
    path: &Path,
    adjustments: &Adjustments,
    mode: Mode,
    cancel: &AtomicBool,
) -> Result<Saved, EditError> {
    let cache = path.parent().unwrap().join("cache-for-tests");
    save(
        &SaveRequest {
            source: path,
            original: None,
            adjustments,
            mode,
            cache_dir: &cache,
            mpv: None,
        },
        cancel,
    )
}

pub(super) fn copy(path: &Path, adjustments: &Adjustments) -> Saved {
    run(path, adjustments, Mode::Copy, &running()).unwrap()
}

/// A JPEG of `picture` with an EXIF block and a profile.
pub(super) fn jpeg(
    dir: &Path,
    name: &str,
    picture: &PixelBuf,
    exif: Option<&[u8]>,
    icc: Option<&[u8]>,
) -> PathBuf {
    let bytes = encode_jpeg(
        picture,
        QUALITY,
        Metadata {
            exif,
            icc,
            ..Metadata::default()
        },
    )
    .unwrap();
    file(dir, name, &bytes)
}

fn rgb(path: &Path) -> image::RgbImage {
    image::open(path).unwrap().into_rgb8()
}

fn mean_error(a: &image::RgbImage, b: &image::RgbImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let total: u64 = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    total as f64 / a.as_raw().len() as f64
}

#[test]
fn an_identity_edit_of_a_jpeg_keeps_the_shooting_data_and_the_picture() {
    let dir = folder();
    let icc = display_p3_icc();
    let block = exif(Fixture {
        orientation: 1,
        size: (64, 48),
        maker: Maker::Apple,
        ..Fixture::default()
    });
    let path = jpeg(
        dir.path(),
        "IMG_1.jpg",
        &gradient(64, 48),
        Some(&block),
        Some(&icc),
    );
    let before = std::fs::read(&path).unwrap();
    let saved = copy(&path, &Adjustments::default());
    assert_eq!(saved.path, dir.path().join("IMG_1-edited.jpg"));
    assert_eq!((saved.format, saved.size), (OutputFormat::Jpeg, (64, 48)));
    assert_eq!(saved.bytes, std::fs::metadata(&saved.path).unwrap().len());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "the original is untouched"
    );
    let out = std::fs::read(&saved.path).unwrap();
    let parsed = headers(&out).unwrap();
    // The profile is the same bytes; the EXIF block says what the original said, but orientation 1,
    // no thumbnail and no Live Photo identifier.
    assert_eq!(parsed.icc.as_deref(), Some(&icc[..]));
    let new_exif = parsed.exif.unwrap();
    assert_eq!(find_tiff_orientation(&new_exif), Some(1));
    assert!(new_exif.windows(5).any(|w| w == b"Acme\0"));
    assert!(!new_exif.windows(16).any(|w| w == [0xAB; 16]));
    assert!(!new_exif.windows(36).any(|w| w == &UUID[..36]));
    let read = crate::image::meta::read(&saved.path);
    assert_eq!(read.exif.make.as_deref(), Some("Acme"));
    assert!(read.exif.has_gps);
    assert!(read.content_id.is_none());
    // The pixels are the original's within what a second JPEG generation costs.
    assert!(mean_error(&rgb(&path), &rgb(&saved.path)) < 1.5);
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    assert_eq!(names(dir.path()), ["IMG_1-edited.jpg", "IMG_1.jpg"]);
}

#[test]
fn all_eight_orientations_end_upright_with_orientation_1() {
    let dir = folder();
    // A picture that is the same in no turn or mirror.
    let upright = gradient(40, 24);
    for orientation in 1..=8u8 {
        // What the camera stored for it, from the `image` crate's own turns: the inverse of the
        // orientation applied to the upright picture.
        let stored = image::DynamicImage::ImageRgb8(
            image::RgbImage::from_raw(
                40,
                24,
                match upright.samples() {
                    Samples::Eight(v) => v.clone(),
                    Samples::Sixteen(_) => unreachable!(),
                },
            )
            .unwrap(),
        );
        let wanted = image::metadata::Orientation::from_exif(orientation).unwrap();
        // Applying an orientation to a picture and then its reverse gives the picture back; try
        // the candidates for the stored one and keep the one whose own turn gives the upright one.
        let stored = [1u8, 2, 3, 4, 5, 6, 7, 8]
            .into_iter()
            .map(|k| {
                let mut candidate = stored.clone();
                candidate.apply_orientation(image::metadata::Orientation::from_exif(k).unwrap());
                candidate
            })
            .find(|candidate| {
                let mut shown = candidate.clone();
                shown.apply_orientation(wanted);
                shown.to_rgb8().as_raw()
                    == &match upright.samples() {
                        Samples::Eight(v) => v.clone(),
                        Samples::Sixteen(_) => unreachable!(),
                    }
            })
            .expect("one turn of the upright picture is the stored one");
        let (w, h) = stored.dimensions();
        let picture = PixelBuf::new(w, h, 3, Samples::Eight(stored.to_rgb8().into_raw())).unwrap();
        let block = exif(Fixture {
            orientation: u16::from(orientation),
            size: (w, h),
            ..Fixture::default()
        });
        let path = jpeg(
            dir.path(),
            &format!("o{orientation}.jpg"),
            &picture,
            Some(&block),
            None,
        );
        let saved = copy(&path, &Adjustments::default());
        assert_eq!(saved.size, (40, 24), "orientation {orientation}");
        let out = std::fs::read(&saved.path).unwrap();
        let new_exif = headers(&out).unwrap().exif.unwrap();
        assert_eq!(find_tiff_orientation(&new_exif), Some(1));
        // The size fields say the new size.
        let pixel_x = 40u32.to_be_bytes();
        assert!(new_exif.windows(4).any(|w| w == pixel_x));
        let expected = PixelBuf::new(
            40,
            24,
            3,
            Samples::Eight(match upright.samples() {
                Samples::Eight(v) => v.clone(),
                Samples::Sixteen(_) => unreachable!(),
            }),
        )
        .unwrap();
        let Samples::Eight(want) = expected.samples() else {
            unreachable!()
        };
        let want = image::RgbImage::from_raw(40, 24, want.clone()).unwrap();
        assert!(
            mean_error(&want, &rgb(&saved.path)) < 4.0,
            "orientation {orientation}"
        );
    }
}

#[test]
fn an_orientation_of_6_turns_the_corners_where_a_person_sees_them() {
    // Stored 3 wide and 2 high; shown turned a quarter clockwise, 2 wide and 3 high.
    let data = vec![
        255, 0, 0, 0, 255, 0, 0, 0, 255, // top row: red, green, blue
        10, 10, 10, 20, 20, 20, 30, 30, 30, // bottom row: grays
    ];
    let stored = PixelBuf::new(3, 2, 3, Samples::Eight(data)).unwrap();
    let turned = crate::image::save::orient::upright(stored, 6).unwrap();
    assert_eq!((turned.width(), turned.height()), (2, 3));
    let Samples::Eight(v) = turned.samples() else {
        unreachable!()
    };
    // The top left of what is shown was the bottom left of what is stored; the top right was the
    // top left.
    assert_eq!(&v[0..3], &[10, 10, 10]);
    assert_eq!(&v[3..6], &[255, 0, 0]);
}

#[test]
fn a_picture_in_display_p3_stays_in_display_p3() {
    let dir = folder();
    let picture = gradient(32, 32);
    let icc = display_p3_icc();
    // As a PNG with its profile, and as a JPEG.
    let png = dir.path().join("p3.png");
    encode_png(&picture, &Profile::Icc(icc.clone()), None, &png).unwrap();
    let jpg = jpeg(dir.path(), "p3.jpg", &picture, None, Some(&icc));
    for path in [png, jpg] {
        let saved = copy(&path, &exposure());
        let written_icc = match saved.format {
            OutputFormat::Png => {
                let reader =
                    png::Decoder::new(BufReader::new(std::fs::File::open(&saved.path).unwrap()))
                        .read_info()
                        .unwrap();
                reader.info().icc_profile.as_ref().map(|p| p.to_vec())
            }
            OutputFormat::Jpeg => headers(&std::fs::read(&saved.path).unwrap()).unwrap().icc,
        };
        assert_eq!(written_icc.as_deref(), Some(&icc[..]), "{:?}", saved.format);
    }
    // The chain ran in the space of the file, and the values were not converted.
    let saved = copy(&dir.path().join("p3.png"), &exposure());
    let in_p3 = Chain::new(&exposure(), &ColorSpace::display_p3(), (32, 32))
        .render(&picture, &running())
        .unwrap();
    let written = crate::image::save::png_in::read(&saved.path)
        .unwrap()
        .pixels;
    assert_eq!(written, in_p3);
}

#[test]
fn a_sixteen_bit_png_stays_sixteen_bit() {
    let dir = folder();
    let data: Vec<u16> = (0..24 * 16 * 4)
        .map(|i| (i as u16).wrapping_mul(2503))
        .collect();
    let picture = PixelBuf::new(24, 16, 4, Samples::Sixteen(data)).unwrap();
    let path = dir.path().join("deep.png");
    encode_png(&picture, &Profile::None, None, &path).unwrap();
    let saved = copy(&path, &Adjustments::default());
    assert_eq!(saved.format, OutputFormat::Png);
    assert_eq!(saved.path, dir.path().join("deep-edited.png"));
    assert_eq!(
        crate::image::save::png_in::read(&saved.path)
            .unwrap()
            .pixels,
        picture
    );
    // An edit keeps the depth, and values that are not 8-bit values.
    let edited = copy(&path, &exposure());
    let out = crate::image::save::png_in::read(&edited.path)
        .unwrap()
        .pixels;
    let Samples::Sixteen(v) = out.samples() else {
        panic!("the depth is lost")
    };
    assert!(v.iter().any(|x| x % 257 != 0));
}

/// A PNG of the given kind written with the `png` crate.
fn png_of(
    path: &Path,
    color: png::ColorType,
    depth: png::BitDepth,
    palette: Option<(&[u8], &[u8])>,
    data: &[u8],
) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 4, 2);
    encoder.set_color(color);
    encoder.set_depth(depth);
    if let Some((colors, alpha)) = palette {
        encoder.set_palette(colors.to_vec());
        encoder.set_trns(alpha.to_vec());
    }
    encoder
        .write_header()
        .unwrap()
        .write_image_data(data)
        .unwrap();
}

#[test]
fn gray_palette_and_alpha_pngs_come_out_as_rgb_and_rgba() {
    let dir = folder();
    let gray = dir.path().join("gray.png");
    png_of(
        &gray,
        png::ColorType::Grayscale,
        png::BitDepth::Eight,
        None,
        &[0, 50, 100, 150, 200, 250, 1, 2],
    );
    let saved = copy(&gray, &Adjustments::default());
    let out = crate::image::save::png_in::read(&saved.path)
        .unwrap()
        .pixels;
    assert_eq!(out.channels(), 3);
    let Samples::Eight(v) = out.samples() else {
        unreachable!()
    };
    assert_eq!(&v[..9], &[0, 0, 0, 50, 50, 50, 100, 100, 100]);

    let gray_alpha = dir.path().join("ga.png");
    png_of(
        &gray_alpha,
        png::ColorType::GrayscaleAlpha,
        png::BitDepth::Eight,
        None,
        &[9, 255, 8, 128, 7, 0, 6, 255, 5, 255, 4, 255, 3, 255, 2, 255],
    );
    let out = crate::image::save::png_in::read(&copy(&gray_alpha, &Adjustments::default()).path)
        .unwrap()
        .pixels;
    assert_eq!(out.channels(), 4);
    let Samples::Eight(v) = out.samples() else {
        unreachable!()
    };
    assert_eq!(&v[..8], &[9, 9, 9, 255, 8, 8, 8, 128]);

    let palette = dir.path().join("pal.png");
    png_of(
        &palette,
        png::ColorType::Indexed,
        png::BitDepth::Eight,
        Some((&[255, 0, 0, 0, 255, 0, 0, 0, 255], &[255, 100, 0])),
        &[0, 1, 2, 0, 1, 2, 0, 1],
    );
    let out = crate::image::save::png_in::read(&copy(&palette, &Adjustments::default()).path)
        .unwrap()
        .pixels;
    assert_eq!(out.channels(), 4);
    let Samples::Eight(v) = out.samples() else {
        unreachable!()
    };
    assert_eq!(&v[..12], &[255, 0, 0, 255, 0, 255, 0, 100, 0, 0, 255, 0]);
}

#[test]
fn a_png_with_exif_orientation_is_turned_and_keeps_its_shooting_data() {
    let dir = folder();
    let stored = gradient(30, 20);
    let block = exif(Fixture {
        orientation: 6,
        size: (30, 20),
        ..Fixture::default()
    });
    let path = dir.path().join("turned.png");
    encode_png(&stored, &Profile::None, Some(&block), &path).unwrap();
    let saved = copy(&path, &Adjustments::default());
    assert_eq!(saved.size, (20, 30));
    let out = crate::image::save::png_in::read(&saved.path).unwrap();
    assert_eq!(find_tiff_orientation(out.exif.as_deref().unwrap()), Some(1));
}

#[test]
fn an_exif_chunk_after_the_picture_data_is_used_like_one_before_it() {
    let dir = folder();
    let stored = gradient(30, 20);
    let block = exif(Fixture {
        orientation: 6,
        size: (30, 20),
        ..Fixture::default()
    });
    let early = dir.path().join("early.png");
    encode_png(&stored, &Profile::None, Some(&block), &early).unwrap();
    let late = file(
        dir.path(),
        "late.png",
        &chunk_after_the_data(&std::fs::read(&early).unwrap(), b"eXIf"),
    );
    let saved = copy(&late, &Adjustments::default());
    assert_eq!(saved.size, (20, 30));
    assert!(!saved.dropped.contains(&Dropped::Exif));
    let out = crate::image::save::png_in::read(&saved.path).unwrap();
    assert_eq!(find_tiff_orientation(out.exif.as_deref().unwrap()), Some(1));
}

#[test]
fn copies_get_the_next_free_name_and_never_replace_anything() {
    let dir = folder();
    let path = jpeg(dir.path(), "a.jpg", &gradient(16, 16), None, None);
    let taken = file(dir.path(), "a-edited.jpg", b"somebody's file");
    let taken_2 = file(dir.path(), "a-edited-2.jpg", b"another one");
    let first = copy(&path, &Adjustments::default());
    assert_eq!(first.path, dir.path().join("a-edited-3.jpg"));
    assert_eq!(std::fs::read(&taken).unwrap(), b"somebody's file");
    assert_eq!(std::fs::read(&taken_2).unwrap(), b"another one");
    assert_eq!(
        copy(&path, &Adjustments::default()).path,
        dir.path().join("a-edited-4.jpg")
    );
    // A name with other dots in it, and an extension in capitals.
    let other = jpeg(dir.path(), "trip.2024.JPG", &gradient(8, 8), None, None);
    assert_eq!(
        copy(&other, &Adjustments::default()).path,
        dir.path().join("trip.2024-edited.JPG")
    );
}

#[test]
fn many_saves_at_once_each_get_a_file_of_their_own() {
    let dir = folder();
    let path = jpeg(dir.path(), "r.jpg", &gradient(64, 64), None, None);
    let saved: Vec<PathBuf> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| copy(&path, &Adjustments::default()).path))
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).collect()
    });
    let mut unique = saved.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 8);
    let mut expected: Vec<String> = vec!["r-edited.jpg".into()];
    expected.extend((2..=8).map(|n| format!("r-edited-{n}.jpg")));
    expected.push("r.jpg".into());
    expected.sort();
    assert_eq!(names(dir.path()), expected);
    for file in saved {
        assert_eq!(rgb(&file).dimensions(), (64, 64));
    }
}

#[test]
fn a_file_that_appears_while_saving_is_not_replaced() {
    use crate::image::save::target::{Temporary, publish_copy};
    let dir = folder();
    let original = dir.path().join("x.jpg");
    for round in 0..20 {
        let temporary = Temporary::create(&original).unwrap();
        std::fs::write(temporary.path(), format!("copy {round}")).unwrap();
        // The first name is taken after the temporary file exists, as a second program would.
        let intruder = dir.path().join(format!(
            "x-edited{}.jpg",
            if round == 0 {
                String::new()
            } else {
                format!("-{}", round + 1)
            }
        ));
        std::fs::write(&intruder, "intruder").unwrap();
        let named = publish_copy(temporary, &original, "jpg").unwrap();
        assert_ne!(named, intruder);
        assert_eq!(std::fs::read(&intruder).unwrap(), b"intruder");
        assert_eq!(
            std::fs::read(&named).unwrap(),
            format!("copy {round}").into_bytes()
        );
    }
    // No temporary file is left.
    assert!(names(dir.path()).iter().all(|n| n.starts_with("x-edited")));
}

#[test]
fn overwriting_puts_the_picture_in_the_place_of_the_file() {
    let dir = folder();
    let block = exif(Fixture::default());
    let path = jpeg(dir.path(), "own.jpg", &gradient(50, 30), Some(&block), None);
    let before = FileIdentity::of(&path).unwrap();
    let saved = run(
        &path,
        &exposure(),
        Mode::Overwrite { expected: before },
        &running(),
    )
    .unwrap();
    assert_eq!(
        saved.path.canonicalize().unwrap(),
        path.canonicalize().unwrap()
    );
    assert_eq!(names(dir.path()), ["own.jpg"]);
    assert_eq!(saved.identity, FileIdentity::of(&path).unwrap());
    assert_ne!(saved.identity, before);
    // The picture is the edited one, upright (the stored one was turned a quarter).
    assert_eq!(rgb(&path).dimensions(), (30, 50));
    let new_exif = headers(&std::fs::read(&path).unwrap())
        .unwrap()
        .exif
        .unwrap();
    assert_eq!(find_tiff_orientation(&new_exif), Some(1));
}

#[test]
fn overwriting_a_file_that_changed_is_refused_and_leaves_it_alone() {
    let dir = folder();
    let path = jpeg(dir.path(), "own.jpg", &gradient(20, 20), None, None);
    let before = FileIdentity::of(&path).unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.extend_from_slice(b"someone else was here");
    std::fs::write(&path, &bytes).unwrap();
    let error = run(
        &path,
        &exposure(),
        Mode::Overwrite { expected: before },
        &running(),
    );
    assert_eq!(error.unwrap_err(), EditError::Changed);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(names(dir.path()), ["own.jpg"]);
}

#[test]
fn overwriting_a_read_only_file_is_refused() {
    let dir = folder();
    let path = jpeg(dir.path(), "own.jpg", &gradient(20, 20), None, None);
    let identity = FileIdentity::of(&path).unwrap();
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions.clone()).unwrap();
    let before = std::fs::read(&path).unwrap();
    // Where the system says no, the refusal comes before anything is tried. It does not on Windows,
    // nor for root, who may write any file: there the mark of the file itself is respected.
    let expected = if is_writable(&path) {
        EditError::NotWritable
    } else {
        EditError::NotOverwritable(Refusal::ReadOnly)
    };
    let error = run(
        &path,
        &exposure(),
        Mode::Overwrite { expected: identity },
        &running(),
    );
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&path, permissions).unwrap();
    assert_eq!(error.unwrap_err(), expected);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(names(dir.path()), ["own.jpg"]);
}

#[test]
fn a_save_that_is_cancelled_leaves_nothing_behind() {
    let dir = folder();
    let picture = gradient(1800, 1200);
    let path = jpeg(dir.path(), "big.jpg", &picture, None, None);
    // Before it starts.
    let cancelled = AtomicBool::new(true);
    let error = run(&path, &exposure(), Mode::Copy, &cancelled);
    assert_eq!(error.unwrap_err(), EditError::Cancelled);
    assert_eq!(names(dir.path()), ["big.jpg"]);
    // In the middle: the flag is set as soon as the temporary file exists.
    let cancel = AtomicBool::new(false);
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            let began = std::time::Instant::now();
            while began.elapsed().as_secs() < 30 {
                if names(dir.path()).iter().any(|n| n.ends_with(".saving.tmp")) {
                    cancel.store(true, Ordering::Relaxed);
                    return;
                }
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        });
        run(&path, &exposure(), Mode::Copy, &cancel)
    });
    assert_eq!(result.unwrap_err(), EditError::Cancelled);
    assert!(
        names(dir.path())
            .iter()
            .all(|n| n == "big.jpg" || n == "cache-for-tests"),
        "{:?}",
        names(dir.path())
    );
}

#[test]
fn a_folder_that_cannot_be_written_gives_an_error_and_nothing_is_left() {
    let dir = folder();
    let path = jpeg(dir.path(), "a.jpg", &gradient(16, 16), None, None);
    let Some(_lock) = deny_writing(dir.path()) else {
        eprintln!("SKIPPED: this account cannot make a folder read-only");
        return;
    };
    let error = run(&path, &Adjustments::default(), Mode::Copy, &running());
    drop(_lock);
    assert_eq!(error.unwrap_err(), EditError::NotWritable);
    assert_eq!(names(dir.path()), ["a.jpg"]);
}

/// A folder nobody can add files to, until this goes. `None` when the system lets this account
/// write anyway.
pub(super) struct Locked(PathBuf);

#[cfg(windows)]
pub(super) fn deny_writing(dir: &Path) -> Option<Locked> {
    let user = std::env::var("USERNAME").ok()?;
    let run = |args: &[&str]| {
        std::process::Command::new("icacls")
            .arg(dir)
            .args(args)
            .stdout(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if !run(&["/deny", &format!("{user}:(WD,AD)")]) {
        return None;
    }
    let locked = Locked(dir.to_path_buf());
    std::fs::write(dir.join("probe.tmp"), b"x")
        .is_err()
        .then_some(locked)
}

#[cfg(windows)]
impl Drop for Locked {
    fn drop(&mut self) {
        let user = std::env::var("USERNAME").unwrap_or_default();
        let _ = std::process::Command::new("icacls")
            .arg(&self.0)
            .args(["/remove:d", &user])
            .stdout(std::process::Stdio::null())
            .status();
    }
}

#[cfg(unix)]
pub(super) fn deny_writing(dir: &Path) -> Option<Locked> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).ok()?;
    let locked = Locked(dir.to_path_buf());
    std::fs::write(dir.join("probe.tmp"), b"x")
        .is_err()
        .then_some(locked)
}

#[cfg(unix)]
impl Drop for Locked {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

#[test]
fn what_cannot_be_kept_is_reported() {
    let dir = folder();
    // A damaged EXIF block: saved without it.
    let mut block = exif(Fixture::default());
    block[4..8].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    let path = jpeg(dir.path(), "d.jpg", &gradient(16, 16), Some(&block), None);
    let saved = copy(&path, &Adjustments::default());
    assert_eq!(saved.dropped, [Dropped::ExifDamaged]);
    assert!(
        headers(&std::fs::read(&saved.path).unwrap())
            .unwrap()
            .exif
            .is_none()
    );
    // A block that is too big for a segment is left out of a JPEG and reported, and so is an XMP
    // packet that does not fit one.
    let mut facts = crate::image::save::policy_facts(&path);
    let mut big = exif(Fixture::default());
    big.resize(70_000, 0);
    facts.meta.xmp = vec![format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><!--{}--></x:xmpmeta>",
        "x".repeat(70_000)
    )];
    let carried = crate::image::save::carry(
        &path,
        &facts,
        OutputFormat::Jpeg,
        ((16, 16), false),
        crate::image::save::Found {
            exif: Some(big),
            lost: Vec::new(),
        },
    );
    assert!(carried.exif.is_none() && carried.xmp.is_none());
    assert!(carried.dropped.contains(&Dropped::ExifTooLarge));
    assert!(carried.dropped.contains(&Dropped::Xmp));
}

#[test]
fn a_motion_photo_is_saved_as_a_still_and_says_the_clip_is_gone() {
    let dir = folder();
    let motion = super::policy::google_motion_photo(dir.path());
    let saved = copy(&motion, &Adjustments::default());
    assert!(
        saved.dropped.contains(&Dropped::MotionClip),
        "{:?}",
        saved.dropped
    );
    let bytes = std::fs::read(&saved.path).unwrap();
    assert!(
        !bytes.windows(4).any(|w| w == b"ftyp"),
        "the clip must not be copied"
    );
    assert!(!bytes.windows(10).any(|w| w == b"MicroVideo"));
}

#[test]
fn regions_go_with_a_crop_and_stay_when_the_picture_is_only_encoded_again() {
    let dir = folder();
    let packet = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:mwg-rs=\"http://www.metadataworkinggroup.com/schemas/regions/\">\
         <dc:title>kept</dc:title><mwg-rs:Regions>faces</mwg-rs:Regions></rdf:Description></rdf:RDF></x:xmpmeta>";
    let bytes = encode_jpeg(
        &gradient(32, 24),
        QUALITY,
        Metadata {
            xmp: Some(packet.as_bytes()),
            ..Metadata::default()
        },
    )
    .unwrap();
    let path = file(dir.path(), "faces.jpg", &bytes);
    let text =
        |saved: &Saved| String::from_utf8_lossy(&std::fs::read(&saved.path).unwrap()).into_owned();
    let same = copy(&path, &exposure());
    assert!(text(&same).contains("mwg-rs:Regions") && !same.dropped.contains(&Dropped::Regions));
    let cropped = Adjustments {
        crop: crate::image::edit::Crop {
            x: 0.0,
            y: 0.0,
            width: 0.5,
            height: 0.5,
        },
        ..Adjustments::default()
    };
    let saved = copy(&path, &cropped);
    assert!(text(&saved).contains("kept") && !text(&saved).contains("mwg-rs:Regions"));
    assert!(saved.dropped.contains(&Dropped::Regions));
}
