//! The transparency of AVIF and HEIC in the editor, through the real libmpv. Skipped without one.

use std::path::Path;

use super::common::*;
use super::mpv::{libmpv, through_mpv};
use crate::image::edit::{Adjustments, Chain, ColorSpace, PixelBuf, Samples};
use crate::image::export::tests::{gray_av1, premultiplied_avif};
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
    turned_heic(heif_files::Turned {
        left_turns: 0,
        mirror: None,
    })
}

/// [`heic`] turned as `turned` says.
fn turned_heic(turned: heif_files::Turned) -> Vec<u8> {
    heif_files::gain_map_heif(
        false,
        turned,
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

/// A 128 x 128 AVIF of one gray, with `alpha` as the data of its alpha plane.
fn gray_avif(alpha: &[u8]) -> Vec<u8> {
    let full = rav1e::prelude::PixelRange::Full;
    let colour = gray_av1(128, full, |_| 150);
    let mut bytes = Vec::new();
    avif_serialize::Aviffy::new()
        .write(&mut bytes, &colour, Some(alpha), 128, 128, 8)
        .unwrap();
    bytes
}

#[test]
fn an_alpha_that_does_not_decode_is_told() {
    let dir = folder();
    let path = file(dir.path(), "b.avif", &gray_avif(&[0x55; 64]));
    // The headers name a plane and nothing more.
    let lacking = will_lack(&path, &Adjustments::default()).unwrap();
    assert!(!lacking.contains(&Dropped::Transparency), "{lacking:?}");
    let Some(saved) = saved(&path, &Adjustments::default()) else {
        return;
    };
    assert_eq!(saved.dropped, [Dropped::Transparency]);
    let out = read(&saved.path);
    assert_eq!(out.channels(), 3);
    assert!(at(&out, 60, 60, 0).abs_diff(150) <= 2);
}

#[test]
fn a_premultiplied_alpha_leaves_the_colour_straight() {
    let dir = folder();
    let path = file(dir.path(), "p.avif", &premultiplied_avif());
    let Some(saved) = saved(&path, &Adjustments::default()) else {
        return;
    };
    let out = read(&saved.path);
    for x in [70, 100, 127] {
        assert_eq!(at(&out, x, 50, 3), wanted_alpha(x), "{x}");
        assert!(at(&out, x, 50, 0).abs_diff(150) <= 3, "{x}");
    }
}

#[test]
fn an_alpha_of_another_size_is_brought_to_that_of_the_colour() {
    let dir = folder();
    let full = rav1e::prelude::PixelRange::Full;
    let plane = gray_av1(64, full, |x| if x < 32 { 0 } else { 255 });
    let path = file(dir.path(), "s.avif", &gray_avif(&plane));
    let Some(saved) = saved(&path, &Adjustments::default()) else {
        return;
    };
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    let out = read(&saved.path);
    assert_eq!((out.width(), out.height(), out.channels()), (128, 128, 4));
    assert_eq!((at(&out, 10, 60, 3), at(&out, 120, 60, 3)), (0, 255));
}

#[test]
fn a_straightened_picture_takes_its_alpha_along() {
    let dir = folder();
    let path = file(dir.path(), "a.avif", &avif());
    let straightened = Adjustments {
        straighten: 10.0,
        ..Adjustments::default()
    };
    let Some(plain) = saved(&path, &Adjustments::default()) else {
        return;
    };
    let plain = read(&plain.path);
    let out = read(&saved(&path, &straightened).unwrap().path);
    let expected = Chain::new(&straightened, &ColorSpace::srgb(), (128, 96))
        .render(&plain, &running())
        .unwrap();
    assert_eq!(out, expected);
    assert_eq!(out.channels(), 4);
    let (x, y) = (out.width() / 2, out.height() / 2);
    // Right of the middle, past the edge of the transparent half: 20 pixels turned by 10 degrees.
    assert!(at(&out, x + 20, y, 3).abs_diff(wanted_alpha(84)) <= 4);
}

/// The plane of a turned HEIC is turned as its colour is.
#[test]
fn the_alpha_of_a_turned_heic_is_turned_too() {
    let dir = folder();
    let turned = heif_files::Turned {
        left_turns: 1,
        mirror: None,
    };
    let path = file(dir.path(), "t.heic", &turned_heic(turned));
    let Some(saved) = saved(&path, &Adjustments::default()) else {
        return;
    };
    let out = read(&saved.path);
    assert_eq!((out.width(), out.height(), out.channels()), (800, 1200, 4));
    // The stored right half, which is all there, is at the top.
    assert_eq!((at(&out, 100, 100, 3), at(&out, 700, 1100, 3)), (255, 0));
}
