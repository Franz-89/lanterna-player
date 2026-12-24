use std::path::{Path, PathBuf};
use std::time::Instant;

use super::*;
use crate::image::convert::{raw_first, raw_full};
use crate::image::format::{ImageFormat, format_of_path};
use crate::image::prepare::{prepare, prepare_developed};
use crate::image::sniff::sniff;

/// The folder of real camera files, when the machine has one.
fn samples() -> Option<Vec<PathBuf>> {
    let dir = std::env::var_os("LANTERNA_RAW_SAMPLES").map(PathBuf::from)?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| format_of_path(p) == Some(ImageFormat::Raw))
        .collect();
    files.sort();
    if files.is_empty() {
        return None;
    }
    Some(files)
}

fn skipped() {
    eprintln!("SKIPPED: LANTERNA_RAW_SAMPLES does not name a folder of camera files");
}

fn segment(code: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, code];
    out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// A JPEG that only parses: header, one scan of nonsense, EOI.
fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut frame = vec![8];
    frame.extend_from_slice(&height.to_be_bytes());
    frame.extend_from_slice(&width.to_be_bytes());
    frame.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
    let mut out = vec![0xFF, 0xD8];
    out.extend_from_slice(&segment(0xC0, &frame));
    out.extend_from_slice(&segment(0xDA, &[1, 1, 0, 0, 63, 0]));
    out.extend_from_slice(&[0x12, 0x34, 0xFF, 0xD9]);
    out
}

#[test]
fn an_embedded_picture_is_the_picture_from_sixty_percent_of_the_sensor() {
    assert!(is_whole(3000, 5000));
    assert!(is_whole(3001, 5000));
    assert!(!is_whole(2999, 5000));
    assert!(is_whole(6000, 6000));
    assert!(!is_whole(640, 3880));
    assert!(is_whole(3200, 4608));
    assert!(!is_whole(1920, 5184));
}

#[test]
fn a_camera_file_rawler_cannot_read_still_shows_its_embedded_picture() {
    let dir = tempfile::tempdir().unwrap();
    let embedded = jpeg(2000, 1500);
    let mut file = b"II*\0\x08\0\0\0\0\0\0\0".to_vec();
    file.extend_from_slice(&[0xAB; 300]);
    file.extend_from_slice(&jpeg(160, 120));
    file.extend_from_slice(&embedded);
    let source = dir.path().join("unknown.nef");
    std::fs::write(&source, &file).unwrap();
    let out = dir.path().join("first.jpg");
    assert_eq!(first(&source, &out).unwrap(), Made::Picture);
    assert_eq!(std::fs::read(&out).unwrap(), embedded);
    assert!(full(&source, &dir.path().join("full.png")).is_err());

    // Only thumbnails, and nothing rawler can develop: no picture at all.
    let thumbs = dir.path().join("thumbs.nef");
    std::fs::write(&thumbs, [b"II*\0".as_slice(), &jpeg(160, 120)].concat()).unwrap();
    assert!(first(&thumbs, &dir.path().join("none.png")).is_err());
    let empty = dir.path().join("empty.nef");
    std::fs::write(&empty, b"").unwrap();
    assert!(first(&empty, &dir.path().join("none.png")).is_err());
}

/// macOS opens files from a dispatch queue, whose threads have 512 KiB of stack: rawler needs more.
#[test]
fn a_camera_file_opens_from_a_thread_with_a_small_stack() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("unknown.nef");
    std::fs::write(&source, [b"II*\0".as_slice(), &jpeg(2000, 1500)].concat()).unwrap();
    let out = dir.path().join("first.jpg");
    let full = dir.path().join("full.png");
    std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(move || {
            assert_eq!(raw_first(&source, &out).unwrap(), Made::Picture);
            assert!(raw_full(&source, &full).is_err());
        })
        .unwrap()
        .join()
        .unwrap();
}

fn png_size(path: &Path) -> (u32, u32) {
    let reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
        .read_info()
        .unwrap();
    (reader.info().width, reader.info().height)
}

fn png_pixels(path: &Path) -> (u32, u32, Vec<u8>) {
    let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
        .read_info()
        .unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    data.truncate(info.buffer_size());
    (info.width, info.height, data)
}

/// Mean of each channel of a picture, after reducing it to 32 x 32 pixels, in `0..=255`.
fn mean_rgb(image: &image::RgbImage) -> [f64; 3] {
    let small = image::imageops::resize(image, 32, 32, image::imageops::FilterType::Triangle);
    let mut sum = [0f64; 3];
    for px in small.pixels() {
        for c in 0..3 {
            sum[c] += f64::from(px[c]);
        }
    }
    sum.map(|v| v / (32.0 * 32.0))
}

/// `image` without the black bars around it (rows and columns of nothing but black).
fn without_bars(image: image::RgbImage) -> image::RgbImage {
    let dark = |px: &image::Rgb<u8>| px.0.iter().all(|&v| v <= 10);
    let (w, h) = image.dimensions();
    let row = |y: u32| (0..w).all(|x| dark(image.get_pixel(x, y)));
    let column = |x: u32| (0..h).all(|y| dark(image.get_pixel(x, y)));
    let top = (0..h).take_while(|&y| row(y)).count() as u32;
    let bottom = (0..h - top).take_while(|&i| row(h - 1 - i)).count() as u32;
    let left = (0..w).take_while(|&x| column(x)).count() as u32;
    let right = (0..w - left).take_while(|&i| column(w - 1 - i)).count() as u32;
    image::imageops::crop_imm(&image, left, top, w - left - right, h - top - bottom).to_image()
}

/// `image` turned upright by EXIF `orientation`.
fn upright(image: image::RgbImage, orientation: u8) -> image::RgbImage {
    use image::imageops::{flip_horizontal, flip_vertical, rotate90, rotate180, rotate270};
    match orientation {
        2 => flip_horizontal(&image),
        3 => rotate180(&image),
        4 => flip_vertical(&image),
        5 => flip_horizontal(&rotate90(&image)),
        6 => rotate90(&image),
        7 => flip_horizontal(&rotate270(&image)),
        8 => rotate270(&image),
        _ => image,
    }
}

fn save_600(image: image::RgbImage, orientation: u8, path: &Path) {
    let image = upright(image, orientation);
    let scale = 600.0 / f64::from(image.width().max(image.height()));
    let small = image::imageops::resize(
        &image,
        ((f64::from(image.width()) * scale).round() as u32).max(1),
        ((f64::from(image.height()) * scale).round() as u32).max(1),
        image::imageops::FilterType::Triangle,
    );
    let mut writer = PngWriter::create(
        path,
        PngSpec {
            width: small.width(),
            height: small.height(),
            color: png::ColorType::Rgb,
            depth: png::BitDepth::Eight,
            profile: ColorProfile::None,
            exif: None,
            animation: None,
        },
    )
    .unwrap();
    writer.write_frame(small.as_raw(), None).unwrap();
    writer.finish().unwrap();
}

#[test]
fn real_camera_files_open_and_develop_with_the_colours_of_their_embedded_picture() {
    let Some(files) = samples() else {
        return skipped();
    };
    let report = std::env::var_os("LANTERNA_RAW_OUT").map(PathBuf::from);
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let sniffed = sniff(&file).unwrap_or_else(|| panic!("{name}: not sniffed"));
        assert_eq!(sniffed.format, ImageFormat::Raw, "{name}");

        let cache = tempfile::tempdir().unwrap();
        let began = Instant::now();
        let first = prepare(&file, sniffed, cache.path()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let first_time = began.elapsed();
        assert_eq!(first.sniffed.format, ImageFormat::Raw, "{name}");
        let bytes = std::fs::read(&file).unwrap();
        let embedded = embedded::largest(&bytes);
        let camera =
            open(&Arc::new(bytes.clone()), &file).unwrap_or_else(|e| panic!("{name}: {e}"));
        let first_name = first
            .file
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let branch = if first_name.ends_with("-full.png") {
            "developed at once"
        } else if first.sensor.is_some() {
            "preview, then developed"
        } else {
            "embedded picture"
        };

        let developed_time = {
            let began = Instant::now();
            let out = cache.path().join("developed.png");
            full(&file, &out).unwrap_or_else(|e| panic!("{name}: development: {e}"));
            let time = began.elapsed();

            // The developed picture has the size the first one stands for.
            assert_eq!(png_size(&out), camera.sensor, "{name}");
            if let Some(sensor) = first.sensor {
                assert_eq!(sensor, camera.sensor, "{name}");
            }
            if let Some(found) = embedded
                .as_ref()
                .filter(|e| e.long_side() >= MIN_PICTURE_SIDE)
            {
                // The colours are close to the camera's own picture.
                let (w, h, rgb) = png_pixels(&out);
                let developed = image::RgbImage::from_raw(w, h, rgb).unwrap();
                let camera_picture = image::load_from_memory_with_format(
                    &bytes[found.range.clone()],
                    image::ImageFormat::Jpeg,
                )
                .unwrap()
                .into_rgb8();
                let (a, b) = (
                    mean_rgb(&developed),
                    mean_rgb(&without_bars(camera_picture.clone())),
                );
                for c in 0..3 {
                    assert!(
                        (a[c] - b[c]).abs() <= 12.0,
                        "{name}: channel {c} developed {:.1} embedded {:.1}",
                        a[c],
                        b[c]
                    );
                }
                if let Some(dir) = &report {
                    let orientation = found.orientation.unwrap_or(camera.orientation);
                    save_600(
                        developed,
                        orientation,
                        &dir.join(format!("{name}.developed.png")),
                    );
                    save_600(
                        camera_picture,
                        orientation,
                        &dir.join(format!("{name}.embedded.png")),
                    );
                }
            } else if let Some(dir) = &report {
                let (w, h, rgb) = png_pixels(&out);
                let developed = image::RgbImage::from_raw(w, h, rgb).unwrap();
                save_600(
                    developed,
                    camera.orientation,
                    &dir.join(format!("{name}.developed.png")),
                );
            }
            time
        };

        // After the development the next open finds it first.
        let developed = prepare_developed(&file, sniffed, cache.path()).unwrap();
        assert_eq!(developed.sniffed.format, ImageFormat::Raw, "{name}");
        let again = prepare(&file, sniffed, cache.path()).unwrap();
        assert_eq!(again.file, developed.file, "{name}");
        assert_eq!(again.sensor, None, "{name}");
        assert_eq!(png_size(&again.file), camera.sensor, "{name}");

        println!(
            "{name}: {branch}; embedded {:?}; sensor {:?}; orientation {}; first {first_time:?}, developed {developed_time:?}",
            embedded.as_ref().map(|e| (e.width, e.height)),
            camera.sensor,
            camera.orientation,
        );
    }
}

#[test]
fn the_bars_around_a_preview_of_another_shape_are_cut() {
    // 3:2 inside 4:3 and 16:9 inside 4:3 have bars above and below, 4:3 inside 3:2 at the sides.
    assert_eq!(
        inside_bars((640, 480), (3880, 2600)),
        Some((0, 25, 640, 429))
    );
    assert_eq!(
        inside_bars((640, 480), (6000, 3375)),
        Some((0, 60, 640, 360))
    );
    assert_eq!(
        inside_bars((1620, 1080), (4000, 3000)),
        Some((90, 0, 1440, 1080))
    );
    // The same shape but for rounding, and a preview already turned upright, stay as they are.
    assert_eq!(inside_bars((1536, 1024), (3504, 2336)), None);
    assert_eq!(inside_bars((640, 424), (6000, 4000)), None);
    assert_eq!(inside_bars((480, 640), (6000, 4000)), None);
}
