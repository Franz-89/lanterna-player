//! The formats only libmpv decodes, through the real libmpv. Skipped without one (`LANTERNA_MPV_DLL`,
//! or the one in `vendor/libmpv`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::common::*;
use crate::engine::mpv::MpvLib;
use crate::error::CoreError;
use crate::image::edit::{Adjustments, Chain, ColorSpace, PixelBuf, Samples};
use crate::image::orientation::find_tiff_orientation;
use crate::image::save::png_in;
use crate::image::save::profile::display_p3_icc;
use crate::image::save::{EditError, Mode, SaveRequest, Saved, save};

/// A lossless WebP picture of 8 x 8 pixels: (x * 32, y * 32, 128).
const VP8L: [u8; 34] = [
    47, 7, 192, 1, 0, 153, 50, 68, 244, 63, 54, 17, 209, 255, 0, 97, 182, 81, 81, 206, 159, 115,
    175, 35, 24, 144, 1, 140, 9, 160, 122, 160, 255, 0,
];

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn libmpv() -> Option<Arc<MpvLib>> {
    let candidates = [
        std::env::var_os("LANTERNA_MPV_DLL").map(PathBuf::from),
        Some(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()?
                .join("vendor")
                .join("libmpv")
                .join(if cfg!(windows) {
                    "libmpv-2.dll"
                } else {
                    "libmpv.so.2"
                }),
        ),
    ];
    let Some(path) = candidates.into_iter().flatten().find(|p| p.is_file()) else {
        eprintln!("SKIPPED: no libmpv (LANTERNA_MPV_DLL)");
        return None;
    };
    MpvLib::load(&path).ok()
}

fn through_mpv(path: &Path, adjustments: &Adjustments) -> Option<Result<Saved, EditError>> {
    let lib = libmpv()?;
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let cache = path.parent().unwrap().join("cache-for-tests");
    Some(save(
        &SaveRequest {
            source: path,
            original: None,
            adjustments,
            mode: Mode::Copy,
            cache_dir: &cache,
            mpv: Some(&lib),
        },
        &running(),
    ))
}

fn only(dir: &Path, wanted: &[&str]) {
    let found: Vec<String> = names(dir)
        .into_iter()
        .filter(|n| n != "cache-for-tests")
        .collect();
    assert_eq!(found, wanted);
    // Whatever the decoder used is gone.
    let cache = dir.join("cache-for-tests");
    if cache.exists() {
        assert_eq!(std::fs::read_dir(cache).unwrap().count(), 0);
    }
}

/// The picture the 8 x 8 WebP holds.
fn webp_picture() -> PixelBuf {
    let data = (0..8u8)
        .flat_map(|y| (0..8u8).flat_map(move |x| [x * 32, y * 32, 128]))
        .collect();
    PixelBuf::new(8, 8, 3, Samples::Eight(data)).unwrap()
}

fn chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = name.to_vec();
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

/// The WebP picture with an ICC profile and an EXIF block, when given.
fn webp(icc: Option<&[u8]>, exif: Option<&[u8]>) -> Vec<u8> {
    let flags = u8::from(icc.is_some()) * 0x20 + u8::from(exif.is_some()) * 0x08;
    let mut vp8x = vec![flags, 0, 0, 0];
    vp8x.extend_from_slice(&[7, 0, 0, 7, 0, 0]);
    let mut body = b"WEBP".to_vec();
    body.extend(chunk(b"VP8X", &vp8x));
    if let Some(icc) = icc {
        body.extend(chunk(b"ICCP", icc));
    }
    body.extend(chunk(b"VP8L", &VP8L));
    if let Some(exif) = exif {
        body.extend(chunk(b"EXIF", exif));
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

fn bmp(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let row = (width * 3).div_ceil(4) * 4;
    let mut out = b"BM".to_vec();
    out.extend_from_slice(&(54 + row * height).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&[1, 0, 24, 0]);
    out.extend_from_slice(&[0; 24]);
    for y in (0..height as usize).rev() {
        let mut line = Vec::new();
        for x in 0..width as usize {
            let p = &rgb[(y * width as usize + x) * 3..][..3];
            line.extend_from_slice(&[p[2], p[1], p[0]]);
        }
        line.resize(row as usize, 0);
        out.extend(line);
    }
    out
}

/// An uncompressed little-endian TIFF of 16 bit RGB, with a profile when given.
fn tiff16(
    width: u32,
    height: u32,
    samples: &[u16],
    icc: Option<&[u8]>,
    make: Option<&[u8]>,
) -> Vec<u8> {
    let data: Vec<u8> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
    let entries = 10 + usize::from(icc.is_some()) + usize::from(make.is_some());
    let ifd_len = 2 + entries * 12 + 4;
    let bits_at = 8 + ifd_len;
    let data_at = bits_at + 6;
    let icc_at = data_at + data.len();
    let make_at = icc_at + icc.map_or(0, <[u8]>::len);
    let mut rows: Vec<(u16, u16, u32, u32)> = vec![
        (256, 4, 1, width),
        (257, 4, 1, height),
        (258, 3, 3, bits_at as u32),
        (259, 3, 1, 1),
        (262, 3, 1, 2),
        (271, 2, make.map_or(0, <[u8]>::len) as u32, make_at as u32),
        (273, 4, 1, data_at as u32),
        (277, 3, 1, 3),
        (278, 4, 1, height),
        (279, 4, 1, data.len() as u32),
        (284, 3, 1, 1),
    ];
    if make.is_none() {
        rows.retain(|r| r.0 != 271);
    }
    if let Some(icc) = icc {
        rows.push((34675, 7, icc.len() as u32, icc_at as u32));
    }
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    out.extend_from_slice(&(entries as u16).to_le_bytes());
    for (tag, kind, count, value) in rows {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        if kind == 3 && count == 1 {
            out.extend_from_slice(&(value as u16).to_le_bytes());
            out.extend_from_slice(&[0, 0]);
        } else {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out.extend_from_slice(&[0; 4]);
    for _ in 0..3 {
        out.extend_from_slice(&16u16.to_le_bytes());
    }
    out.extend(data);
    out.extend_from_slice(icc.unwrap_or_default());
    out.extend_from_slice(make.unwrap_or_default());
    out
}

#[test]
fn a_bmp_is_decoded_exactly() {
    let dir = folder();
    let picture = gradient(13, 7);
    let Samples::Eight(rgb) = picture.samples() else {
        unreachable!()
    };
    let path = file(dir.path(), "a.bmp", &bmp(13, 7, rgb));
    let Some(saved) = through_mpv(&path, &Adjustments::default()) else {
        return;
    };
    let saved = saved.unwrap();
    assert_eq!(saved.path, dir.path().join("a-edited.png"));
    assert_eq!(png_in::read(&saved.path).unwrap().pixels, picture);
    only(dir.path(), &["a-edited.png", "a.bmp"]);
}

#[test]
fn a_sixteen_bit_tiff_keeps_its_depth_and_its_profile() {
    let dir = folder();
    let samples: Vec<u16> = (0..9 * 5 * 3)
        .map(|i| (i as u16).wrapping_mul(1993).wrapping_add(7))
        .collect();
    let icc = display_p3_icc();
    let path = file(
        dir.path(),
        "deep.tiff",
        &tiff16(9, 5, &samples, Some(&icc), None),
    );
    let Some(saved) = through_mpv(&path, &Adjustments::default()) else {
        return;
    };
    let saved = saved.unwrap();
    let out = png_in::read(&saved.path).unwrap();
    assert_eq!(
        out.pixels,
        PixelBuf::new(9, 5, 3, Samples::Sixteen(samples.clone())).unwrap()
    );
    // The profile of the container comes along, and the chain runs in it.
    assert_eq!(out.icc.as_deref(), Some(&icc[..]));
    let edited = through_mpv(
        &path,
        &Adjustments {
            exposure: 0.5,
            ..Adjustments::default()
        },
    )
    .unwrap()
    .unwrap();
    let expected = Chain::new(
        &Adjustments {
            exposure: 0.5,
            ..Adjustments::default()
        },
        &ColorSpace::display_p3(),
        (9, 5),
    )
    .render(
        &PixelBuf::new(9, 5, 3, Samples::Sixteen(samples)).unwrap(),
        &running(),
    )
    .unwrap();
    assert_eq!(png_in::read(&edited.path).unwrap().pixels, expected);
}

#[test]
fn a_webp_with_a_profile_and_a_turned_exif_is_saved_upright_with_both() {
    let dir = folder();
    let icc = display_p3_icc();
    let block = exif(Fixture {
        orientation: 6,
        size: (8, 8),
        thumbnail: false,
        ..Fixture::default()
    });
    let path = file(dir.path(), "w.webp", &webp(Some(&icc), Some(&block)));
    let Some(saved) = through_mpv(&path, &Adjustments::default()) else {
        return;
    };
    let saved = saved.unwrap();
    let out = png_in::read(&saved.path).unwrap();
    assert_eq!(out.icc.as_deref(), Some(&icc[..]));
    assert_eq!(find_tiff_orientation(out.exif.as_deref().unwrap()), Some(1));
    // Upright, as the `image` crate turns the same picture.
    let Samples::Eight(rgb) = webp_picture().samples().clone() else {
        unreachable!()
    };
    let mut shown = image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(8, 8, rgb).unwrap());
    shown.apply_orientation(image::metadata::Orientation::from_exif(6).unwrap());
    let Samples::Eight(got) = out.pixels.samples() else {
        panic!("not 8 bit")
    };
    let channels = out.pixels.channels();
    let rgb_of_got: Vec<u8> = got
        .chunks(channels)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    assert_eq!(rgb_of_got, shown.to_rgb8().into_raw());
}

#[test]
fn a_webp_without_a_profile_is_srgb_and_has_no_profile_written() {
    let dir = folder();
    let path = file(dir.path(), "w.webp", &webp(None, None));
    let Some(saved) = through_mpv(&path, &Adjustments::default()) else {
        return;
    };
    let out = png_in::read(&saved.unwrap().path).unwrap();
    assert!(out.icc.is_none() && out.cicp.is_none() && out.exif.is_none());
}

#[test]
fn a_profile_that_cannot_be_followed_in_a_container_is_an_error() {
    let dir = folder();
    let path = file(dir.path(), "w.webp", &webp(Some(&[0u8; 300]), None));
    let Some(result) = through_mpv(&path, &Adjustments::default()) else {
        return;
    };
    assert!(
        matches!(result, Err(EditError::Failed(CoreError::Unsupported(_)))),
        "{result:?}"
    );
    only(dir.path(), &["w.webp"]);
}

#[test]
fn a_damaged_picture_is_an_error_and_leaves_nothing() {
    let dir = folder();
    let whole = webp(None, None);
    let path = file(dir.path(), "cut.webp", &whole[..whole.len() / 2]);
    let Some(result) = through_mpv(&path, &Adjustments::default()) else {
        return;
    };
    assert!(result.is_err());
    only(dir.path(), &["cut.webp"]);
}

#[test]
fn without_libmpv_such_a_picture_cannot_be_edited_and_says_so() {
    let dir = folder();
    let path = file(dir.path(), "w.webp", &webp(None, None));
    let result = super::save::run(&path, &Adjustments::default(), Mode::Copy, &running());
    assert!(
        matches!(&result, Err(EditError::Failed(CoreError::Unsupported(m))) if m.contains("libmpv")),
        "{result:?}"
    );
    only(dir.path(), &["w.webp"]);
}

/// A 16 bit TIFF whose make is `make`, saved through libmpv; `None` without libmpv.
fn tiff_with_make(dir: &Path, make: &[u8]) -> Option<Saved> {
    let samples: Vec<u16> = (0..4 * 4 * 3).map(|i| (i as u16) * 1000).collect();
    let path = file(dir, "made.tiff", &tiff16(4, 4, &samples, None, Some(make)));
    Some(through_mpv(&path, &Adjustments::default())?.unwrap())
}

pub(super) fn save_tiff_with_make(dir: &Path) -> Option<Saved> {
    tiff_with_make(dir, b"Acme Tiff\0")
}

#[test]
fn a_make_that_cannot_be_copied_is_reported_as_lost_shooting_data() {
    let dir = folder();
    let mut long = vec![b'M'; 2000];
    long.push(0);
    let Some(saved) = tiff_with_make(dir.path(), &long) else {
        return;
    };
    assert_eq!(saved.dropped, [crate::image::save::Dropped::Exif]);
    assert!(crate::image::meta::read(&saved.path).exif.make.is_none());
}
