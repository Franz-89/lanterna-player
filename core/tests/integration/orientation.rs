//! Pictures whose file says they are turned or mirrored (EXIF orientation 1 to 8), against the real
//! libmpv: each is shown as it is meant to be seen, whatever took the screen before it.

use std::path::{Path, PathBuf};

use crate::common::mpv::run_mpv;
use crate::image::png_chunk;
use crate::support::*;
use crate::ultra_hdr::{Announce, Numbers, Photo, build};
use lanterna_core::HdrScreen;

/// The upright scene: one colour for each quarter, so every turn and mirror shows.
pub(crate) const WIDTH: usize = 48;
pub(crate) const HEIGHT: usize = 32;
pub(crate) const QUARTERS: [[u8; 3]; 4] =
    [[220, 30, 30], [30, 200, 30], [30, 30, 220], [240, 240, 240]];

fn quarter(x: usize, y: usize, width: usize, height: usize) -> usize {
    usize::from(x >= width / 2) + 2 * usize::from(y >= height / 2)
}

/// The RGB pixels to store so that the picture is the scene once `orientation` is applied.
fn stored(orientation: u8) -> (usize, usize, Vec<u8>) {
    let (w, h) = if orientation >= 5 {
        (HEIGHT, WIDTH)
    } else {
        (WIDTH, HEIGHT)
    };
    let mut out = vec![0; w * h * 3];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (sx, sy) = match orientation {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                8 => (w - 1 - y, x),
                _ => (x, y),
            };
            let at = (sy * w + sx) * 3;
            out[at..at + 3].copy_from_slice(&QUARTERS[quarter(x, y, WIDTH, HEIGHT)]);
        }
    }
    (w, h, out)
}

fn exif(orientation: u8) -> [u8; 26] {
    let mut tiff = [0; 26];
    tiff[..8].copy_from_slice(b"MM\0\x2A\0\0\0\x08");
    tiff[8..22].copy_from_slice(&[0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0]);
    tiff
}

pub(crate) fn jpeg(orientation: u8) -> Vec<u8> {
    let (w, h, pixels) = stored(orientation);
    let mut data = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 98)
        .encode(&pixels, w as u32, h as u32, image::ExtendedColorType::Rgb8)
        .unwrap();
    let payload = [b"Exif\0\0".as_slice(), &exif(orientation)].concat();
    let length = ((payload.len() + 2) as u16).to_be_bytes();
    [&data[..2], &[0xFF, 0xE1], &length, &payload, &data[2..]].concat()
}

fn png(orientation: u8) -> Vec<u8> {
    let (w, h, pixels) = stored(orientation);
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    let after_ihdr = 8 + 25;
    data.splice(
        after_ihdr..after_ihdr,
        png_chunk(b"eXIf", &exif(orientation)),
    );
    data
}

fn webp(orientation: u8) -> Vec<u8> {
    let (w, h, pixels) = stored(orientation);
    let mut data = Vec::new();
    let mut encoder = image_webp::WebPEncoder::new(&mut data);
    encoder.set_exif_metadata(exif(orientation).to_vec());
    encoder
        .encode(&pixels, w as u32, h as u32, image_webp::ColorType::Rgb8)
        .unwrap();
    data
}

/// An uncompressed TIFF, the orientation among its tags.
fn tiff(orientation: u8) -> Vec<u8> {
    let (w, h, pixels) = stored(orientation);
    let entries: [(u16, u16, u32, u32); 10] = [
        (0x0100, 3, 1, (w as u32) << 16),
        (0x0101, 3, 1, (h as u32) << 16),
        (0x0102, 3, 3, 134),
        (0x0103, 3, 1, 1 << 16),
        (0x0106, 3, 1, 2 << 16),
        (0x0111, 4, 1, 140),
        (0x0112, 3, 1, u32::from(orientation) << 16),
        (0x0115, 3, 1, 3 << 16),
        (0x0116, 3, 1, (h as u32) << 16),
        (0x0117, 4, 1, pixels.len() as u32),
    ];
    let mut data = b"MM\0\x2A\0\0\0\x08\0\x0A".to_vec();
    for (tag, kind, count, value) in entries {
        data.extend(tag.to_be_bytes());
        data.extend(kind.to_be_bytes());
        data.extend(count.to_be_bytes());
        data.extend(value.to_be_bytes());
    }
    data.extend([0; 4]);
    data.extend([0, 8, 0, 8, 0, 8]);
    data.extend(pixels);
    data
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn prop(f: &Fixture, name: &str) -> String {
    f.player.mpv_property(name).unwrap_or_default()
}

fn open_wait(f: &Fixture, path: &Path) {
    let before = f.rec.loaded.lock().unwrap().len();
    f.player.open(path).unwrap();
    wait_for(20, "file loaded", || {
        f.rec.loaded.lock().unwrap().len() > before
    });
    wait_for(20, "the first frame", || {
        !prop(f, "video-params/rotate").is_empty()
    });
}

/// The quarter each corner of the picture on screen shows (by its nearest colour) and its size.
fn shown(f: &Fixture, dir: &Path) -> ((u32, u32), [usize; 4]) {
    let path = dir.join("shot.png");
    f.player.screenshot(&path).unwrap();
    let mut reader =
        png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap()))
            .read_info()
            .unwrap();
    let (w, h) = (reader.info().width as usize, reader.info().height as usize);
    let channels = reader.info().color_type.samples();
    assert_eq!(reader.info().bit_depth, png::BitDepth::Eight);
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut data).unwrap();
    let nearest = |x: usize, y: usize| {
        let at = (y * w + x) * channels;
        let off = |q: &[u8; 3]| -> u32 {
            q.iter()
                .zip(&data[at..at + 3])
                .map(|(a, b)| u32::from(a.abs_diff(*b)))
                .sum()
        };
        (0..4).min_by_key(|i| off(&QUARTERS[*i])).unwrap()
    };
    let (x, y) = (w / 4, h / 4);
    let corners = [
        nearest(x, y),
        nearest(w - 1 - x, y),
        nearest(x, h - 1 - y),
        nearest(w - 1 - x, h - 1 - y),
    ];
    ((w as u32, h as u32), corners)
}

const UPRIGHT: ((u32, u32), [usize; 4]) = ((WIDTH as u32, HEIGHT as u32), [0, 1, 2, 3]);

#[test]
fn orientation_every_picture_is_shown_as_it_is_meant_to_be_seen() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        type Make = fn(u8) -> Vec<u8>;
        let formats: [(&str, Make); 4] =
            [("jpg", jpeg), ("png", png), ("webp", webp), ("tif", tiff)];
        let mut wrong = Vec::new();
        for (extension, make) in formats {
            for orientation in 1..=8u8 {
                let name = format!("o{orientation}.{extension}");
                open_wait(&f, &write(dir.path(), &name, &make(orientation)));
                let seen = shown(&f, dir.path());
                // The outputs of mpv do not all make the mirror right: none is left to them.
                let flipped = prop(&f, "vf").contains("lanterna-mirror");
                if seen != UPRIGHT || flipped != [2, 4, 5, 7].contains(&orientation) {
                    let rotate = prop(&f, "video-params/rotate");
                    wrong.push(format!(
                        "{name}: {seen:?}, turned {rotate}, flipped {flipped}"
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        f.player.shutdown();
    });
}

#[test]
fn orientation_of_a_mirrored_picture_does_not_reach_its_clip_or_the_next_file() {
    run_mpv(60, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let clip = include_bytes!("../fixtures/image/motion-clip.mov");
        let xml = format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description \
             GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"{}\"/></rdf:RDF></x:xmpmeta>",
            clip.len()
        );
        let payload = [b"http://ns.adobe.com/xap/1.0/\0", xml.as_bytes()].concat();
        let length = ((payload.len() + 2) as u16).to_be_bytes();
        let photo = jpeg(5);
        let bytes = [
            &photo[..2],
            &[0xFF, 0xE1],
            &length,
            &payload,
            &photo[2..],
            clip,
        ]
        .concat();
        let path = write(dir.path(), "a.jpg", &bytes);
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        assert_eq!(shown(&f, dir.path()), UPRIGHT);
        assert!(f.player.motion_available());

        f.player.toggle_motion().unwrap();
        assert!(f.player.state().motion);
        assert_eq!(prop(&f, "vf"), "", "the clip has no mirror");
        wait_for(20, "the clip to end", || !f.player.state().motion);
        assert!(prop(&f, "vf").contains("lanterna-mirror"));
        assert_eq!(shown(&f, dir.path()), UPRIGHT, "the picture is back");

        open_wait(&f, &write(dir.path(), "b.jpg", &jpeg(6)));
        assert_eq!(prop(&f, "vf"), "");
        assert_eq!(shown(&f, dir.path()), UPRIGHT);
        f.player.shutdown();
    });
}

#[test]
fn orientation_of_a_mirrored_hdr_photo_is_the_one_of_its_rendering() {
    run_mpv(60, |dll| {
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
        photo.orientation = 7;
        let (w, h) = (photo.width as usize, photo.height as usize);
        // Stored as orientation 7 says: the first corner of the scene is the last of the file.
        photo.base =
            Box::new(move |x, y| QUARTERS[quarter(h - 1 - y as usize, w - 1 - x as usize, h, w)]);
        let path = write(dir.path(), "a.jpg", &build(&photo));
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        open_wait(&f, &path);
        let upright = ((h as u32, w as u32), [0, 1, 2, 3]);
        assert_eq!(shown(&f, dir.path()), upright);
        f.player
            .set_hdr_screen(HdrScreen::new(100.0, 400.0))
            .unwrap();
        wait_for(30, "the HDR rendering", || {
            prop(&f, "video-params/gamma") == "pq"
        });
        assert!(prop(&f, "vf").contains("lanterna-mirror"));
        assert_eq!(prop(&f, "video-params/rotate"), "270");
        f.player.shutdown();
    });
}

/// Where mpv draws with hooks: a picture nobody changed is mpv's to place, whatever its orientation.
#[test]
fn orientation_leaves_nothing_to_move_when_the_photo_editor_opens() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let f = start(&dll, |_| {});
        f.player.simulate_viewport(1000.0, 800.0);
        for (extension, make) in [("jpg", jpeg as fn(u8) -> Vec<u8>), ("tif", tiff)] {
            for orientation in 1..=8u8 {
                let name = format!("o{orientation}.{extension}");
                open_wait(&f, &write(dir.path(), &name, &make(orientation)));
                let ready = f.rec.edit_ready.lock().unwrap().len();
                let start = f.player.edit_begin().unwrap();
                assert_eq!(start.size, (WIDTH as u32, HEIGHT as u32), "{name}");
                wait_for(20, "the picture read", || {
                    f.rec.edit_ready.lock().unwrap().len() > ready
                });
                wait_for(10, "the hooks", || {
                    prop(&f, "glsl-shader-opts").contains("edit_move=")
                });
                let options = prop(&f, "glsl-shader-opts");
                assert!(options.contains("edit_move=0"), "{name}: {options}");
                assert_eq!(prop(&f, "keepaspect"), "yes", "{name}");
                f.player.edit_end().unwrap();
            }
        }
        f.player.shutdown();
    });
}
