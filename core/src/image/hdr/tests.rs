use std::io::BufReader;
use std::path::{Path, PathBuf};

use super::apply::render;
use super::colour::{join_profile, matrix_to_bt2020};
use super::params::{GainForm, from_apple, from_hdrgm, from_iso};
use super::*;
use crate::image::meta;
use crate::image::pq::PQ_PEAK_NITS;

#[path = "../../../tests/common/ultra_hdr.rs"]
mod ultra_hdr;
use ultra_hdr::{Announce, Numbers, Photo, build, display_p3_profile};

/// The block of ISO 21496-1 for one channel with a common denominator of 1000: values in thousandths.
fn iso(
    flags: u8,
    headroom: (u32, u32),
    min: i32,
    max: i32,
    gamma: u32,
    offsets: (i32, i32),
) -> Vec<u8> {
    let mut b = vec![0, 0, 0, 0, flags | 0x08];
    b.extend_from_slice(&1000u32.to_be_bytes());
    for v in [headroom.0, headroom.1] {
        b.extend_from_slice(&v.to_be_bytes());
    }
    for v in [min, max] {
        b.extend_from_slice(&v.to_be_bytes());
    }
    b.extend_from_slice(&gamma.to_be_bytes());
    for v in [offsets.0, offsets.1] {
        b.extend_from_slice(&v.to_be_bytes());
    }
    b
}

/// The same numbers with a denominator for each.
fn iso_separate(flags: u8, channels: usize, min: i32, max: i32) -> Vec<u8> {
    let mut b = vec![0, 0, 0, 0, flags];
    for n in [0u32, 3000] {
        b.extend_from_slice(&n.to_be_bytes());
        b.extend_from_slice(&1000u32.to_be_bytes());
    }
    for _ in 0..channels {
        for (n, d) in [
            (min, 1000u32),
            (max, 1000),
            (1000, 1000),
            (15, 1000),
            (15, 1000),
        ] {
            b.extend_from_slice(&n.to_be_bytes());
            b.extend_from_slice(&d.to_be_bytes());
        }
    }
    b
}

fn hdrgm(attributes: &str) -> Vec<String> {
    vec![format!(
        "<x:xmpmeta><rdf:RDF><rdf:Description {attributes}/></rdf:RDF></x:xmpmeta>"
    )]
}

#[test]
fn the_iso_block_gives_the_numbers_with_a_common_denominator() {
    let p = from_iso(&iso(0, (0, 3000), 0, 2500, 1000, (15, 15))).unwrap();
    assert_eq!(p.min, [0.0; 3]);
    assert_eq!(p.max, [2.5; 3]);
    assert_eq!(p.gamma, [1.0; 3]);
    assert_eq!((p.offset_sdr, p.offset_hdr), ([0.015; 3], [0.015; 3]));
    assert_eq!((p.capacity_min, p.capacity_max), (0.0, 3.0));
    assert!(!p.base_is_hdr && !p.use_base_colour_space);
    assert_eq!(p.form, GainForm::Exponent);
}

#[test]
fn the_iso_block_with_a_denominator_for_each_value_and_three_channels() {
    let p = from_iso(&iso_separate(0x80 | 0x40, 3, -500, 2000)).unwrap();
    assert_eq!((p.min, p.max), ([-0.5; 3], [2.0; 3]));
    assert_eq!(p.offset_sdr, [0.015; 3]);
    assert!(p.use_base_colour_space);
    // One channel is repeated for the three.
    let one = from_iso(&iso_separate(0, 1, 0, 1000)).unwrap();
    assert_eq!(one.max, [1.0; 3]);
}

#[test]
fn an_iso_block_that_is_a_base_picture_only_or_broken_gives_nothing() {
    assert!(from_iso(&[0, 0, 0, 0]).is_none(), "the version only");
    assert!(from_iso(&[]).is_none());
    let mut wrong_version = iso(0, (0, 3000), 0, 2500, 1000, (15, 15));
    wrong_version[1] = 1;
    assert!(from_iso(&wrong_version).is_none());
    let cut = iso(0, (0, 3000), 0, 2500, 1000, (15, 15));
    assert!(from_iso(&cut[..cut.len() - 3]).is_none());
    assert!(
        from_iso(&iso(0, (0, 3000), 2500, 0, 1000, (15, 15))).is_none(),
        "max below min"
    );
    assert!(
        from_iso(&iso(0, (0, 3000), 0, 2500, 0, (15, 15))).is_none(),
        "gamma 0"
    );
    let mut no_denominator = iso(0, (0, 3000), 0, 2500, 1000, (15, 15));
    no_denominator[5..9].copy_from_slice(&0u32.to_be_bytes());
    assert!(from_iso(&no_denominator).is_none());
    assert!(
        from_iso(&iso(0, (0, 99_000_000), 0, 2500, 1000, (15, 15))).is_none(),
        "a capacity of 2^99"
    );
}

#[test]
fn a_backward_iso_block_says_the_base_is_the_hdr_picture() {
    let p = from_iso(&iso(0x04, (0, 3000), 0, 2500, 1000, (15, 15))).unwrap();
    assert!(p.base_is_hdr);
}

#[test]
fn ultra_hdr_xmp_as_attributes_with_the_defaults_of_the_format() {
    let xmp = hdrgm(
        "hdrgm:Version=\"1.0\" hdrgm:GainMapMax=\"3.5\" hdrgm:HDRCapacityMax=\"3.5\" \
         hdrgm:BaseRenditionIsHDR=\"False\"",
    );
    let p = from_hdrgm(&xmp).unwrap();
    assert_eq!((p.min, p.max, p.gamma), ([0.0; 3], [3.5; 3], [1.0; 3]));
    assert_eq!(
        (p.offset_sdr, p.offset_hdr),
        ([1.0 / 64.0; 3], [1.0 / 64.0; 3])
    );
    assert_eq!((p.capacity_min, p.capacity_max), (0.0, 3.5));
    assert!(!p.base_is_hdr);
}

#[test]
fn ultra_hdr_xmp_with_a_value_for_each_channel() {
    let xmp = vec![
        "<rdf:Description hdrgm:Version=\"1.0\" hdrgm:HDRCapacityMax=\"3\" hdrgm:Gamma=\"2.2\" \
         hdrgm:BaseRenditionIsHDR=\"True\"><hdrgm:GainMapMin><rdf:Seq><rdf:li>0</rdf:li>\
         <rdf:li>0.5</rdf:li><rdf:li>1</rdf:li></rdf:Seq></hdrgm:GainMapMin>\
         <hdrgm:GainMapMax><rdf:Seq><rdf:li>3</rdf:li><rdf:li>3.5</rdf:li><rdf:li>4</rdf:li>\
         </rdf:Seq></hdrgm:GainMapMax></rdf:Description>"
            .to_owned(),
    ];
    let p = from_hdrgm(&xmp).unwrap();
    assert_eq!((p.min, p.max), ([0.0, 0.5, 1.0], [3.0, 3.5, 4.0]));
    assert_eq!(p.gamma, [2.2; 3]);
    assert!(p.base_is_hdr);
}

#[test]
fn ultra_hdr_xmp_with_values_that_make_no_sense_gives_nothing() {
    let broken = |name: &str, value: &str| {
        let mut attributes = vec![("GainMapMax", "3"), ("HDRCapacityMax", "3")];
        attributes.retain(|(n, _)| *n != name);
        attributes.push((name, value));
        let text: Vec<String> = attributes
            .iter()
            .map(|(n, v)| format!("hdrgm:{n}=\"{v}\""))
            .collect();
        from_hdrgm(&hdrgm(&text.join(" ")))
    };
    assert!(broken("GainMapMax", "3").is_some());
    for (name, value) in [
        ("GainMapMax", "NaN"),
        ("GainMapMax", "inf"),
        ("GainMapMax", "-3"),
        ("GainMapMax", "text"),
        ("Gamma", "0"),
        ("OffsetSDR", "7"),
        ("HDRCapacityMax", "99"),
        ("GainMapMin", "4"),
    ] {
        assert!(broken(name, value).is_none(), "{name}={value}");
    }
    assert!(
        from_hdrgm(&hdrgm("hdrgm:Version=\"1.0\"")).is_none(),
        "no numbers"
    );
    assert!(from_hdrgm(&[]).is_none());
}

#[test]
fn an_apple_gain_map_takes_its_headroom_from_its_xmp_or_from_the_photo() {
    let named = |headroom: &str| {
        vec![format!(
            "<rdf:Description apdi:AuxiliaryImageType=\"urn:com:apple:photo:2020:aux:hdrgainmap\" \
             HDRGainMap:HDRGainMapHeadroom=\"{headroom}\"/>"
        )]
    };
    let p = from_apple(&named("4"), Some(2.0)).unwrap();
    assert_eq!(
        (p.form, p.capacity_max, p.max),
        (GainForm::Apple, 2.0, [2.0; 3])
    );
    let bare = vec![
        "<rdf:Description apdi:AuxiliaryImageType=\"urn:com:apple:photo:2020:aux:hdrgainmap\"/>"
            .to_owned(),
    ];
    assert_eq!(from_apple(&bare, Some(8.0)).unwrap().capacity_max, 3.0);
    assert!(from_apple(&bare, None).is_none());
    assert!(from_apple(&named("0.5"), None).is_none(), "below 1");
    assert!(from_apple(&named("1000"), None).is_none(), "above 6 stops");
    assert!(from_apple(&named("NaN"), None).is_none());
    assert!(
        from_apple(&hdrgm("a=\"b\""), Some(4.0)).is_none(),
        "not an Apple gain map"
    );
}

#[test]
fn the_weight_goes_from_the_capacity_of_the_base_to_the_one_of_the_map() {
    let p = from_hdrgm(&hdrgm(
        "hdrgm:GainMapMax=\"3\" hdrgm:HDRCapacityMin=\"1\" hdrgm:HDRCapacityMax=\"3\"",
    ))
    .unwrap();
    assert_eq!(p.weight(1.0), 0.0, "no room");
    assert_eq!(p.weight(2.0), 0.0, "the base's own headroom");
    assert!((p.weight(2.0f32.powf(2.0)) - 0.5).abs() < 1e-6);
    assert_eq!(p.weight(8.0), 1.0);
    assert_eq!(p.weight(1000.0), 1.0, "more than the map was made for");
}

#[test]
fn screens_are_rounded_and_need_room_above_white() {
    let screen = HdrScreen::new(83.0, 1049.0).unwrap();
    assert_eq!((screen.white_nits, screen.peak_nits), (80.0, 1000.0));
    assert_eq!(HdrScreen::new(87.0, 1051.0), HdrScreen::new(90.0, 1100.0));
    assert!(
        HdrScreen::new(80.0, 85.0).is_none(),
        "less than 10% above white"
    );
    assert!(HdrScreen::new(f64::NAN, 1000.0).is_none());
    assert!(HdrScreen::new(0.0, 1000.0).is_none());
    assert!(HdrScreen::new(80.0, f64::INFINITY).is_none());
}

fn assert_close(a: f32, b: f32, tolerance: f32, what: &str) {
    assert!((a - b).abs() <= tolerance, "{what}: {a} against {b}");
}

#[test]
fn without_a_profile_the_base_is_srgb() {
    let m = matrix_to_bt2020(None);
    let known = [
        [0.627_404, 0.329_283, 0.043_313],
        [0.069_097, 0.919_540, 0.011_362],
        [0.016_391, 0.088_013, 0.895_595],
    ];
    for (row, known) in m.iter().zip(known) {
        for (v, k) in row.iter().zip(known) {
            assert_close(*v, k, 0.002, "sRGB to BT.2020");
        }
        assert_close(row.iter().sum(), 1.0, 1e-4, "white stays white");
    }
}

#[test]
fn a_display_p3_profile_gives_the_p3_matrix() {
    let profile = display_p3_profile();
    let m = matrix_to_bt2020(Some(&profile));
    let known = [
        [0.7538, 0.1986, 0.0476],
        [0.0457, 0.9418, 0.0125],
        [-0.0012, 0.0176, 0.9836],
    ];
    for (row, known) in m.iter().zip(known) {
        for (v, k) in row.iter().zip(known) {
            assert_close(*v, k, 0.003, "Display P3 to BT.2020");
        }
    }
}

#[test]
fn a_profile_that_is_no_matrix_of_colorants_is_taken_for_srgb() {
    let srgb = matrix_to_bt2020(None);
    for profile in [vec![], vec![0u8; 400], b"not a profile at all".repeat(20)] {
        assert_eq!(matrix_to_bt2020(Some(&profile)), srgb);
    }
    // Colorants that do not add up to the white of the profile connection space.
    let mut skewed = display_p3_profile();
    let at = skewed.len() - 8;
    skewed[at..at + 4].copy_from_slice(&0x0008_0000u32.to_be_bytes());
    assert_eq!(matrix_to_bt2020(Some(&skewed)), srgb);
}

#[test]
fn the_chunks_of_a_profile_are_joined_in_order_and_only_when_whole() {
    let chunk = |number: u8, count: u8, data: &[u8]| {
        [b"ICC_PROFILE\0".as_slice(), &[number, count], data].concat()
    };
    let (a, b) = (chunk(1, 2, b"abc"), chunk(2, 2, b"def"));
    assert_eq!(
        join_profile([b.as_slice(), a.as_slice()].into_iter()).unwrap(),
        b"abcdef"
    );
    assert!(
        join_profile([a.as_slice()].into_iter()).is_none(),
        "one is missing"
    );
    assert!(
        join_profile([a.as_slice(), a.as_slice()].into_iter()).is_none(),
        "twice the same"
    );
    let other_count = chunk(2, 3, b"def");
    assert!(join_profile([a.as_slice(), other_count.as_slice()].into_iter()).is_none());
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn xmp_numbers(max: f32) -> Numbers {
    Numbers::Xmp {
        min: 0.0,
        max,
        capacity_min: 0.0,
        capacity_max: max,
    }
}

fn found(path: &Path) -> Option<GainMapSource> {
    find_gain_map(path, &meta::read(path))
}

/// Where the map of a JPEG is.
fn jpeg_place(source: &GainMapSource) -> (u64, u64) {
    match source.place {
        MapPlace::Jpeg { offset, len } => (offset, len),
        MapPlace::Heif { .. } => panic!("a map of a HEIC"),
    }
}

/// Renders the JPEG of `source`, which no decoder of libmpv takes part in.
fn render_to(source: &GainMapSource, screen: HdrScreen, orientation: u8, out: &Path) {
    let mut sniffed = crate::image::sniff(&source.path).unwrap();
    sniffed.orientation = orientation;
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let decoder = Decoder {
        lib: None,
        cancel: &cancel,
    };
    render(source, screen, &sniffed, &decoder, out).unwrap();
}

#[test]
fn the_gain_map_is_found_through_the_index_or_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    for announce in [Announce::Mpf, Announce::Directory] {
        let mut photo = Photo::flat(188, 255, xmp_numbers(2.0));
        photo.announce = announce;
        let bytes = build(&photo);
        let path = write(dir.path(), "a.jpg", &bytes);
        let source = found(&path).unwrap();
        let (offset, len) = jpeg_place(&source);
        assert!(bytes[offset as usize..].starts_with(&[0xFF, 0xD8, 0xFF]));
        assert_eq!(offset + len, bytes.len() as u64);
        assert_eq!(source.params.max, [2.0; 3]);
        assert_eq!(source.path, path);
    }
}

#[test]
fn bytes_after_the_gain_map_do_not_hide_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut photo = Photo::flat(188, 255, xmp_numbers(2.0));
    photo.trailer = b"\0\0\0\x18ftypisom clip bytes".to_vec();
    let bytes = build(&photo);
    let source = found(&write(dir.path(), "a.jpg", &bytes)).unwrap();
    let (offset, len) = jpeg_place(&source);
    assert_eq!(
        offset + len + photo.trailer.len() as u64,
        bytes.len() as u64
    );
}

#[test]
fn the_numbers_may_be_iso_metadata_in_the_gain_map_picture() {
    let dir = tempfile::tempdir().unwrap();
    let photo = Photo::flat(
        188,
        255,
        Numbers::Iso(iso(0, (0, 2000), 0, 2000, 1000, (0, 0))),
    );
    let source = found(&write(dir.path(), "a.jpg", &build(&photo))).unwrap();
    assert_eq!(source.params.max, [2.0; 3]);
    assert_eq!(source.params.capacity_max, 2.0);
}

#[test]
fn a_photo_whose_base_is_the_hdr_picture_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let photo = Photo::flat(
        188,
        255,
        Numbers::Iso(iso(0x04, (0, 2000), 0, 2000, 1000, (0, 0))),
    );
    assert!(found(&write(dir.path(), "a.jpg", &build(&photo))).is_none());
}

#[test]
fn photos_without_a_usable_gain_map_give_nothing() {
    let dir = tempfile::tempdir().unwrap();
    // A gain map with no numbers, no file, another format, files cut short.
    let no_numbers = Photo::flat(188, 255, Numbers::Iso(vec![0, 0, 0, 0]));
    assert!(found(&write(dir.path(), "b.jpg", &build(&no_numbers))).is_none());
    assert!(found(&dir.path().join("missing.jpg")).is_none());
    let png = write(
        dir.path(),
        "c.png",
        &build(&Photo::flat(188, 255, xmp_numbers(2.0))),
    );
    assert!(found(&png).is_none(), "only JPEG for now");
    let bytes = build(&Photo::flat(188, 255, xmp_numbers(2.0)));
    for cut in [0, 2, 30, 120, 300, bytes.len() - 100] {
        // Never a panic, and the whole file is no worse than a part of it.
        let found = found(&write(dir.path(), "d.jpg", &bytes[..cut]));
        assert!(found.is_none(), "cut at {cut}");
    }
}

/// The nits of a 16 bit PQ code.
fn nits_of(code: u16) -> f64 {
    let (m1, m2) = (0.159_301_757_812_5f64, 78.843_75f64);
    let (c1, c2, c3) = (0.835_937_5f64, 18.851_562_5f64, 18.687_5f64);
    let e = (f64::from(code) / 65_535.0).powf(1.0 / m2);
    PQ_PEAK_NITS * ((e - c1).max(0.0) / (c2 - c3 * e)).powf(1.0 / m1)
}

struct Rendered {
    width: u32,
    height: u32,
    info_cicp: Option<[u8; 4]>,
    levels: Option<(f64, f64)>,
    exif: Option<Vec<u8>>,
    /// The nits of the centre pixel's three channels.
    centre: [f64; 3],
}

fn render_flat(photo: &Photo, screen: HdrScreen) -> Rendered {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "a.jpg", &build(photo));
    let source = found(&path).expect("a gain map");
    let out = dir.path().join("out.png");
    render_to(&source, screen, photo.orientation, &out);
    let decoder = png::Decoder::new(BufReader::new(std::fs::File::open(&out).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let info = reader.info().clone();
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Rgb, png::BitDepth::Sixteen)
    );
    let mut data = vec![0u8; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut data).unwrap();
    let at = ((info.height / 2 * info.width + info.width / 2) * 6) as usize;
    let centre = std::array::from_fn(|c| {
        nits_of(u16::from_be_bytes([data[at + c * 2], data[at + c * 2 + 1]]))
    });
    assert_eq!(frame.width, info.width);
    Rendered {
        width: info.width,
        height: info.height,
        info_cicp: info.coding_independent_code_points.map(|c| {
            [
                c.color_primaries,
                c.transfer_function,
                c.matrix_coefficients,
                u8::from(c.is_video_full_range_image),
            ]
        }),
        levels: info.content_light_level.map(|l| {
            (
                f64::from(l.max_content_light_level) / 10_000.0,
                f64::from(l.max_frame_average_light_level) / 10_000.0,
            )
        }),
        exif: info.exif_metadata.map(|e| e.to_vec()),
        centre,
    }
}

/// Linear light of a grey picture of the value 188 (0.5029).
const GREY_188: f64 = 0.5029;

fn flat_numbers(min_capacity: f32, max_capacity: f32) -> Numbers {
    Numbers::Xmp {
        min: 0.0,
        max: 2.0,
        capacity_min: min_capacity,
        capacity_max: max_capacity,
    }
}

#[test]
fn the_gain_is_applied_with_the_weight_of_the_screen() {
    // Map value 1: the gain is 2^(2 w). White 100 nits.
    let screen = |peak| HdrScreen::new(100.0, peak).unwrap();
    for (peak, capacity_min, gain) in [
        (400.0, 0.0, 4.0),  // headroom 4 = 2 stops: w = 1
        (200.0, 0.0, 2.0),  // 1 stop of 2: w = 0.5
        (200.0, 1.0, 1.0),  // the base has that headroom already: w = 0
        (1000.0, 0.0, 4.0), // more than the map was made for: w = 1
    ] {
        let photo = Photo::flat(188, 255, flat_numbers(capacity_min, 2.0));
        let r = render_flat(&photo, screen(peak));
        let expected = GREY_188 * gain * 100.0;
        for nits in r.centre {
            assert!(
                (nits / expected - 1.0).abs() < 0.03,
                "peak {peak}, from {capacity_min}: {nits} against {expected}"
            );
        }
    }
}

#[test]
fn a_map_value_of_zero_leaves_the_picture_and_a_half_gives_the_middle_gain() {
    let screen = HdrScreen::new(100.0, 400.0).unwrap();
    let dark = render_flat(&Photo::flat(188, 0, flat_numbers(0.0, 2.0)), screen);
    assert!(
        (dark.centre[1] / (GREY_188 * 100.0) - 1.0).abs() < 0.03,
        "{:?}",
        dark.centre
    );
    // 128 of 255 is 0.502: 2^(2 * 0.502).
    let half = render_flat(&Photo::flat(188, 128, flat_numbers(0.0, 2.0)), screen);
    let expected = GREY_188 * 100.0 * (2.0f64 * 128.0 / 255.0).exp2();
    assert!(
        (half.centre[1] / expected - 1.0).abs() < 0.03,
        "{:?}",
        half.centre
    );
}

#[test]
fn the_light_never_goes_above_the_peak_of_the_screen() {
    let screen = HdrScreen::new(100.0, 400.0).unwrap();
    // Offsets of 0 and a gain of 4 on white: 400 nits at most.
    let r = render_flat(&Photo::flat(255, 255, flat_numbers(0.0, 2.0)), screen);
    assert!(r.centre.iter().all(|n| *n <= 401.0), "{:?}", r.centre);
    let (cll, fall) = r.levels.unwrap();
    assert!((cll - 400.0).abs() < 8.0, "{cll}");
    assert!((fall - 400.0).abs() < 8.0, "{fall}");
}

#[test]
fn the_picture_is_bt2020_pq_with_its_light_levels_and_keeps_its_size() {
    let screen = HdrScreen::new(100.0, 400.0).unwrap();
    let r = render_flat(&Photo::flat(188, 255, flat_numbers(0.0, 2.0)), screen);
    assert_eq!(r.info_cicp, Some([9, 16, 0, 1]));
    assert_eq!((r.width, r.height), (64, 48));
    let (cll, fall) = r.levels.unwrap();
    let expected = GREY_188 * 400.0;
    assert!(
        (cll / expected - 1.0).abs() < 0.03 && (fall / expected - 1.0).abs() < 0.03,
        "{cll} {fall}"
    );
    assert!(r.exif.is_none(), "no orientation to carry");
}

#[test]
fn the_orientation_travels_with_the_rendering_and_the_pixels_stay_unturned() {
    let screen = HdrScreen::new(100.0, 400.0).unwrap();
    let mut photo = Photo::flat(188, 255, flat_numbers(0.0, 2.0));
    photo.orientation = 6;
    let r = render_flat(&photo, screen);
    assert_eq!((r.width, r.height), (64, 48));
    let exif = r.exif.expect("the eXIf chunk");
    assert_eq!(crate::image::orientation::parse_tiff_orientation(&exif), 6);
}

#[test]
fn a_display_p3_picture_is_taken_to_bt2020_through_its_profile() {
    // Pure P3 red (the value 255, 0, 0) is not as red in BT.2020: green and blue get some light.
    let mut photo = Photo::flat(188, 0, flat_numbers(0.0, 2.0));
    photo.base = Box::new(|_, _| [255, 0, 0]);
    let screen = HdrScreen::new(100.0, 400.0).unwrap();
    let srgb = render_flat(&photo, screen).centre;
    photo.icc = Some(display_p3_profile());
    let p3 = render_flat(&photo, screen).centre;
    // sRGB red is 0.627 of BT.2020's red, P3 red 0.754.
    assert!((srgb[0] / 100.0 - 0.6274).abs() < 0.03, "{srgb:?}");
    assert!((p3[0] / 100.0 - 0.7538).abs() < 0.03, "{p3:?}");
}

#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../../tests/common/heif.rs"]
mod heif_files;

use heif_files::{Codec, GainMap, Headroom, MAP, Turned, gain_map_heif, heif};

const UPRIGHT: Turned = Turned {
    left_turns: 0,
    mirror: None,
};

fn found_in(map: GainMap, tiles: bool) -> Option<GainMapSource> {
    let dir = tempfile::tempdir().unwrap();
    let turned = Turned {
        left_turns: 3,
        mirror: None,
    };
    let path = write(dir.path(), "a.heic", &gain_map_heif(tiles, turned, map));
    found(&path)
}

#[test]
fn the_gain_map_of_a_heic_is_found_in_tiles_and_whole() {
    for tiles in [false, true] {
        for headroom in [Headroom::Xmp(8.0), Headroom::MakerNote] {
            let map = GainMap {
                headroom,
                ..GainMap::default()
            };
            let source = found_in(map, tiles).expect("a gain map");
            let place = MapPlace::Heif {
                item: 7,
                size: MAP,
                coded: true,
            };
            assert_eq!(source.place, place, "tiles {tiles}, {headroom:?}");
            assert_eq!(source.params.max, [3.0; 3]);
            assert_eq!(source.params.form, GainForm::Apple);
        }
    }
    let grid = GainMap {
        grid: true,
        ..GainMap::default()
    };
    let place = MapPlace::Heif {
        item: 7,
        size: MAP,
        coded: false,
    };
    assert_eq!(found_in(grid, true).unwrap().place, place);
}

#[test]
fn a_heic_without_a_usable_gain_map_gives_nothing() {
    let cases = [
        GainMap {
            referenced: false,
            ..GainMap::default()
        },
        // A depth picture only.
        GainMap {
            name: "urn:mpeg:hevc:2015:auxid:2",
            ..GainMap::default()
        },
        GainMap {
            headroom: Headroom::None,
            ..GainMap::default()
        },
        // Not the shape of the picture.
        GainMap {
            size: (300, 300),
            ..GainMap::default()
        },
    ];
    for map in cases {
        assert!(found_in(map, true).is_none(), "{map:?}");
    }
    let dir = tempfile::tempdir().unwrap();
    let plain = heif(Codec::Hevc, true, UPRIGHT);
    assert!(found(&write(dir.path(), "a.heic", &plain)).is_none());
}

#[test]
fn a_damaged_or_cut_heic_never_panics() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = gain_map_heif(true, UPRIGHT, GainMap::default());
    let data = bytes.windows(4).position(|w| w == b"mdat").unwrap();
    for cut in (0..data).step_by(7) {
        let _ = found(&write(dir.path(), "a.heic", &bytes[..cut]));
    }
    for at in (0..data).step_by(3) {
        for value in [0, 1, 0x7F, 0xFF] {
            let mut damaged = bytes[..data].to_vec();
            damaged[at] = value;
            let _ = found(&write(dir.path(), "a.heic", &damaged));
        }
    }
}

#[test]
fn the_colours_of_a_heic_give_its_matrix() {
    let matrix = |colr: Option<&'static [u8]>| {
        let map = GainMap {
            colr,
            ..GainMap::default()
        };
        found_in(map, true).unwrap().to_bt2020
    };
    // sRGB red is 0.627 of BT.2020's red, P3 red 0.754.
    let red = |m: [[f32; 3]; 3]| m[0][0];
    assert!((red(matrix(None)) - 0.6274).abs() < 0.001);
    assert!((red(matrix(Some(b"nclx\0\x0C\0\x0D\0\x06\x80"))) - 0.7538).abs() < 0.001);
    assert!((red(matrix(Some(b"nclx\0\x09\0\x0D\0\x09\x80"))) - 1.0).abs() < 0.001);
    let profile = [b"prof".as_slice(), &display_p3_profile()].concat();
    let profile: &'static [u8] = Box::leak(profile.into_boxed_slice());
    assert!((red(matrix(Some(profile))) - 0.7538).abs() < 0.01);
}

/// A real file from the libultrahdr test data (`LANTERNA_HDR_SAMPLES` is the folder, the data is
/// somebody else's and never copied into the repository).
#[test]
#[ignore = "needs LANTERNA_HDR_SAMPLES"]
fn a_real_apple_photo_is_found_and_rendered() {
    let Some(folder) = std::env::var_os("LANTERNA_HDR_SAMPLES") else {
        return;
    };
    let path = PathBuf::from(folder).join("apple_gainmap_new.jpg");
    let meta = meta::read(&path);
    eprintln!("apple headroom of the MakerNote: {:?}", meta.apple_headroom);
    let source = find_gain_map(&path, &meta).expect("the gain map of the Apple photo");
    eprintln!("{source:?}");
    let screen = HdrScreen::new(100.0, 1000.0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.png");
    let sniffed = crate::image::sniff(&path).unwrap();
    render_to(&source, screen, sniffed.orientation, &out);
    let reader = png::Decoder::new(BufReader::new(std::fs::File::open(&out).unwrap()))
        .read_info()
        .unwrap();
    let info = reader.info();
    eprintln!(
        "{}x{} {:?}",
        info.width, info.height, info.content_light_level
    );
    assert!(info.content_light_level.is_some());
}

/// Time and memory of a large photo: with `LANTERNA_HDR_BIG` naming a file that does not exist it
/// writes one of `LANTERNA_HDR_BIG_SIZE` (`WxH`), else it renders that file and says how long it
/// took. Two runs, so that the peak memory of the process is the rendering's alone.
#[test]
#[ignore = "a measurement, run in release"]
fn a_large_photo_costs_this_much() {
    let Some(file) = std::env::var_os("LANTERNA_HDR_BIG").map(PathBuf::from) else {
        return;
    };
    if !file.exists() {
        let size = std::env::var("LANTERNA_HDR_BIG_SIZE").unwrap();
        let (w, h) = size.split_once('x').unwrap();
        let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
        let mut photo = Photo::flat(188, 255, xmp_numbers(2.0));
        photo.width = w;
        photo.height = h;
        photo.base = Box::new(move |x, y| {
            [
                (x * 255 / w) as u8,
                (y * 255 / h) as u8,
                ((x + y) % 251) as u8,
            ]
        });
        photo.map_width = w / 4;
        photo.map_height = h / 4;
        photo.map = Box::new(move |x, y| ((x * 4 * 255 / w) as u8).wrapping_add((y % 7) as u8));
        std::fs::write(&file, build(&photo)).unwrap();
        return;
    }
    let meta = meta::read(&file);
    let found = std::time::Instant::now();
    let source = find_gain_map(&file, &meta).expect("a gain map");
    eprintln!("found in {:?}", found.elapsed());
    let out = file.with_extension("png");
    let began = std::time::Instant::now();
    render_to(&source, HdrScreen::new(100.0, 1000.0).unwrap(), 1, &out);
    eprintln!(
        "rendered in {:?}, {} bytes",
        began.elapsed(),
        std::fs::metadata(&out).unwrap().len()
    );
}
