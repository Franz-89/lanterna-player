//! What may be edited and what may be overwritten.

use std::path::{Path, PathBuf};

use super::common::*;
use super::save::{jpeg, run};
use crate::image::convert::png_out::{Animation, ColorProfile, PngSpec, PngWriter};
use crate::image::edit::Adjustments;
use crate::image::format::ImageFormat;
use crate::image::save::integrity::{all_scans_begin, jpeg_is_complete};
use crate::image::save::policy::copy_extension;
use crate::image::save::profile::Profile;
use crate::image::save::{
    EditError, FileIdentity, Mode, OutputFormat, Refusal, can_edit, can_overwrite,
};

const STILL: &[u8] = include_bytes!("../../../../tests/fixtures/image/motion-still.jpg");
const LIVE: &[u8] = include_bytes!("../../../../tests/fixtures/image/motion-live.jpg");
const CLIP: &[u8] = include_bytes!("../../../../tests/fixtures/image/motion-clip.mov");

#[test]
fn the_output_format_follows_the_source() {
    use ImageFormat::*;
    for (source, out) in [
        (Jpeg, OutputFormat::Jpeg),
        (Heif, OutputFormat::Jpeg),
        (Raw, OutputFormat::Jpeg),
        (Png, OutputFormat::Png),
        (Webp, OutputFormat::Png),
        (Avif, OutputFormat::Png),
        (Tiff, OutputFormat::Png),
        (Bmp, OutputFormat::Png),
        (JpegXl, OutputFormat::Png),
        (Svg, OutputFormat::Png),
        (Ico, OutputFormat::Png),
        (Gif, OutputFormat::Png),
    ] {
        assert_eq!(OutputFormat::of(source), out, "{source:?}");
    }
}

#[test]
fn a_copy_keeps_the_jpeg_extensions_and_gives_other_pictures_their_new_one() {
    let name = |file: &str, format| copy_extension(Path::new(file), format);
    assert_eq!(name("a.jpeg", OutputFormat::Jpeg), "jpeg");
    assert_eq!(name("a.JPE", OutputFormat::Jpeg), "JPE");
    assert_eq!(name("a.heic", OutputFormat::Jpeg), "jpg");
    assert_eq!(name("a.cr2", OutputFormat::Jpeg), "jpg");
    assert_eq!(name("a.png", OutputFormat::Png), "png");
    assert_eq!(name("a.webp", OutputFormat::Png), "png");
    assert_eq!(name("a", OutputFormat::Png), "png");
}

fn png(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    encode_png(&gradient(8, 8), &Profile::None, None, &path).unwrap();
    path
}

fn animation(dir: &Path) -> PathBuf {
    let path = dir.join("anim.png");
    let mut writer = PngWriter::create(
        &path,
        PngSpec {
            width: 4,
            height: 4,
            color: png::ColorType::Rgb,
            depth: png::BitDepth::Eight,
            profile: ColorProfile::None,
            exif: None,
            animation: Some(Animation {
                frames: 2,
                loops: 0,
            }),
        },
    )
    .unwrap();
    writer.write_frame(&[10; 48], Some((1, 10))).unwrap();
    writer.write_frame(&[200; 48], Some((1, 10))).unwrap();
    writer.finish().unwrap();
    path
}

fn bmp(dir: &Path) -> PathBuf {
    let mut bytes = b"BM".to_vec();
    let pixels = [10u8, 20, 30, 0];
    bytes.extend_from_slice(&(54 + pixels.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(&54u32.to_le_bytes());
    bytes.extend_from_slice(&40u32.to_le_bytes());
    bytes.extend_from_slice(&1i32.to_le_bytes());
    bytes.extend_from_slice(&1i32.to_le_bytes());
    bytes.extend_from_slice(&[1, 0, 24, 0]);
    bytes.extend_from_slice(&[0; 24]);
    bytes.extend_from_slice(&pixels);
    file(dir, "a.bmp", &bytes)
}

pub(super) fn google_motion_photo(dir: &Path) -> PathBuf {
    let xml = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description \
         GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"{}\"/></rdf:RDF></x:xmpmeta>",
        CLIP.len()
    );
    let payload = [b"http://ns.adobe.com/xap/1.0/\0", xml.as_bytes()].concat();
    let mut bytes = STILL[..2].to_vec();
    bytes.extend_from_slice(&[0xFF, 0xE1]);
    bytes.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    bytes.extend_from_slice(&payload);
    bytes.extend_from_slice(&STILL[2..]);
    bytes.extend_from_slice(CLIP);
    file(dir, "motion.jpg", &bytes)
}

#[test]
fn a_plain_jpeg_or_png_may_be_overwritten() {
    let dir = folder();
    let plain = jpeg(dir.path(), "a.jpg", &gradient(8, 8), None, None);
    assert_eq!(can_overwrite(&plain), Ok(()));
    let long = jpeg(dir.path(), "b.jpeg", &gradient(8, 8), None, None);
    assert_eq!(can_overwrite(&long), Ok(()));
    assert_eq!(can_overwrite(&png(dir.path(), "c.png")), Ok(()));
    assert_eq!(can_edit(&plain), Ok(()));
}

#[test]
fn a_format_that_would_change_is_never_overwritten_but_can_be_copied() {
    let dir = folder();
    let bmp = bmp(dir.path());
    assert_eq!(can_overwrite(&bmp), Err(Refusal::OtherFormat));
    assert_eq!(can_edit(&bmp), Ok(()));
    // A JPEG under another name, as a 3D photo or a 360 photo comes.
    let mpo = jpeg(dir.path(), "a.mpo", &gradient(8, 8), None, None);
    assert_eq!(can_overwrite(&mpo), Err(Refusal::OtherFormat));
    // A PNG named as a JPEG: its content decides the format, and the file would change format.
    let wrong = std::fs::copy(png(dir.path(), "p.png"), dir.path().join("wrong.jpg")).unwrap();
    assert!(wrong > 0);
    assert_eq!(
        can_overwrite(&dir.path().join("wrong.jpg")),
        Err(Refusal::OtherFormat)
    );
}

#[test]
fn an_animation_is_not_edited_at_all() {
    let dir = folder();
    let anim = animation(dir.path());
    assert_eq!(can_edit(&anim), Err(Refusal::Animation));
    assert_eq!(can_overwrite(&anim), Err(Refusal::Animation));
}

#[test]
fn a_motion_photo_and_a_live_photo_are_never_overwritten() {
    let dir = folder();
    let motion = google_motion_photo(dir.path());
    assert_eq!(can_overwrite(&motion), Err(Refusal::MotionPhoto));
    assert_eq!(can_edit(&motion), Ok(()));
    // An iPhone photo and the movie beside it that names the same identifier.
    let live = file(dir.path(), "IMG_9.jpg", LIVE);
    assert_eq!(can_overwrite(&live), Ok(()), "no movie yet: a plain photo");
    file(dir.path(), "IMG_9.mov", CLIP);
    assert_eq!(can_overwrite(&live), Err(Refusal::LivePhoto));
}

#[test]
fn a_photo_with_a_gain_map_and_a_camera_file_are_never_overwritten() {
    if let Some(folder) = std::env::var_os("LANTERNA_HDR_SAMPLES") {
        let dir = self::folder();
        let copy = dir.path().join("hdr.jpg");
        if std::fs::copy(Path::new(&folder).join("apple_gainmap_new.jpg"), &copy).is_ok() {
            assert_eq!(can_overwrite(&copy), Err(Refusal::HdrPhoto));
            assert_eq!(can_edit(&copy), Ok(()));
        }
    } else {
        eprintln!("SKIPPED: LANTERNA_HDR_SAMPLES");
    }
    if let Some(folder) = std::env::var_os("LANTERNA_RAW_SAMPLES") {
        let dir = self::folder();
        let raws = std::fs::read_dir(&folder).unwrap().flatten().find(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("cr2") || x.eq_ignore_ascii_case("nef"))
        });
        if let Some(raw) = raws {
            let copy = dir.path().join(raw.file_name());
            std::fs::copy(raw.path(), &copy).unwrap();
            assert_eq!(can_overwrite(&copy), Err(Refusal::Raw));
            assert_eq!(can_edit(&copy), Ok(()));
        }
    } else {
        eprintln!("SKIPPED: LANTERNA_RAW_SAMPLES");
    }
}

#[test]
fn something_that_is_no_picture_is_refused() {
    let dir = folder();
    let text = file(dir.path(), "a.jpg", b"not a picture at all");
    assert_eq!(can_edit(&text), Err(Refusal::NotAPicture));
    assert_eq!(can_overwrite(&text), Err(Refusal::NotAPicture));
    assert_eq!(
        can_edit(&dir.path().join("missing.png")),
        Err(Refusal::NotAPicture)
    );
    let result = super::save::run(&text, &Adjustments::default(), Mode::Copy, &running());
    assert_eq!(
        result.unwrap_err(),
        EditError::NotEditable(Refusal::NotAPicture)
    );
    assert_eq!(names(dir.path()), ["a.jpg"]);
}

#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../../tests/common/ultra_hdr.rs"]
mod ultra_hdr;

#[test]
fn a_synthetic_photo_with_a_gain_map_is_never_overwritten_and_loses_it_in_a_copy() {
    use ultra_hdr::{Announce, Numbers, Photo, build};
    let dir = folder();
    for announce in [Announce::Mpf, Announce::Directory] {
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
        photo.announce = announce;
        let path = file(dir.path(), "hdr.jpg", &build(&photo));
        assert_eq!(can_overwrite(&path), Err(Refusal::HdrPhoto));
        assert_eq!(can_edit(&path), Ok(()));
        let saved = super::save::copy(&path, &Adjustments::default());
        assert!(
            saved
                .dropped
                .contains(&crate::image::save::Dropped::GainMap)
        );
        // One picture in the file, and nothing that says otherwise.
        let bytes = std::fs::read(&saved.path).unwrap();
        assert!(!bytes.windows(5).any(|w| w == b"hdrgm" || w == b"MPF\0\x4d"));
        assert_eq!(bytes.windows(2).filter(|w| *w == [0xFF, 0xD8]).count(), 1);
        std::fs::remove_file(saved.path).unwrap();
        std::fs::remove_file(path).unwrap();
    }
}

/// The bytes of a JPEG with `scans` scans (`SOS` + entropy data) before its end.
fn scans(count: usize, end: bool) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0];
    for _ in 0..count {
        out.extend_from_slice(&[0xFF, 0xC4, 0, 4, 1, 2]);
        out.extend_from_slice(&[0xFF, 0xDA, 0, 4, 0, 0]);
        // Stuffed bytes and a restart marker are data.
        out.extend_from_slice(&[0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56]);
    }
    if end {
        out.extend_from_slice(&[0xFF, 0xD9]);
    }
    out
}

#[test]
fn a_jpeg_is_whole_when_its_scans_end_in_the_end_marker() {
    assert!(jpeg_is_complete(&scans(1, true)));
    assert!(jpeg_is_complete(&scans(3, true)), "a progressive file");
    assert!(!jpeg_is_complete(&scans(1, false)));
    assert!(!jpeg_is_complete(&scans(3, false)));
    let mut cut = scans(2, true);
    cut.truncate(cut.len() - 5);
    assert!(!jpeg_is_complete(&cut));
    let mut padded = scans(1, true);
    padded.extend_from_slice(&[0; 100]);
    assert!(
        jpeg_is_complete(&padded),
        "bytes after the end do not count"
    );
    assert!(
        !jpeg_is_complete(&[]) && !jpeg_is_complete(&[0xFF, 0xD8]) && !jpeg_is_complete(b"GIF89a")
    );
    // A picture of many megapixels with a restart marker after each block.
    let one = scans(1, true);
    let (before, end) = one.split_at(one.len() - 2);
    let restarts: Vec<u8> = (0..1_200_000u32)
        .flat_map(|i| [0x35, 0xFF, 0xD0 + (i % 8) as u8])
        .collect();
    assert!(jpeg_is_complete(&[before, &restarts, end].concat()));
    // A segment that claims more than the file has.
    assert!(!jpeg_is_complete(&[
        0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF, 1, 2
    ]));
    for len in 0..scans(2, true).len() {
        let _ = jpeg_is_complete(&scans(2, true)[..len]);
    }
}

#[test]
fn a_jpeg_has_all_its_scans_when_each_coefficient_comes_to_its_last_bit() {
    /// A JPEG of the components 1, 2 and 3, and its scans: components, first and last coefficient,
    /// bits (what came before, and the lowest that comes).
    fn made(frame: u8, scans: &[(&[u8], u8, u8, u8)]) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8, 0xFF, frame, 0, 17, 8, 0, 8, 0, 8, 3];
        for id in 1..=3 {
            out.extend([id, 0x11, 0]);
        }
        for (ids, first, last, bits) in scans {
            out.extend([0xFF, 0xDA, 0, 6 + 2 * ids.len() as u8, ids.len() as u8]);
            out.extend(ids.iter().flat_map(|id| [*id, 0]));
            out.extend([*first, *last, *bits, 0x35, 0xFF, 0, 0x35]);
        }
        out
    }
    // The scans libjpeg makes.
    let all: [(&[u8], u8, u8, u8); 10] = [
        (&[1, 2, 3], 0, 0, 0x01),
        (&[1], 1, 5, 0x02),
        (&[3], 1, 63, 0x01),
        (&[2], 1, 63, 0x01),
        (&[1], 6, 63, 0x02),
        (&[1], 1, 63, 0x21),
        (&[1, 2, 3], 0, 0, 0x10),
        (&[3], 1, 63, 0x10),
        (&[2], 1, 63, 0x10),
        (&[1], 1, 63, 0x10),
    ];
    assert!(all_scans_begin(&made(0xC2, &all)));
    for count in 0..all.len() {
        assert!(!all_scans_begin(&made(0xC2, &all[..count])), "{count}");
    }
    // Not progressive: each component once, whatever the numbers say.
    assert!(all_scans_begin(&made(0xC0, &[(&[1, 2, 3], 0, 0, 0)])));
    assert!(all_scans_begin(&made(
        0xC1,
        &[(&[1], 0, 63, 0), (&[2, 3], 0, 63, 0)]
    )));
    assert!(!all_scans_begin(&made(0xC0, &[(&[1], 0, 63, 0)])));
    // Hostile numbers.
    assert!(!all_scans_begin(&made(
        0xC2,
        &[(&[1, 2, 3], 0, 255, 0), (&[1, 2, 3], 9, 3, 0)]
    )));
    assert!(!all_scans_begin(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 3, 200]));
}

#[test]
fn a_damaged_file_is_saved_as_a_copy_but_never_over_itself() {
    let dir = folder();
    let whole = std::fs::read(super::save::jpeg(
        dir.path(),
        "w.jpg",
        &gradient(64, 64),
        None,
        None,
    ))
    .unwrap();
    std::fs::remove_file(dir.path().join("w.jpg")).unwrap();
    let cut = file(dir.path(), "cut.jpg", &whole[..whole.len() * 2 / 3]);
    assert_eq!(can_overwrite(&cut), Err(Refusal::Damaged));
    assert_eq!(can_edit(&cut), Ok(()));
    let identity = FileIdentity::of(&cut).unwrap();
    let before = std::fs::read(&cut).unwrap();
    let result = super::save::run(
        &cut,
        &Adjustments::default(),
        Mode::Overwrite { expected: identity },
        &running(),
    );
    assert_eq!(
        result.unwrap_err(),
        EditError::NotOverwritable(Refusal::Damaged)
    );
    assert_eq!(std::fs::read(&cut).unwrap(), before);
    assert_eq!(names(dir.path()), ["cut.jpg"]);
    // As a copy it is fine: what could be read is saved.
    let saved = super::save::copy(&cut, &Adjustments::default());
    assert_eq!(saved.path, dir.path().join("cut-edited.jpg"));
    // The whole file, with the clip of a motion photo or zeros after it, may be overwritten.
    let mut tailed = whole.clone();
    tailed.extend_from_slice(b"\0\0\0\x18ftypisom clip bytes");
    assert_eq!(
        can_overwrite(&file(dir.path(), "tail.jpg", &tailed)),
        Ok(())
    );
    assert_eq!(
        can_overwrite(&file(dir.path(), "whole.jpg", &whole)),
        Ok(())
    );
}

#[test]
fn a_png_without_its_end_is_never_overwritten() {
    let dir = folder();
    let path = png(dir.path(), "whole.png");
    assert_eq!(can_overwrite(&path), Ok(()));
    let bytes = std::fs::read(&path).unwrap();
    for cut in [12, 13, 20, bytes.len() / 2] {
        let short = file(
            dir.path(),
            "short.png",
            &bytes[..bytes.len() - cut.min(bytes.len() - 1)],
        );
        assert_eq!(can_overwrite(&short), Err(Refusal::Damaged), "{cut}");
    }
}

/// A photo with an index of two pictures whose second is no gain map (its numbers are renamed),
/// the second picture's type being `kind`.
fn photo_with_a_second_picture(dir: &Path, kind: u32) -> PathBuf {
    use ultra_hdr::{Announce, Numbers, Photo, build};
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
    let mut bytes = build(&photo);
    while let Some(at) = bytes.windows(5).position(|w| w == b"hdrgm") {
        bytes[at..at + 5].copy_from_slice(b"xxxxx");
    }
    // The type of the second entry: the index starts after its name, the entries 50 bytes in.
    let mpf = bytes.windows(4).position(|w| w == b"MPF\0").unwrap();
    let at = mpf + 4 + 50 + 16;
    bytes[at..at + 4].copy_from_slice(&kind.to_be_bytes());
    file(dir, "second.jpg", &bytes)
}

#[test]
fn a_photo_with_another_picture_in_its_index_is_never_overwritten_and_says_so_in_a_copy() {
    let dir = folder();
    let path = photo_with_a_second_picture(dir.path(), 0);
    assert_eq!(can_overwrite(&path), Err(Refusal::OtherPictures));
    assert_eq!(can_edit(&path), Ok(()));
    let saved = super::save::copy(&path, &Adjustments::default());
    assert!(
        saved
            .dropped
            .contains(&crate::image::save::Dropped::OtherPictures)
    );
    assert!(
        !saved
            .dropped
            .contains(&crate::image::save::Dropped::GainMap)
    );
}

#[test]
fn a_small_copy_of_the_picture_in_the_index_is_no_other_picture() {
    let dir = folder();
    let path = photo_with_a_second_picture(dir.path(), 0x01_0001);
    assert_eq!(can_overwrite(&path), Ok(()));
    let saved = super::save::copy(&path, &Adjustments::default());
    assert!(
        !saved
            .dropped
            .contains(&crate::image::save::Dropped::OtherPictures)
    );
}

fn bmff_box(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut out = ((content.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(content);
    out
}

fn heif_with_auxiliary(dir: &Path, urn: &str) -> PathBuf {
    let aux = bmff_box(
        b"auxC",
        &[b"\0\0\0\0".as_slice(), urn.as_bytes(), b"\0"].concat(),
    );
    let ipco = bmff_box(b"ipco", &aux);
    let iprp = bmff_box(b"iprp", &ipco);
    let meta = bmff_box(b"meta", &[b"\0\0\0\0".as_slice(), &iprp].concat());
    let ftyp = bmff_box(b"ftyp", b"heic\0\0\0\0mif1heic");
    file(dir, "depth.bin", &[ftyp, meta].concat())
}

#[test]
fn an_auxiliary_picture_of_a_heif_file_is_found_but_an_alpha_plane_is_not() {
    use crate::image::save::source::containers::has_auxiliary_picture;
    let dir = folder();
    let depth = heif_with_auxiliary(dir.path(), "urn:com:apple:photo:2020:aux:hdrgainmap");
    assert!(has_auxiliary_picture(&depth, ImageFormat::Heif, false));
    assert!(!has_auxiliary_picture(&depth, ImageFormat::Jpeg, false));
    let alpha = heif_with_auxiliary(dir.path(), "urn:mpeg:mpegB:cicp:systems:auxiliary:alpha");
    assert!(!has_auxiliary_picture(&alpha, ImageFormat::Heif, false));
}

#[test]
fn jpeg_xr_is_refused_where_the_system_cannot_decode_it() {
    use crate::image::save::policy::decodable_here;
    assert!(decodable_here(ImageFormat::JpegXr, true));
    assert!(!decodable_here(ImageFormat::JpegXr, false));
    assert!(decodable_here(ImageFormat::Jpeg, false));
    assert!(decodable_here(ImageFormat::JpegXl, false));
}

#[test]
fn a_permission_error_or_a_file_in_use_while_replacing_says_the_file_cannot_be_written() {
    use crate::image::rotate_file::SaveError;
    let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    assert_eq!(
        EditError::from(SaveError::Io(denied)),
        EditError::NotWritable
    );
    #[cfg(windows)]
    {
        let in_use = std::io::Error::from_raw_os_error(32);
        assert_eq!(
            EditError::from(SaveError::Io(in_use)),
            EditError::NotWritable
        );
    }
}

#[test]
fn what_a_save_will_lack_is_what_it_reports_afterwards() {
    use crate::image::save::will_lack;
    let dir = folder();
    for kind in [0, 0x01_0001] {
        let path = photo_with_a_second_picture(dir.path(), kind);
        let adjustments = Adjustments {
            turns: 1,
            ..Adjustments::default()
        };
        let mut before = will_lack(&path, &adjustments).unwrap();
        let saved = run(&path, &adjustments, Mode::Copy, &running()).unwrap();
        let mut after = saved.dropped;
        before.sort_by_key(|d| format!("{d:?}"));
        after.sort_by_key(|d| format!("{d:?}"));
        assert_eq!(before, after);
    }
    let missing = dir.path().join("nothing.jpg");
    assert!(will_lack(&missing, &Adjustments::default()).is_err());
}

#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../../tests/common/heif.rs"]
mod heif_files;

#[test]
fn a_heic_with_a_gain_map_loses_it_in_a_copy_and_is_refused_as_before() {
    use crate::image::save::{Dropped, will_lack};
    use heif_files::{GainMap, Turned, gain_map_heif};
    let dir = folder();
    let turned = Turned {
        left_turns: 0,
        mirror: None,
    };
    for depth in [false, true] {
        let map = GainMap {
            depth,
            ..GainMap::default()
        };
        let path = file(dir.path(), "a.heic", &gain_map_heif(true, turned, map));
        assert_eq!(can_overwrite(&path), Err(Refusal::OtherFormat));
        let lacks = will_lack(&path, &Adjustments::default()).unwrap();
        assert!(lacks.contains(&Dropped::GainMap), "{lacks:?}");
        // The map is not told of twice; a picture beside it still is.
        assert_eq!(lacks.contains(&Dropped::OtherPictures), depth, "{lacks:?}");
        std::fs::remove_file(path).unwrap();
    }
}
