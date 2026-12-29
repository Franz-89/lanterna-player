use super::{PictureReader, jpeg, put, running};
use crate::convert::{Choice, Format, Loss, Quality, Size};
use crate::image::{
    export::{Encoders, write},
    meta,
};
use crate::video360::insta360::tests::{X3, metadata, record, with_trailer};
use crate::video360::projection::{self, ProjectionKind};
use crate::video360::test_support::camera_sample_root;

fn insp(xmp: &str) -> Vec<u8> {
    let jpeg = jpeg(642, 321);
    let exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x02\
        \x01\x0f\0\x02\0\0\0\x04Cam\0\
        \x01\x12\0\x03\0\0\0\x01\0\x01\0\0\0\0\0\0";
    let exif_length = ((exif.len() + 2) as u16).to_be_bytes();
    let payload = [b"http://ns.adobe.com/xap/1.0/\0".as_slice(), xmp.as_bytes()].concat();
    let length = ((payload.len() + 2) as u16).to_be_bytes();
    let jpeg = [
        &jpeg[..2],
        &[0xff, 0xe1],
        &exif_length,
        exif,
        &[0xff, 0xe1],
        &length,
        &payload,
        &jpeg[2..],
    ]
    .concat();
    with_trailer(&jpeg, &[record(1, 1, &metadata("Insta360 X3", X3))], 3)
}

fn assert_sphere(path: &std::path::Path, width: u32, height: u32) {
    let projection = projection::detect(path).unwrap();
    assert_eq!(projection.kind, ProjectionKind::Equirectangular);
    assert_eq!(
        (projection.coverage_h, projection.coverage_v),
        (360.0, 180.0)
    );
    assert_eq!(
        (projection.yaw, projection.pitch, projection.roll),
        (0.0, 0.0, 0.0)
    );
    assert_eq!(projection.level, None);
    let meta = meta::read(path);
    if let Some(size) = meta.size {
        assert_eq!(size, (width, height));
    }
    let [packet] = meta.xmp.as_slice() else {
        panic!("expected one XMP packet, got {:?}", meta.xmp)
    };
    for (name, value) in [
        ("ProjectionType", "equirectangular".into()),
        ("UsePanoramaViewer", "True".into()),
        ("FullPanoWidthPixels", width.to_string()),
        ("FullPanoHeightPixels", height.to_string()),
        ("CroppedAreaImageWidthPixels", width.to_string()),
        ("CroppedAreaImageHeightPixels", height.to_string()),
        ("CroppedAreaLeftPixels", "0".into()),
        ("CroppedAreaTopPixels", "0".into()),
    ] {
        assert!(
            packet.contains(&format!("GPano:{name}=\"{value}\"")),
            "{packet}"
        );
    }
}

#[test]
fn fisheye_photo_is_unrolled_before_shrinking_and_marked_in_xmp() {
    let dir = tempfile::tempdir().unwrap();
    let camera_packet = super::super::metadata::panorama_xmp((642, 321))
        .replace("equirectangular", "dual-fisheye")
        .replace("True", "False");
    let source = put(dir.path(), "two-lenses.insp", &insp(&camera_packet));
    assert_eq!(
        projection::detect(&source).unwrap().kind,
        ProjectionKind::DualFisheye
    );
    let stop = running();
    let mut reader = PictureReader::new(None, dir.path());
    let full = reader.read(&source, &stop).unwrap();
    assert_eq!((full.pixels.width(), full.pixels.height()), (640, 320));
    let picture = reader
        .read_sized(&source, Size::Custom(320), &stop)
        .unwrap();
    assert!(picture.unrolled && picture.exif.is_some());
    assert_eq!(
        (picture.pixels.width(), picture.pixels.height()),
        (320, 160)
    );
    for (format, name) in [
        (Format::Jpg, "sphere.jpg"),
        (Format::Png, "sphere.png"),
        (Format::WebP, "sphere.webp"),
        (Format::Tiff, "sphere.tiff"),
        (Format::Bmp, "sphere.bmp"),
    ] {
        let output = dir.path().join(name);
        let lost = write(
            &picture,
            Choice {
                format,
                quality: Quality::High,
                size: Size::Original,
            },
            &Encoders::default(),
            &output,
            &stop,
        )
        .unwrap();
        if format == Format::Bmp {
            assert!(lost.contains(&Loss::Spherical));
            assert!(projection::detect(&output).is_none());
        } else {
            assert!(!lost.contains(&Loss::Spherical));
            assert_eq!(
                meta::read(&output).exif.make.as_deref(),
                Some("Cam"),
                "{format:?}"
            );
            assert_sphere(&output, 320, 160);
        }
    }
}

#[test]
fn stitched_insp_keeps_the_decoded_pixels_and_its_own_xmp() {
    let dir = tempfile::tempdir().unwrap();
    let packet = super::super::metadata::panorama_xmp((642, 321));
    let bytes = insp(&packet);
    let source = put(dir.path(), "stitched.insp", &bytes);
    let plain = put(dir.path(), "stitched.jpg", &bytes);
    let mut reader = PictureReader::new(None, dir.path());
    let picture = reader.read(&source, &running()).unwrap();
    let expected = reader.read(&plain, &running()).unwrap();
    assert!(!picture.unrolled);
    assert_eq!(picture.pixels, expected.pixels);
    assert_eq!(picture.xmp, expected.xmp);
}

#[test]
fn unrolls_a_real_insp_when_a_camera_sample_is_available() {
    let root = camera_sample_root();
    let source = [root.join("INSP"), root.clone()]
        .into_iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("insp"))
        })
        .find(|p| projection::detect(p).is_some_and(|p| p.kind == ProjectionKind::DualFisheye));
    let Some(source) = source else {
        println!("SKIPPED: no dual-fisheye INSP in {}", root.display());
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut reader = PictureReader::new(None, dir.path());
    let stop = running();
    let picture = reader
        .read_sized(&source, Size::Custom(640), &stop)
        .unwrap();
    assert!(picture.unrolled);
    let output = dir.path().join("camera.jpg");
    write(
        &picture,
        Choice {
            format: Format::Jpg,
            quality: Quality::High,
            size: Size::Original,
        },
        &Encoders::default(),
        &output,
        &stop,
    )
    .unwrap();
    assert_sphere(&output, 640, 320);
}
