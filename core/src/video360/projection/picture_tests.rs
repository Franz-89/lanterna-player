//! Panorama pictures: the XMP of Google's photo format, the `.insp` photo of an Insta360 camera and
//! which picture files are looked at.

use super::*;
use crate::video360::insta360::tests::{X3, metadata, record, with_trailer};
use std::path::PathBuf;

const GPANO: &str = "http://ns.google.com/photos/1.0/panorama/";

/// A packet with the properties as attributes of one description.
fn attrs(props: &[(&str, &str)]) -> String {
    let body: String = props
        .iter()
        .map(|(k, v)| format!(" GPano:{k}=\"{v}\""))
        .collect();
    format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description rdf:about=\"\" xmlns:GPano=\"{GPANO}\"{body}/></rdf:RDF></x:xmpmeta>"
    )
}

const EQUI: (&str, &str) = ("ProjectionType", "equirectangular");

/// A crop of a 8000 x 4000 panorama.
fn crop(w: u32, h: u32, left: u32, top: u32) -> Vec<(&'static str, String)> {
    vec![
        ("FullPanoWidthPixels", "8000".into()),
        ("FullPanoHeightPixels", "4000".into()),
        ("CroppedAreaImageWidthPixels", w.to_string()),
        ("CroppedAreaImageHeightPixels", h.to_string()),
        ("CroppedAreaLeftPixels", left.to_string()),
        ("CroppedAreaTopPixels", top.to_string()),
    ]
}

fn parse(props: &[(&str, &str)], picture: Option<(u32, u32)>) -> Option<Projection> {
    xmp::parse_gpano(&attrs(props), picture)
}

fn parse_crop(
    extra: &[(&str, &str)],
    crop: &[(&str, String)],
    picture: Option<(u32, u32)>,
) -> Option<Projection> {
    let mut props = vec![EQUI];
    props.extend_from_slice(extra);
    props.extend(crop.iter().map(|(k, v)| (*k, v.as_str())));
    parse(&props, picture)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn a_full_panorama_is_the_whole_sphere_in_front() {
    for props in [
        vec![EQUI],
        vec![EQUI, ("UsePanoramaViewer", "True")],
        // Another case.
        vec![("ProjectionType", "Equirectangular")],
    ] {
        let p = parse(&props, Some((8000, 4000))).expect("panorama");
        assert_eq!(p.kind, ProjectionKind::Equirectangular);
        assert_eq!(p.source, ProjectionSource::Metadata);
        assert_eq!((p.coverage_h, p.coverage_v), (360.0, 180.0));
        assert_eq!((p.center_h, p.center_v), (0.0, 0.0));
        assert_eq!((p.yaw, p.pitch, p.roll), (0.0, 0.0, 0.0));
        assert_eq!(p.level, None);
        assert!(p.covers_sphere() && !p.can_level());
    }
    let whole = parse_crop(&[], &crop(8000, 4000, 0, 0), Some((8000, 4000))).unwrap();
    assert_eq!(
        (whole.coverage_h, whole.center_h, whole.center_v),
        (360.0, 0.0, 0.0)
    );
}

#[test]
fn properties_are_read_as_elements_under_any_prefix() {
    let xml = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description xmlns:pano='{GPANO}'>\
         <pano:ProjectionType>equirectangular</pano:ProjectionType>\
         <pano:FullPanoWidthPixels>8000</pano:FullPanoWidthPixels>\
         <pano:FullPanoHeightPixels>4000</pano:FullPanoHeightPixels>\
         <pano:CroppedAreaImageWidthPixels>4000</pano:CroppedAreaImageWidthPixels>\
         <pano:CroppedAreaImageHeightPixels>2000</pano:CroppedAreaImageHeightPixels>\
         <pano:CroppedAreaLeftPixels>2000</pano:CroppedAreaLeftPixels>\
         <pano:CroppedAreaTopPixels>1000</pano:CroppedAreaTopPixels>\
         </rdf:Description></rdf:RDF></x:xmpmeta>"
    );
    let p = xmp::parse_gpano(&xml, None).expect("panorama");
    assert_eq!((p.coverage_h, p.coverage_v), (180.0, 90.0));
    assert_eq!((p.center_h, p.center_v), (0.0, 0.0));
    // An attribute in single quotes, with spaces round the equals sign.
    let spaced = attrs(&[EQUI]).replace(
        "GPano:ProjectionType=\"equirectangular\"",
        "GPano:ProjectionType = 'equirectangular'",
    );
    assert!(xmp::parse_gpano(&spaced, None).is_some());
}

#[test]
fn a_crop_off_the_middle_knows_where_it_is_on_the_sphere() {
    // The right of the middle by 45 degrees (3000 + 2000 of 8000 pixels is 0.625 of the width) and
    // up by 45 degrees (500 + 500 of 4000 pixels is a quarter of the height).
    let p = parse_crop(&[], &crop(4000, 1000, 3000, 500), Some((4000, 1000))).unwrap();
    assert!(
        near(p.coverage_h, 180.0) && near(p.coverage_v, 45.0),
        "{p:?}"
    );
    assert!(near(p.center_h, 45.0) && near(p.center_v, 45.0), "{p:?}");
    assert!(!p.covers_sphere());
    // Without an initial view the first one is the middle of the picture.
    assert!(near(p.yaw, 45.0) && near(p.pitch, 45.0) && p.roll == 0.0);
    // Down and to the left.
    let q = parse_crop(&[], &crop(2000, 500, 0, 3500), None).unwrap();
    assert!(
        near(q.center_h, -135.0) && near(q.center_v, -78.75),
        "{q:?}"
    );
    // A crop one pixel too large for the rounding of the sizes is still a crop.
    assert!(parse_crop(&[], &crop(8001, 4001, 0, 0), None).is_some());
}

#[test]
fn the_initial_view_is_relative_to_the_pose_heading() {
    let p = parse_crop(
        &[
            ("InitialViewHeadingDegrees", "100"),
            ("PoseHeadingDegrees", "30"),
            ("InitialViewPitchDegrees", "-12.5"),
            ("InitialViewRollDegrees", "3"),
        ],
        &crop(4000, 1000, 3000, 500),
        None,
    )
    .unwrap();
    assert_eq!((p.yaw, p.pitch, p.roll), (70.0, -12.5, 3.0));
    // The picture does not move with the view: its place stays.
    assert!(near(p.center_h, 45.0));
    // A heading alone means the pose heading is 0.
    let q = parse(&[EQUI, ("InitialViewHeadingDegrees", "100")], None).unwrap();
    assert_eq!(q.yaw, 100.0);
    // No heading: the pose heading is not the view.
    let r = parse(&[EQUI, ("PoseHeadingDegrees", "30")], None).unwrap();
    assert_eq!(r.yaw, 0.0);
}

#[test]
fn nonsense_sizes_give_the_full_sphere_of_a_two_to_one_picture_else_nothing() {
    let wide = Some((6000, 3000));
    let square = Some((3000, 3000));
    for bad in [
        crop(9000, 4000, 0, 0),
        crop(8000, 5000, 0, 0),
        crop(4000, 2000, 6000, 0),
        crop(0, 2000, 0, 0),
        // Too small to be a view of a sphere.
        crop(100, 2000, 0, 0),
    ] {
        let full = parse_crop(&[], &bad, wide).unwrap_or_else(|| panic!("{bad:?}"));
        assert_eq!(
            (full.coverage_h, full.coverage_v),
            (360.0, 180.0),
            "{bad:?}"
        );
        assert_eq!((full.center_h, full.center_v), (0.0, 0.0));
        assert!(
            parse_crop(&[], &bad, None).is_some(),
            "unknown size: {bad:?}"
        );
        assert_eq!(parse_crop(&[], &bad, square), None, "{bad:?}");
    }
    let mut negative = crop(4000, 2000, 0, 0);
    negative[0].1 = "-8000".into();
    assert_eq!(parse_crop(&[], &negative, square), None);
    let mut text = crop(4000, 2000, 0, 0);
    text[2].1 = "wide".into();
    // Unreadable is as missing: the whole sphere.
    assert_eq!(
        parse_crop(&[], &text, square).map(|p| p.coverage_h),
        Some(360.0)
    );
    let mut infinite = crop(4000, 2000, 0, 0);
    infinite[1].1 = "inf".into();
    assert_eq!(
        parse_crop(&[], &infinite, square).map(|p| p.coverage_h),
        Some(360.0)
    );
}

#[test]
fn what_is_not_an_equirectangular_panorama_is_nothing() {
    let wide = Some((8000, 4000));
    assert_eq!(parse(&[("ProjectionType", "cylindrical")], wide), None);
    assert_eq!(parse(&[], wide), None);
    assert_eq!(parse(&[EQUI, ("UsePanoramaViewer", "False")], wide), None);
    assert_eq!(parse(&[EQUI, ("UsePanoramaViewer", "false")], wide), None);
    for garbage in [
        "",
        "not xml at all",
        "<<<>>>",
        "GPano:ProjectionType=\"equirectangular",
        "\u{0}\u{1}",
    ] {
        assert_eq!(xmp::parse_gpano(garbage, wide), None, "{garbage:?}");
    }
    // The video format's properties are not this one's.
    let video = "<rdf:SphericalVideo xmlns:GSpherical=\"http://ns.google.com/videos/1.0/spherical/\">\
                 <GSpherical:Spherical>true</GSpherical:Spherical>\
                 <GSpherical:ProjectionType>equirectangular</GSpherical:ProjectionType></rdf:SphericalVideo>";
    assert_eq!(xmp::parse_gpano(video, wide), None);
}

/// Where the direction `d` (x right, y up, z ahead) of the world goes in the picture of a camera
/// held as `level` says: the picture's longitude and latitude, degrees.
fn in_picture(level: Rotation, d: [f64; 3]) -> (f64, f64) {
    let c = level.map(|row| row[0] * d[0] + row[1] * d[1] + row[2] * d[2]);
    (c[0].atan2(c[2]).to_degrees(), c[1].asin().to_degrees())
}

fn pose(pitch: f64, roll: f64) -> Option<Rotation> {
    let (pitch, roll) = (pitch.to_string(), roll.to_string());
    parse(
        &[
            EQUI,
            ("PosePitchDegrees", pitch.as_str()),
            ("PoseRollDegrees", roll.as_str()),
        ],
        None,
    )
    .unwrap()
    .level
}

#[test]
fn a_camera_pitched_up_sees_the_horizon_below_the_middle() {
    for p in [5.0, 20.0, -30.0, 60.0] {
        let level = pose(p, 0.0).expect("pose");
        // The horizon straight ahead lands p degrees below the middle of the picture.
        let (lon, lat) = in_picture(level, [0.0, 0.0, 1.0]);
        assert!(near(lon, 0.0) && near(lat, -p), "pitch {p}: {lon} {lat}");
        // The zenith, p degrees short of the top of the picture, is in front of the camera when it
        // looks up, behind it when it looks down.
        let (lon, lat) = in_picture(level, [0.0, 1.0, 0.0]);
        assert!(near(lat, 90.0 - p.abs()), "pitch {p}: {lat}");
        assert!(
            near(lon, if p > 0.0 { 0.0 } else { 180.0 }),
            "pitch {p}: {lon}"
        );
    }
}

#[test]
fn as_the_roll_increases_the_horizon_turns_counterclockwise_in_the_picture() {
    for r in [4.0, 15.0, -25.0, 80.0] {
        let level = pose(0.0, r).expect("pose");
        // Two points of the world horizon, left and right of the middle, in the picture plane
        // (x right, y up, seen from the camera): the line through them is turned by r.
        let flat = |d: [f64; 3]| {
            let c = level.map(|row| row[0] * d[0] + row[1] * d[1] + row[2] * d[2]);
            (c[0] / c[2], c[1] / c[2])
        };
        let (left, right) = (flat([-0.1, 0.0, 1.0]), flat([0.1, 0.0, 1.0]));
        let turn = (right.1 - left.1).atan2(right.0 - left.0).to_degrees();
        assert!(near(turn, r), "roll {r}: horizon turned by {turn}");
    }
}

#[test]
fn a_pose_is_a_rotation_and_a_level_camera_has_none() {
    assert_eq!(pose(0.0, 0.0), None);
    assert_eq!(parse(&[EQUI], None).unwrap().level, None);
    let level = pose(17.0, -31.0).expect("pose");
    for i in 0..3 {
        for j in 0..3 {
            let dot: f64 = (0..3).map(|k| level[i][k] * level[j][k]).sum();
            assert!(near(dot, if i == j { 1.0 } else { 0.0 }), "{level:?}");
        }
    }
    let det = level[0][0] * (level[1][1] * level[2][2] - level[1][2] * level[2][1])
        - level[0][1] * (level[1][0] * level[2][2] - level[1][2] * level[2][0])
        + level[0][2] * (level[1][0] * level[2][1] - level[1][1] * level[2][0]);
    assert!(near(det, 1.0));
    // The setting that applies it asks the projection.
    let p = parse(&[EQUI, ("PosePitchDegrees", "10")], None).unwrap();
    assert!(p.can_level());
    assert_eq!(crate::video360::view360::level_rotation(&p, true), p.level);
    assert_eq!(crate::video360::view360::level_rotation(&p, false), None);
}

// ---- files ---------------------------------------------------------------------------------

/// The start of a JPEG file: an optional XMP segment, a frame header of `size` and a scan.
fn jpeg(size: (u16, u16), xmp: Option<&str>) -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8];
    if let Some(xmp) = xmp {
        let payload = [&b"http://ns.adobe.com/xap/1.0/\0"[..], xmp.as_bytes()].concat();
        b.extend_from_slice(&[0xFF, 0xE1]);
        b.extend_from_slice(&(payload.len() as u16 + 2).to_be_bytes());
        b.extend_from_slice(&payload);
    }
    // SOF0: length 11, 8 bits, height, width, one component.
    b.extend_from_slice(&[0xFF, 0xC0, 0, 11, 8]);
    b.extend_from_slice(&size.1.to_be_bytes());
    b.extend_from_slice(&size.0.to_be_bytes());
    b.extend_from_slice(&[1, 1, 0x11, 0]);
    b.extend_from_slice(&[0xFF, 0xDA, 0, 4, 0, 0, 0x12, 0x34, 0xFF, 0xD9]);
    b
}

fn file(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn a_jpeg_with_panorama_metadata_is_detected_from_its_xmp() {
    let dir = tempfile::tempdir().unwrap();
    let xmp = attrs(&[EQUI, ("PosePitchDegrees", "12")]);
    for name in ["pano.jpg", "PANO.JPEG"] {
        let p = detect(&file(&dir, name, &jpeg((8000, 4000), Some(&xmp)))).expect(name);
        assert_eq!(p.kind, ProjectionKind::Equirectangular);
        assert!(p.can_level());
    }
    // The size of the picture settles nonsense in the packet: 2:1 is a sphere, else nothing.
    let nonsense = attrs(&[
        EQUI,
        ("FullPanoWidthPixels", "0"),
        ("FullPanoHeightPixels", "0"),
        ("CroppedAreaImageWidthPixels", "1"),
        ("CroppedAreaImageHeightPixels", "1"),
    ]);
    assert!(detect(&file(&dir, "a.jpg", &jpeg((6000, 3000), Some(&nonsense)))).is_some());
    assert!(detect(&file(&dir, "b.jpg", &jpeg((3000, 3000), Some(&nonsense)))).is_none());
    // An ordinary photo, a damaged file and a missing one are not panoramas.
    assert_eq!(
        detect(&file(&dir, "photo.jpg", &jpeg((8000, 4000), None))),
        None
    );
    assert_eq!(
        detect(&file(&dir, "damaged.jpg", &jpeg((8, 4), Some(&xmp))[..30])),
        None
    );
    assert_eq!(detect(&dir.path().join("missing.jpg")), None);
}

#[test]
fn only_pictures_that_can_hold_xmp_are_looked_at() {
    for name in [
        "a.jpg", "a.JPEG", "a.jfif", "a.png", "a.webp", "a.avif", "a.heic", "a.tif", "a.jxl",
        "a.cr3", "a.dng", "a.insp",
    ] {
        assert!(applies_to(Path::new(name)), "{name}");
    }
    for name in [
        "a.bmp", "a.gif", "a.ico", "a.svg", "a.txt", "a", "a.mp3", "jpg",
    ] {
        assert!(!applies_to(Path::new(name)), "{name}");
    }
    // Looked at by name only: a missing file with another extension costs no disk access.
    assert_eq!(detect(Path::new("Z:/nowhere/a.bmp")), None);
    // Videos are as before, and an `.insp` is no Insta360 video file.
    assert!(applies_to(Path::new("a.mp4")) && applies_to(Path::new("a.insv")));
    assert!(!insta360::is_insta360_name(Path::new("a.insp")));
}

/// A photo of the camera: two circles in a JPEG, ending with the camera's trailer.
fn insp(size: (u16, u16), xmp: Option<&str>, trailer: bool) -> Vec<u8> {
    let picture = jpeg(size, xmp);
    if trailer {
        with_trailer(&picture, &[record(1, 1, &metadata("Insta360 X3", X3))], 3)
    } else {
        picture
    }
}

#[test]
fn an_insp_photo_is_two_fisheye_circles_with_the_calibration_of_its_trailer() {
    let dir = tempfile::tempdir().unwrap();
    let calibration = insta360::parse_calibration(X3).expect("calibration");
    let expected = DualFisheye::from_calibration(Some("Insta360 X3"), &calibration);
    for name in ["IMG_1.insp", "IMG_2.INSP"] {
        let p = detect(&file(&dir, name, &insp((11904, 5952), None, true))).expect(name);
        assert_eq!(p.kind, ProjectionKind::DualFisheye);
        assert_eq!(p.source, ProjectionSource::Metadata);
        assert_eq!(p.lenses, Some(expected));
        assert!(p.covers_sphere() && p.is_360());
    }
    // Without a trailer the nominal lenses; a shape near 2:1 is enough.
    let bare = detect(&file(&dir, "bare.insp", &insp((3840, 1920), None, false))).unwrap();
    assert_eq!(bare.lenses, Some(DualFisheye::nominal(200.0)));
    assert!(detect(&file(&dir, "near.insp", &insp((3900, 1920), None, false))).is_some());
    // Not shaped like two circles side by side: not shown as a sphere.
    assert_eq!(
        detect(&file(&dir, "square.insp", &insp((3000, 3000), None, true))),
        None
    );
    assert_eq!(
        detect(&file(&dir, "tall.insp", &insp((1920, 3840), None, true))),
        None
    );
    // A damaged file, a missing one.
    assert_eq!(
        detect(&file(&dir, "damaged.insp", &[0xFF, 0xD8, 0xFF])),
        None
    );
    assert_eq!(detect(&dir.path().join("missing.insp")), None);
    // The same photo under another name is an ordinary picture.
    assert_eq!(
        detect(&file(&dir, "IMG_1.jpg", &insp((11904, 5952), None, true))),
        None
    );
}

#[test]
fn a_stitched_export_named_insp_is_described_by_its_own_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let xmp = attrs(&[EQUI]);
    let p = detect(&file(
        &dir,
        "stitched.insp",
        &insp((8000, 4000), Some(&xmp), true),
    ))
    .unwrap();
    assert_eq!(p.kind, ProjectionKind::Equirectangular);
    assert_eq!(p.lenses, None);
    // It wins also when the shape is not two circles'.
    let q = detect(&file(
        &dir,
        "tall.insp",
        &insp((3000, 3000), Some(&xmp), true),
    ))
    .unwrap();
    assert_eq!(q.kind, ProjectionKind::Equirectangular);
}
