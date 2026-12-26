//! The transparency of AVIF and HEIC in the editor, through the real libmpv. Skipped without one.

use std::path::Path;

use super::common::*;
use super::mpv::{libmpv, through_mpv};
use crate::image::edit::{Adjustments, PixelBuf, Samples};
use crate::image::save::png_in;
use crate::image::save::{Dropped, OutputFormat, Saved, copy_proposal, will_lack, write_png};

#[path = "../../../../tests/common/heif.rs"]
#[allow(dead_code, clippy::duplicate_mod)]
mod heif_files;

/// None on the left, then more towards the right.
fn wanted_alpha(x: u32) -> u8 {
    if x < 64 { 0 } else { (x * 2) as u8 }
}

/// A 128 x 96 AVIF of one colour with that alpha.
fn avif() -> Vec<u8> {
    let pixels: Vec<rgb::RGBA8> = (0..128 * 96)
        .map(|i| rgb::RGBA8::new(200, 100, 50, wanted_alpha(i % 128)))
        .collect();
    ravif::Encoder::new()
        .with_quality(100.0)
        .with_alpha_quality(100.0)
        .with_speed(8)
        .with_alpha_color_mode(ravif::AlphaColorMode::UnassociatedDirty)
        .encode_rgba(imgref::Img::new(&pixels[..], 128, 96))
        .unwrap()
        .avif_file
}

/// A 1200 x 800 HEIC with an alpha plane: none on the left half, all on the right one.
fn heic() -> Vec<u8> {
    heif_files::gain_map_heif(
        false,
        heif_files::Turned {
            left_turns: 0,
            mirror: None,
        },
        heif_files::GainMap {
            name: "urn:mpeg:hevc:2015:auxid:1",
            headroom: heif_files::Headroom::None,
            ..Default::default()
        },
    )
}

/// The channel `c` of the pixel (`x`, `y`) in 8 bits.
fn at(pixels: &PixelBuf, x: u32, y: u32, c: usize) -> u8 {
    let i = (y * pixels.width() + x) as usize * pixels.channels() + c;
    match pixels.samples() {
        Samples::Eight(v) => v[i],
        Samples::Sixteen(v) => ((u32::from(v[i]) + 128) / 257) as u8,
    }
}

fn read(path: &Path) -> PixelBuf {
    png_in::read(path).unwrap().pixels
}

fn saved(path: &Path, adjustments: &Adjustments) -> Option<Saved> {
    Some(through_mpv(path, adjustments)?.unwrap())
}

#[test]
fn an_edited_transparent_avif_keeps_its_alpha_and_gets_the_edits() {
    let dir = folder();
    let path = file(dir.path(), "a.avif", &avif());
    let Some(plain) = saved(&path, &Adjustments::default()) else {
        return;
    };
    let darker = Adjustments {
        exposure: -1.0,
        ..Adjustments::default()
    };
    let edited = saved(&path, &darker).unwrap();
    assert_eq!(edited.format, OutputFormat::Png);
    assert!(edited.dropped.is_empty(), "{:?}", edited.dropped);
    let (plain, edited) = (read(&plain.path), read(&edited.path));
    assert_eq!((plain.channels(), edited.channels()), (4, 4));
    for x in [0, 63, 64, 90, 127] {
        assert_eq!(at(&plain, x, 50, 3), wanted_alpha(x), "{x}");
        assert_eq!(at(&edited, x, 50, 3), wanted_alpha(x), "{x}");
    }
    assert!(at(&edited, 100, 50, 0) < at(&plain, 100, 50, 0));
}

#[test]
fn geometry_takes_colour_and_alpha_alike() {
    let dir = folder();
    let path = file(dir.path(), "a.avif", &avif());
    let turned = Adjustments {
        turns: 1,
        ..Adjustments::default()
    };
    let Some(turned) = saved(&path, &turned) else {
        return;
    };
    let turned = read(&turned.path);
    assert_eq!(
        (turned.width(), turned.height(), turned.channels()),
        (96, 128, 4)
    );
    for y in [0, 63, 64, 127] {
        assert_eq!(at(&turned, 10, y, 3), wanted_alpha(y), "{y}");
    }
    let mirrored = Adjustments {
        mirror: true,
        ..Adjustments::default()
    };
    let mirrored = read(&saved(&path, &mirrored).unwrap().path);
    for x in [0, 37, 64, 127] {
        assert_eq!(at(&mirrored, x, 10, 3), wanted_alpha(127 - x), "{x}");
    }
}

#[test]
fn a_transparent_heic_gives_a_png_and_says_the_name_before() {
    let dir = folder();
    let path = file(dir.path(), "h.heic", &heic());
    let proposal = copy_proposal(&path, false).unwrap();
    assert_eq!(proposal.format, OutputFormat::Png);
    assert_eq!(proposal.name, "h-edited.png");
    assert!(
        !will_lack(&path, &Adjustments::default())
            .unwrap()
            .contains(&Dropped::Transparency)
    );
    let Some(saved) = saved(&path, &Adjustments::default()) else {
        return;
    };
    assert_eq!(saved.path, dir.path().join("h-edited.png"));
    assert_eq!(saved.format, OutputFormat::Png);
    assert!(!saved.dropped.contains(&Dropped::Transparency));
    let out = read(&saved.path);
    assert_eq!(out.channels(), 4);
    assert_eq!((at(&out, 100, 100, 3), at(&out, 1100, 700, 3)), (0, 255));
}

#[test]
fn a_heic_without_alpha_still_gives_a_jpeg() {
    let dir = folder();
    let bytes = heif_files::heif(
        heif_files::Codec::Hevc,
        false,
        heif_files::Turned {
            left_turns: 0,
            mirror: None,
        },
    );
    let path = file(dir.path(), "h.heic", &bytes);
    let proposal = copy_proposal(&path, false).unwrap();
    assert_eq!(proposal.format, OutputFormat::Jpeg);
    assert_eq!(proposal.name, "h-edited.jpg");
}

/// With the tracks of an animation the plane cannot be read: the save works, and says so.
#[test]
fn an_alpha_that_cannot_be_read_is_told() {
    let dir = folder();
    let mut bytes = avif();
    bytes.extend_from_slice(b"\0\0\0\x08moov");
    let path = file(dir.path(), "m.avif", &bytes);
    let lacking = will_lack(&path, &Adjustments::default()).unwrap();
    assert!(lacking.contains(&Dropped::Transparency), "{lacking:?}");
    let Some(saved) = saved(&path, &Adjustments::default()) else {
        return;
    };
    assert_eq!(saved.dropped, [Dropped::Transparency]);
    assert_eq!(read(&saved.path).channels(), 3);
}

#[test]
fn a_screenshot_of_the_editor_is_transparent_too() {
    let Some(lib) = libmpv() else { return };
    let dir = folder();
    let path = file(dir.path(), "a.avif", &avif());
    let to = dir.path().join("shot.png");
    write_png(
        &path,
        &Adjustments::default(),
        &dir.path().join("cache"),
        Some(&lib),
        &to,
    )
    .unwrap();
    assert_eq!(read(&to).channels(), 4);
}
