use super::*;
use crate::common::binary::bmff::box_header;
use crate::common::binary::ebml::*;
use crate::video360::test_support::{
    camera_sample_root, existing_camera_sample, mp4_box as bx, mp4_full_box as full,
};
use std::io::Cursor;

fn fx(deg: f64) -> [u8; 4] {
    ((deg * 65536.0) as i32).to_be_bytes()
}

fn sv3d(proj_box: Vec<u8>, pose: (f64, f64, f64)) -> Vec<u8> {
    let prhd = full(b"prhd", &[fx(pose.0), fx(pose.1), fx(pose.2)].concat());
    bx(
        b"sv3d",
        &[
            full(b"svhd", b"test\0"),
            bx(b"proj", &[prhd, proj_box].concat()),
        ]
        .concat(),
    )
}

/// A whole MP4: `ftyp`, an `mdat` of `mdat_len` zero bytes, `moov` last (as ffmpeg writes it) or first.
fn mp4_with_entry(
    entry_children: &[u8],
    handler: &[u8; 4],
    moov_first: bool,
    extra_trak: &[u8],
) -> Vec<u8> {
    let mut entry_body = vec![0u8; 78];
    entry_body.extend_from_slice(entry_children);
    let entry = bx(b"avc1", &entry_body);
    let stsd = full(b"stsd", &[&1u32.to_be_bytes()[..], &entry].concat());
    let stbl = bx(b"stbl", &[full(b"stts", &[0u8; 4]), stsd].concat());
    let minf = bx(b"minf", &[full(b"vmhd", &[0u8; 8]), stbl].concat());
    let hdlr = full(b"hdlr", &[&[0u8; 4][..], handler, &[0u8; 12]].concat());
    let mdia = bx(b"mdia", &[full(b"mdhd", &[0u8; 20]), hdlr, minf].concat());
    let trak = bx(
        b"trak",
        &[full(b"tkhd", &[0u8; 80]), mdia, extra_trak.to_vec()].concat(),
    );
    let moov = bx(b"moov", &[full(b"mvhd", &[0u8; 96]), trak].concat());
    let ftyp = bx(b"ftyp", b"isom\0\0\0\0isom");
    let mdat = bx(b"mdat", &vec![0u8; 50_000]);
    if moov_first {
        [ftyp, moov, mdat].concat()
    } else {
        [ftyp, mdat, moov].concat()
    }
}

fn detect_bytes(b: &[u8]) -> Option<Projection> {
    detect_reader(&mut Cursor::new(b), b.len() as u64)
}

#[test]
fn mp4_box_with_a_64_bit_size_that_overflows_is_rejected_without_panic() {
    let mut huge = vec![0, 0, 0, 1];
    huge.extend_from_slice(b"free");
    huge.extend_from_slice(&u64::MAX.to_be_bytes());
    let ftyp = bx(b"ftyp", b"isom\0\0\0\0isom");
    let b = [ftyp.clone(), huge].concat();
    assert!(detect_bytes(&b).is_none());
    let n = b.len() as u64;
    assert!(box_header(&mut Cursor::new(&b), ftyp.len() as u64, n, n).is_none());
}

#[test]
fn mp4_v2_equirectangular_with_pose_and_stereo() {
    let equi = full(b"equi", &[0u8; 16]);
    let st3d = full(b"st3d", &[1]);
    let entry = [st3d, sv3d(equi, (90.0, -15.5, 3.0))].concat();
    let p = detect_bytes(&mp4_with_entry(&entry, b"vide", false, &[])).expect("detected");
    assert_eq!(p.kind, ProjectionKind::Equirectangular);
    assert_eq!(p.stereo, StereoLayout::TopBottom);
    assert_eq!((p.yaw, p.pitch, p.roll), (90.0, -15.5, 3.0));
    assert_eq!((p.coverage_h, p.coverage_v), (360.0, 180.0));
    assert_eq!(p.source, ProjectionSource::Metadata);
    // Same file with moov first.
    assert_eq!(
        detect_bytes(&mp4_with_entry(&entry, b"vide", true, &[])),
        Some(p)
    );
}

#[test]
fn mp4_v2_vr180_bounds_and_cubemap_and_mesh() {
    // left and right bounds of a quarter each: 180 degrees wide.
    let q = (1u32 << 30).to_be_bytes();
    let equi = full(b"equi", &[&[0u8; 8][..], &q, &q].concat());
    let p = detect_bytes(&mp4_with_entry(
        &sv3d(equi, (0.0, 0.0, 0.0)),
        b"vide",
        false,
        &[],
    ))
    .unwrap();
    assert!((p.coverage_h - 180.0).abs() < 1e-9 && p.coverage_v == 180.0);

    let cbmp = full(b"cbmp", &[0u8; 8]);
    let p = detect_bytes(&mp4_with_entry(
        &sv3d(cbmp, (0.0, 0.0, 0.0)),
        b"vide",
        false,
        &[],
    ))
    .unwrap();
    assert_eq!(p.kind, ProjectionKind::Cubemap);
    assert!(p.is_unsupported() && !p.is_360());

    let mshp = full(b"mshp", &[0u8; 8]);
    let p = detect_bytes(&mp4_with_entry(
        &sv3d(mshp, (0.0, 0.0, 0.0)),
        b"vide",
        false,
        &[],
    ))
    .unwrap();
    assert_eq!(p.kind, ProjectionKind::Mesh);
}

#[test]
fn mp4_without_spherical_boxes_or_audio_track_is_flat() {
    assert_eq!(
        detect_bytes(&mp4_with_entry(&[], b"vide", false, &[])),
        None
    );
    // an audio track carrying the boxes is not a video track
    let equi = full(b"equi", &[0u8; 16]);
    assert_eq!(
        detect_bytes(&mp4_with_entry(
            &sv3d(equi, (0.0, 0.0, 0.0)),
            b"soun",
            false,
            &[]
        )),
        None
    );
    // st3d alone (flat stereo video) is not 360
    assert_eq!(
        detect_bytes(&mp4_with_entry(&full(b"st3d", &[2]), b"vide", false, &[])),
        None
    );
}

fn xmp(extra: &str) -> Vec<u8> {
    let xml = format!(
        "<?xml version=\"1.0\"?><rdf:SphericalVideo xmlns:rdf=\"x\" xmlns:GSpherical=\"y\">\
         <GSpherical:Spherical>true</GSpherical:Spherical>\
         <GSpherical:ProjectionType>equirectangular</GSpherical:ProjectionType>{extra}</rdf:SphericalVideo>"
    );
    bx(b"uuid", &[&V1_UUID[..], xml.as_bytes()].concat())
}

#[test]
fn mp4_google_v1_xmp() {
    let u = xmp("<GSpherical:StereoMode>left-right</GSpherical:StereoMode>\
                 <GSpherical:InitialViewHeadingDegrees>90</GSpherical:InitialViewHeadingDegrees>\
                 <GSpherical:InitialViewPitchDegrees>-10</GSpherical:InitialViewPitchDegrees>");
    let p = detect_bytes(&mp4_with_entry(&[], b"vide", false, &u)).expect("v1");
    assert_eq!(p.kind, ProjectionKind::Equirectangular);
    assert_eq!(p.stereo, StereoLayout::LeftRight);
    assert_eq!((p.yaw, p.pitch, p.roll), (90.0, -10.0, 0.0));
}

#[test]
fn xmp_variants() {
    // attribute style, cropped panorama (half the width and height), not spherical, wrong uuid
    let attr = "<rdf:Description GSpherical:Spherical=\"true\" GSpherical:ProjectionType=\"equirectangular\" \
                GSpherical:FullPanoWidthPixels=\"4000\" GSpherical:CroppedAreaImageWidthPixels=\"2000\" \
                GSpherical:FullPanoHeightPixels=\"2000\" GSpherical:CroppedAreaImageHeightPixels=\"1000\"/>";
    let p = parse_xmp(attr).unwrap();
    assert_eq!((p.coverage_h, p.coverage_v), (180.0, 90.0));
    assert_eq!(
        parse_xmp("<GSpherical:Spherical>false</GSpherical:Spherical>"),
        None
    );
    assert_eq!(parse_xmp("no xmp here"), None);
    assert_eq!(
        parse_xmp_uuid(b"0123456789abcdef<GSpherical:Spherical>true</GSpherical:Spherical>"),
        None
    );
    assert_eq!(parse_xmp_uuid(b"short"), None);
}

#[test]
fn mp4_truncated_and_garbage_never_panic() {
    let equi = full(b"equi", &[0u8; 16]);
    let good = mp4_with_entry(&sv3d(equi, (1.0, 2.0, 3.0)), b"vide", false, &[]);
    assert!(detect_bytes(&good).is_some());
    for cut in (0..good.len())
        .step_by(997)
        .chain(good.len() - 300..good.len())
    {
        let _ = detect_bytes(&good[..cut]); // must not panic; usually None
    }
    // moov cut inside: None
    assert_eq!(detect_bytes(&good[..good.len() - 10]), None);
    // every single-byte corruption of the metadata area stays safe
    let tail = good.len() - 400;
    for i in tail..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 0xFF;
        let _ = detect_bytes(&bad);
    }
    // sizes that point backwards / overflow
    let mut evil = good.clone();
    let moov_at = good.len() - bx(b"moov", &[]).len();
    let _ = moov_at;
    for b in evil.iter_mut().skip(4).step_by(7) {
        *b = 0xFF;
    }
    let _ = detect_bytes(&evil);
    assert_eq!(detect_bytes(&[]), None);
    assert_eq!(detect_bytes(&[0u8; 7]), None);
    assert_eq!(detect_bytes(&vec![0xABu8; 5000]), None);
    let mut zero_sized = bx(b"ftyp", b"isom");
    zero_sized.extend_from_slice(&[0, 0, 0, 0, b'f', b'r', b'e', b'e', 1, 2, 3]);
    assert_eq!(detect_bytes(&zero_sized), None);
}

// --- Matroska ---

fn vint(n: usize) -> Vec<u8> {
    assert!(n < 1 << 28);
    if n < 127 {
        vec![0x80 | n as u8]
    } else {
        (0x1000_0000u32 | n as u32).to_be_bytes().to_vec()
    }
}

fn el(id: u32, body: &[u8]) -> Vec<u8> {
    let mut idb: Vec<u8> = id
        .to_be_bytes()
        .iter()
        .copied()
        .skip_while(|b| *b == 0)
        .collect();
    idb.extend(vint(body.len()));
    idb.extend_from_slice(body);
    idb
}

fn mkv_tracks(projection: Option<Vec<u8>>, stereo: Option<u8>, track_type: u8) -> Vec<u8> {
    let mut video = Vec::new();
    if let Some(s) = stereo {
        video.extend(el(ID_STEREO_MODE, &[s]));
    }
    if let Some(p) = projection {
        video.extend(el(ID_PROJECTION, &p));
    }
    el(
        ID_TRACKS,
        &el(
            ID_TRACK_ENTRY,
            &[el(ID_TRACK_TYPE, &[track_type]), el(ID_VIDEO, &video)].concat(),
        ),
    )
}

fn mkv_file(segment_children: &[u8]) -> Vec<u8> {
    [
        el(0x1A45_DFA3, &el(0x4282, b"matroska")),
        el(ID_SEGMENT, segment_children),
    ]
    .concat()
}

fn proj(kind: u8, yaw: f32, pitch: f32, roll: f32, private: &[u8]) -> Vec<u8> {
    let mut v = el(ID_PROJ_TYPE, &[kind]);
    if !private.is_empty() {
        v.extend(el(ID_PROJ_PRIVATE, private));
    }
    v.extend(el(ID_POSE_YAW, &yaw.to_be_bytes()));
    v.extend(el(ID_POSE_PITCH, &f64::from(pitch).to_be_bytes()));
    v.extend(el(ID_POSE_ROLL, &roll.to_be_bytes()));
    v
}

#[test]
fn matroska_projection_pose_and_stereo() {
    let tracks = mkv_tracks(Some(proj(1, 45.0, -20.0, 5.0, &[])), Some(3), 1);
    let file = mkv_file(&[el(0xEC, &[0; 100]), tracks].concat());
    let p = detect_bytes(&file).expect("mkv");
    assert_eq!(p.kind, ProjectionKind::Equirectangular);
    assert_eq!(p.stereo, StereoLayout::TopBottom);
    assert_eq!((p.yaw, p.pitch, p.roll), (45.0, -20.0, 5.0));
    // side-by-side
    let f = mkv_file(&mkv_tracks(Some(proj(1, 0.0, 0.0, 0.0, &[])), Some(1), 1));
    assert_eq!(detect_bytes(&f).unwrap().stereo, StereoLayout::LeftRight);
    // cubemap, rectangular, no projection, audio-only track
    let f = mkv_file(&mkv_tracks(Some(proj(2, 0.0, 0.0, 0.0, &[])), None, 1));
    assert_eq!(detect_bytes(&f).unwrap().kind, ProjectionKind::Cubemap);
    assert_eq!(
        detect_bytes(&mkv_file(&mkv_tracks(
            Some(proj(0, 0.0, 0.0, 0.0, &[])),
            None,
            1
        ))),
        None
    );
    assert_eq!(detect_bytes(&mkv_file(&mkv_tracks(None, Some(2), 1))), None);
    assert_eq!(
        detect_bytes(&mkv_file(&mkv_tracks(
            Some(proj(1, 0.0, 0.0, 0.0, &[])),
            None,
            2
        ))),
        None
    );
}

#[test]
fn matroska_equirectangular_bounds() {
    let q = (1u32 << 30).to_be_bytes();
    let private = [&[0u8; 12][..], &q, &q].concat();
    let f = mkv_file(&mkv_tracks(Some(proj(1, 0.0, 0.0, 0.0, &private)), None, 1));
    let p = detect_bytes(&f).unwrap();
    assert!((p.coverage_h - 180.0).abs() < 1e-9);
}

#[test]
fn matroska_tracks_after_clusters_found_through_seekhead() {
    let tracks = mkv_tracks(Some(proj(1, 0.0, 0.0, 0.0, &[])), None, 1);
    let cluster = el(ID_CLUSTER, &[0u8; 300]);
    // SeekHead placed first, pointing at Tracks after the cluster; positions are relative to the segment data.
    let seek_len = |pos: usize| {
        el(
            ID_SEEKHEAD,
            &el(
                ID_SEEK,
                &[
                    el(ID_SEEK_ID, &ID_TRACKS.to_be_bytes()),
                    el(ID_SEEK_POS, &(pos as u32).to_be_bytes()),
                ]
                .concat(),
            ),
        )
    };
    let head_len = seek_len(0).len();
    let head = seek_len(head_len + cluster.len());
    let f = mkv_file(&[head, cluster.clone(), tracks.clone()].concat());
    assert!(detect_bytes(&f).is_some());
    // Without a SeekHead there is nothing to find.
    let f = mkv_file(&[cluster, tracks].concat());
    assert_eq!(detect_bytes(&f), None);
}

#[test]
fn matroska_truncated_and_garbage_never_panic() {
    let f = mkv_file(&mkv_tracks(Some(proj(1, 10.0, 0.0, 0.0, &[])), Some(2), 1));
    assert!(detect_bytes(&f).is_some());
    for cut in 0..f.len() {
        let _ = detect_bytes(&f[..cut]);
    }
    for i in 0..f.len() {
        let mut bad = f.clone();
        bad[i] ^= 0xA5;
        let _ = detect_bytes(&bad);
    }
    // unknown-size segment is fine; unknown-size element before Tracks is not skippable
    let tracks = mkv_tracks(Some(proj(1, 0.0, 0.0, 0.0, &[])), None, 1);
    let mut unknown = el(0x1A45_DFA3, &el(0x4282, b"webm"));
    unknown.extend([
        0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    ]);
    unknown.extend(tracks);
    assert!(detect_bytes(&unknown).is_some());
}

#[test]
fn ebml_header_rejects_garbage() {
    assert!(ebml_header(&[]).is_none());
    assert!(ebml_header(&[0x00, 0x80]).is_none());
    assert!(ebml_header(&[0xAE]).is_none());
    let h = ebml_header(&[0xAE, 0x82]).unwrap();
    assert_eq!((h.id, h.size, h.hdr), (0xAE, Some(2), 2));
    assert_eq!(ebml_header(&[0xAE, 0xFF]).unwrap().size, None);
}

#[test]
fn extension_gate_skips_other_files() {
    assert_eq!(
        container_for_extension(Path::new("a.MP4")),
        Some(Container::Mp4)
    );
    assert_eq!(
        container_for_extension(Path::new("a.webm")),
        Some(Container::Matroska)
    );
    assert_eq!(container_for_extension(Path::new("a.avi")), None);
    assert_eq!(container_for_extension(Path::new("noext")), None);
    assert_eq!(detect(Path::new("definitely-missing.avi")), None);
    assert_eq!(detect(Path::new("definitely-missing.mp4")), None);
}

const X2: &str = "2_1482.470_1513.140_1518.280_0.492_-1.413_-178.142_1482.010_4550.000_1515.690_-0.543_-1.860_-0.179_6080_3040_3113";
const X3: &str = "2_2886.200_2971.070_3001.140_0.050_-0.146_90.082_2896.550_8929.650_2980.540_-0.056_-0.187_90.277_11904_5952_2887";
const X5: &str = "2_2646.039_2688.390_2703.290_0.372_-0.441_90.142_2651.758_8078.340_2692.770_-0.361_-0.363_89.439_10752_5376_11378";
const ONE_RS_1INCH: &str = "2_1632.300_1605.970_1629.610_-0.045_-0.138_179.385_1629.170_4870.500_1627.020_0.150_-0.366_0.672_6528_3264_3134";

fn lenses_of(cal: &str) -> [FisheyeLens; 2] {
    lenses_of_model(None, cal)
}

fn lenses_of_model(model: Option<&str>, cal: &str) -> [FisheyeLens; 2] {
    DualFisheye::from_calibration(
        model,
        &insta360::parse_calibration(cal).expect("calibration"),
    )
    .lenses
}

#[test]
fn dual_fisheye_from_the_calibration_of_four_real_cameras() {
    for cal in [X2, X3, X5, ONE_RS_1INCH] {
        let [a, b] = lenses_of(cal);
        for l in [a, b] {
            assert!(
                (0.45..=0.55).contains(&l.v) && (0.45..=0.52).contains(&l.radius),
                "{cal}: {l:?}"
            );
            assert!(
                (90.0..=96.0).contains(&l.half_fov) && l.pitch == 0.0,
                "{cal}: {l:?}"
            );
            assert!(l.roll.abs() <= 180.0, "{cal}: {l:?}");
        }
        assert!(
            (0.2..0.3).contains(&a.u) && (0.7..0.8).contains(&b.u),
            "{cal}: lens 2 is in the right half"
        );
        assert_eq!((a.yaw, b.yaw), (0.0, 180.0));
    }
    // X3 / X5: a3 near 90, circles upright: rolls near 0.
    let [a, b] = lenses_of(X3);
    assert!((a.roll - 0.082).abs() < 1e-9 && (b.roll - 0.277).abs() < 1e-9);
    assert!(
        (a.u - 2971.07 / 5952.0 * 0.5).abs() < 1e-12
            && (b.u - (0.5 + (8929.65 - 5952.0) / 5952.0 * 0.5)).abs() < 1e-12
    );
    assert!((a.v - 3001.14 / 5952.0).abs() < 1e-12 && (a.radius - 2886.2 / 5952.0).abs() < 1e-12);
    // ONE X2: circles turned by about 90 degrees, opposite senses for the two lenses.
    let [a, b] = lenses_of(X2);
    assert!(
        (a.roll - 91.858).abs() < 1e-9 && (b.roll + 90.179).abs() < 1e-9,
        "{a:?} {b:?}"
    );
    assert_eq!(a.half_fov, 91.0);
    // ONE RS 1-inch: frames upside down.
    let [a, b] = lenses_of(ONE_RS_1INCH);
    assert!(
        (a.roll - 179.385).abs() < 1e-9 && (b.roll + 179.328).abs() < 1e-9,
        "{a:?} {b:?}"
    );
}

#[test]
fn camera_quirks_need_the_model_and_the_size_and_the_size_alone_when_the_model_is_unknown() {
    // The ONE X2 and ONE RS names as the cameras write them.
    let x2 = lenses_of_model(Some("Insta360 ONE X2"), X2);
    assert_eq!(x2[0].half_fov, 91.0);
    let rs = lenses_of_model(Some("Insta360 OneRS"), ONE_RS_1INCH);
    assert!((rs[0].roll - 179.385).abs() < 1e-9);
    // No model name: the size decides, as before.
    assert_eq!(lenses_of_model(None, X2)[0].half_fov, 91.0);
    assert_eq!(lenses_of_model(Some(""), X2)[0].half_fov, 91.0);
    assert!((lenses_of_model(None, ONE_RS_1INCH)[0].roll - 179.385).abs() < 1e-9);
    // Another camera that happens to use the same calibration space size gets no quirk.
    assert_eq!(lenses_of_model(Some("Insta360 X3"), X2)[0].half_fov, 95.0);
    let other = lenses_of_model(Some("Insta360 X3"), ONE_RS_1INCH);
    assert!((other[0].roll - 89.385).abs() < 1e-9, "{:?}", other[0]);
    // A camera of the quirk's model with another size gets none either.
    assert_eq!(
        lenses_of_model(Some("Insta360 ONE X2"), X3)[0].half_fov,
        95.0
    );
}

#[test]
fn dual_fisheye_nominal_and_damaged_calibration() {
    let n = DualFisheye::nominal(200.0);
    assert_eq!(
        n.lenses[0],
        FisheyeLens {
            u: 0.25,
            v: 0.5,
            radius: 0.5,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            half_fov: 100.0,
            k: [0.0; 5]
        }
    );
    assert_eq!(
        n.lenses[1],
        FisheyeLens {
            u: 0.75,
            yaw: 180.0,
            ..n.lenses[0]
        }
    );
    assert_eq!(DualFisheye::nominal(f64::NAN).lenses[0].half_fov, 100.0);
    // A lens with absurd values falls back to the nominal lens; the other keeps its calibration.
    let mut c = insta360::parse_calibration(X3).unwrap();
    c.lenses[1].cx = 1e9;
    let [a, b] = DualFisheye::from_calibration(None, &c).lenses;
    assert!((a.roll - 0.082).abs() < 1e-9);
    assert_eq!(b, DualFisheye::nominal(190.0).lenses[1]);
}

#[test]
fn dual_fisheye_is_a_360_projection() {
    let p = Projection::dual_fisheye(DualFisheye::nominal(200.0));
    assert!(p.is_360() && !p.is_unsupported());
    assert_eq!(
        (p.kind, p.source, p.yaw),
        (ProjectionKind::DualFisheye, ProjectionSource::Metadata, 0.0)
    );
    assert_eq!(Projection::flat().lenses, None);
    assert!(applies_to(Path::new("VID_1_00_001.insv")) && applies_to(Path::new("a.LRV")));
    assert_eq!(detect(Path::new("definitely-missing.insv")), None);
}

fn apply(r: &Rotation, v: [f64; 3]) -> [f64; 3] {
    r.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

fn assert_vec(got: [f64; 3], want: [f64; 3]) {
    assert!(
        got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9),
        "{got:?} != {want:?}"
    );
}

/// Orthonormal with determinant +1.
fn assert_rotation(r: &Rotation) {
    for i in 0..3 {
        for j in 0..3 {
            let dot: f64 = (0..3).map(|k| r[i][k] * r[j][k]).sum();
            assert!((dot - f64::from(u8::from(i == j))).abs() < 1e-9, "{r:?}");
        }
    }
    let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1])
        - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0])
        + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0]);
    assert!((det - 1.0).abs() < 1e-9, "{r:?}");
}

#[test]
fn levelling_takes_the_world_up_to_the_camera_up_with_the_smallest_turn() {
    assert_eq!(level_rotation([0.0, 2.0, 0.0]), Some(IDENTITY));
    let t = 20f64.to_radians();
    // Camera rolled 20 degrees to the right: a turn about the forward axis only.
    let r = level_rotation([t.sin(), t.cos(), 0.0]).expect("rotation");
    assert_rotation(&r);
    assert_vec(apply(&r, [0.0, 1.0, 0.0]), [t.sin(), t.cos(), 0.0]);
    assert_vec(apply(&r, [0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]);
    // Camera tipped forward: a turn about the right axis only, so straight ahead stays ahead in yaw.
    let r = level_rotation([0.0, t.cos(), -t.sin()]).expect("rotation");
    assert_rotation(&r);
    assert_vec(apply(&r, [1.0, 0.0, 0.0]), [1.0, 0.0, 0.0]);
    assert_vec(apply(&r, [0.0, 1.0, 0.0]), [0.0, t.cos(), -t.sin()]);
    // Any direction, any length.
    for up in [[0.3, -0.2, 0.9], [-1.0, 0.1, 0.0], [0.0, -1.0, 1e-12]] {
        let r = level_rotation(up).expect("rotation");
        assert_rotation(&r);
        let n = (up[0] * up[0] + up[1] * up[1] + up[2] * up[2]).sqrt();
        assert_vec(apply(&r, [0.0, 1.0, 0.0]), up.map(|x| x / n));
    }
    // Upside down: turned about the forward axis.
    let r = level_rotation([0.0, -1.0, 0.0]).expect("rotation");
    assert_rotation(&r);
    assert_vec(apply(&r, [0.0, 0.0, 1.0]), [0.0, 0.0, 1.0]);
    assert_vec(apply(&r, [0.0, 1.0, 0.0]), [0.0, -1.0, 0.0]);
    for bad in [[0.0; 3], [f64::NAN, 1.0, 0.0], [f64::INFINITY, 0.0, 0.0]] {
        assert_eq!(level_rotation(bad), None);
    }
}

#[test]
fn the_sensor_axes_of_each_camera_turn_its_up_reading_into_the_view_frame() {
    let lenses = DualFisheye::nominal(190.0);
    let up = |model: &str, eq: (u32, u32), imu: [f64; 3]| {
        lenses
            .with_level(Some(model), eq, imu)
            .level
            .map(|r| apply(&r, [0.0, 1.0, 0.0]))
    };
    // X4 / X5 / ONE RS 1-inch: up is -x, x of the view is +z, forward is +y.
    for model in ["Insta360 X4", "Insta360 X5"] {
        assert_vec(
            up(model, (0, 0), [-1.0, 0.0, 0.0]).expect(model),
            [0.0, 1.0, 0.0],
        );
        assert_vec(
            up(model, (0, 0), [-0.6, 0.0, 0.8]).expect(model),
            [0.8, 0.6, 0.0],
        );
        assert_vec(
            up(model, (0, 0), [-0.6, 0.8, 0.0]).expect(model),
            [0.0, 0.6, 0.8],
        );
    }
    // X3: up is -x, x of the view is -z, forward is -y.
    assert_vec(
        up("Insta360 X3", (11904, 5952), [-1.0, 0.0, 0.0]).expect("X3"),
        [0.0, 1.0, 0.0],
    );
    assert_vec(
        up("Insta360 X3", (11904, 5952), [-0.6, 0.0, 0.8]).expect("X3"),
        [-0.8, 0.6, 0.0],
    );
    assert_vec(
        up("Insta360 X3", (11904, 5952), [-0.6, 0.8, 0.0]).expect("X3"),
        [0.0, 0.6, -0.8],
    );
    assert_vec(
        up("Insta360 OneRS", (6528, 3264), [-0.6, 0.0, 0.8]).expect("ONE RS"),
        [0.8, 0.6, 0.0],
    );
    // ONE X2: up is +x, x of the view is +z, forward is -y.
    assert_vec(
        up("Insta360 ONE X2", (6080, 3040), [1.0, 0.0, 0.0]).expect("X2"),
        [0.0, 1.0, 0.0],
    );
    assert_vec(
        up("Insta360 ONE X2", (6080, 3040), [0.6, -0.8, 0.0]).expect("X2"),
        [0.0, 0.6, 0.8],
    );
    assert_vec(
        up("Insta360 ONE X2", (6080, 3040), [0.6, 0.0, 0.8]).expect("X2"),
        [0.8, 0.6, 0.0],
    );
    // Unknown cameras, the ONE RS 360 lens module and names that only contain a known one: no level.
    assert_eq!(up("Insta360 ONE X", (6080, 3040), [1.0, 0.0, 0.0]), None);
    assert_eq!(up("Insta360 OneRS", (6080, 3040), [-1.0, 0.0, 0.0]), None);
    assert_eq!(up("Insta360 X30", (0, 0), [-1.0, 0.0, 0.0]), None);
    assert_eq!(
        lenses.with_level(None, (6080, 3040), [1.0, 0.0, 0.0]).level,
        None
    );
    assert_eq!(up("Insta360 X5", (0, 0), [0.0; 3]), None);
    assert!(
        DualFisheye::can_level(Some("insta360 x5"), (1, 1))
            && !DualFisheye::can_level(None, (1, 1))
    );
}

#[test]
fn only_a_dual_fisheye_with_a_level_can_be_levelled() {
    let lenses = DualFisheye::nominal(190.0);
    assert!(!Projection::dual_fisheye(lenses).can_level());
    let levelled = lenses.with_level(Some("Insta360 X5"), (10752, 5376), [-0.9, 0.2, 0.3]);
    assert!(Projection::dual_fisheye(levelled).can_level());
    assert!(
        !Projection {
            kind: ProjectionKind::Equirectangular,
            ..Projection::dual_fisheye(levelled)
        }
        .can_level()
    );
    assert!(!Projection::flat().can_level());
}

#[test]
fn real_insta360_recordings_are_levelled_by_their_motion_data() {
    let dir = camera_sample_root();
    let level_of = |file: &str| -> Option<Option<Rotation>> {
        let p = dir.join(file);
        if !p.is_file() {
            println!("SKIPPED: {} not found", p.display());
            return None;
        }
        Some(
            detect(&p)
                .expect("projection")
                .lenses
                .expect("lenses")
                .level,
        )
    };
    // (file, camera up in the view frame) - the X5 rode a motorbike about 21 degrees off level.
    for (file, up) in [
        (
            "insta360-x5/VID_20250416_143628_00_005.insv",
            [0.316, 0.933, 0.173],
        ),
        (
            "insta360-oners-1inch/VID_20220625_140410_00_008.insv",
            [0.031, 0.999, 0.016],
        ),
        (
            "insta360-oners-1inch/VID_20220625_140410_10_008.insv",
            [0.031, 0.999, 0.016],
        ),
    ] {
        let Some(level) = level_of(file) else {
            continue;
        };
        let got = apply(&level.expect(file), [0.0, 1.0, 0.0]);
        assert!(
            got.iter().zip(up).all(|(g, w)| (g - w).abs() < 0.01),
            "{file}: {got:?}"
        );
    }
    // The preview of a recording is levelled exactly like the recording, so the horizon does not
    // move when one replaces the other.
    if let (Some(original), Some(preview)) = (
        level_of("insta360-oners-1inch/VID_20220625_140410_00_008.insv"),
        level_of("insta360-oners-1inch/LRV_20220625_140410_11_008.insv"),
    ) {
        assert!(preview.is_some());
        assert_eq!(preview, original);
    }
    // The X3 on its tripod stays (about two degrees from) level.
    if let Some(level) = level_of("zenodo/VID_20231218_150323_10_022.insv") {
        let got = apply(&level.expect("X3"), [0.0, 1.0, 0.0]);
        assert!(
            got.iter()
                .zip([-0.039, 0.999, -0.018])
                .all(|(g, w)| (g - w).abs() < 0.01),
            "X3: {got:?}"
        );
    }
}

/// X3 and X4 ride a motorbike: upright in the rider's hand for the first seconds, tipped while
/// being mounted, then laid on their side for the rest of the ride. Their first ten seconds mix
/// those, so the recordings get no level; their axes are checked at a tipped and a sideways
/// moment instead (the renders that proved them showed a level horizon with exactly these).
#[test]
fn real_x3_and_x4_motion_data_turns_into_the_up_of_their_pictures() {
    let x3 = (
        "Insta360 X3",
        (11904, 5952),
        "insta360-x3-tilted/VID_20240415_213146_00_089.insv",
    );
    let x4 = (
        "Insta360 X4",
        (16000, 6000),
        "insta360-x4/VID_20240415_213145_00_035.insv",
    );
    // (camera, seconds of video, camera up in the view frame): on its side the X3's lens 1
    // looks at the sky and the X4's lens 2 does.
    for ((model, eq, file), from, to, want) in [
        (x3, 6.0, 6.25, [-0.40, 0.92, 0.03]),
        (x3, 19.5, 20.5, [0.01, -0.03, 1.0]),
        (x4, 3.5, 3.75, [0.51, 0.84, -0.20]),
        (x4, 19.5, 20.5, [0.03, -0.07, -1.0]),
    ] {
        let Some(p) = existing_camera_sample(file) else {
            continue;
        };
        let sensor = insta360::up_between(&p, from, to).expect(file);
        let level = DualFisheye::nominal(190.0)
            .with_level(Some(model), eq, sensor)
            .level
            .expect(model);
        let got = apply(&level, [0.0, 1.0, 0.0]);
        assert!(
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.05),
            "{model} at {from} s: {got:?}"
        );
        let found = detect(&p).expect("projection").lenses.expect("lenses");
        assert_eq!(found.level, None, "{file}");
        // The X4's 8000 x 6000 sensor images: the circles sit in the middle of each video track.
        assert!(
            (found.lenses[0].u - 0.25).abs() < 0.001 && (found.lenses[1].u - 0.75).abs() < 0.001,
            "{found:?}"
        );
    }
}

/// The 48 signed permutations of three axes.
fn signed_permutations() -> Vec<Rotation> {
    let mut out = Vec::new();
    for p in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        for signs in 0..8 {
            let mut m = [[0.0; 3]; 3];
            for (i, row) in m.iter_mut().enumerate() {
                row[p[i]] = if signs >> i & 1 == 1 { -1.0 } else { 1.0 };
            }
            out.push(m);
        }
    }
    out
}

/// The fit of [`IMU_AXES`]'s gyroscope column (GYRO_FIT): the residual of every signed
/// permutation of the gyroscope's axes at its metadata range, and of its own axes at other
/// full scales. Printed for the record; the proven cameras must pick their own axes by a clear
/// margin (the runner-up scores at least 1.4 times worse) with the best scale at the metadata's
/// 2000 degrees per second (within 10 %), and the X5 sample must stay unproven (its best full
/// scale is under half the metadata's: no gyroscope beats it).
#[test]
fn real_gyroscopes_fit_their_accelerometers_with_their_own_axes_and_range() {
    for (file, model, eq, proven) in [
        (
            "insta360-x3-tilted/VID_20240415_213146_00_089.insv",
            "Insta360 X3",
            (11904, 5952),
            true,
        ),
        (
            "insta360-x4/VID_20240415_213145_00_035.insv",
            "Insta360 X4",
            (16000, 6000),
            true,
        ),
        (
            "insta360-oners-1inch/VID_20220625_140410_00_008.insv",
            "Insta360 OneRS",
            (6528, 3264),
            true,
        ),
        (
            "insta360-x5/VID_20250416_143628_00_005.insv",
            "Insta360 X5",
            (10752, 5376),
            false,
        ),
    ] {
        let Some(p) = existing_camera_sample(file) else {
            continue;
        };
        let mut format = None;
        let raw = insta360::read_motion(&p, &|| false, |f| {
            format = Some(f);
            Some(|s| s)
        })
        .expect(file);
        let range = format.and_then(|f| f.gyro_range).expect("gyro range");
        assert_eq!(range, 2000.0, "{file}");
        let axes = imu_entry(Some(model), eq).expect(model).axes;
        assert_eq!(
            imu_entry(Some(model), eq).expect(model).gyro,
            proven,
            "{model}"
        );
        let fit = |gyro_axes: &Rotation, range: f64| {
            let k = gyro_scale(&axes, range);
            horizon::gyro_fit_residual(
                &raw.iter()
                    .map(|s| sample_in_view(&axes, k, gyro_axes, s))
                    .collect::<Vec<_>>(),
            )
        };
        let mut ranked: Vec<(f64, Rotation)> = signed_permutations()
            .iter()
            .map(|m| (fit(m, range), *m))
            .collect();
        ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
        let scales: Vec<(f64, f64)> = [
            0.0, 500.0, 1000.0, 1500.0, 1800.0, 2000.0, 2200.0, 2500.0, 3000.0,
        ]
        .iter()
        .map(|r| (*r, fit(&IDENTITY, *r)))
        .collect();
        println!(
            "{model}: best {:.2} {:?}, next {:.2} {:?}, third {:.2} {:?}",
            ranked[0].0, ranked[0].1, ranked[1].0, ranked[1].1, ranked[2].0, ranked[2].1
        );
        println!("{model}: own axes by full scale {scales:.2?}");
        let best_scale = scales
            .iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .expect("scales")
            .0;
        if proven {
            assert_eq!(
                ranked[0].1, IDENTITY,
                "{model}: the gyroscope's own axes fit best"
            );
            assert!(
                ranked[1].0 > 1.4 * ranked[0].0,
                "{model}: by a clear margin ({:.2}x)",
                ranked[1].0 / ranked[0].0
            );
            assert!(
                (best_scale - range).abs() <= 0.1 * range,
                "{model}: best full scale {best_scale}"
            );
        } else {
            assert!(
                best_scale < 0.5 * range,
                "{model}: the sample now proves the gyroscope ({best_scale}); revisit IMU_AXES"
            );
        }
    }
}

/// The folder of the user's own ONE X2 recordings, read in place: `LANTERNA_ONEX2_DIR`, else
/// `Desktop\360\INSV` of the user profile.
fn onex2_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("LANTERNA_ONEX2_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE").map(|h| {
                std::path::PathBuf::from(h)
                    .join("Desktop")
                    .join("360")
                    .join("INSV")
            })
        })
}

/// The fit of the ONE X2's gyroscope column (GYRO_FIT): its doubles in the accelerometer's axes
/// at 1 rad/s per unit beat every other signed permutation by a clear margin, and 1.0 is the
/// best of the scales tried. Printed for the record.
#[test]
fn real_onex2_gyroscopes_fit_their_accelerometers_in_radians_per_second() {
    let Some(dir) = onex2_dir() else {
        println!("SKIPPED: no home folder for the ONE X2 recordings");
        return;
    };
    let (model, eq) = ("Insta360 ONE X2", (6080, 3040));
    for file in [
        "VID_20251031_150957_00_020.insv",
        "VID_20251031_153043_00_024.insv",
    ] {
        let p = dir.join(file);
        if !p.is_file() {
            println!("SKIPPED: {} not found", p.display());
            continue;
        }
        let eq = insta360::inspect(&p)
            .and_then(|i| i.trailer)
            .and_then(|t| t.calibration)
            .map_or(eq, |c| (c.eq_width, c.eq_height));
        let mut format = None;
        let raw = insta360::read_motion(&p, &|| false, |f| {
            format = Some(f);
            Some(|s| s)
        })
        .expect(file);
        assert!(!format.expect("format").sixteen_bit, "{file}");
        let entry = imu_entry(Some(model), eq).expect(model);
        assert!(entry.gyro, "{model}");
        let axes = entry.axes;
        let sign = determinant(&axes).signum();
        let fit = |gyro_axes: &Rotation, k: f64| {
            horizon::gyro_fit_residual(
                &raw.iter()
                    .map(|s| sample_in_view(&axes, k * sign, gyro_axes, s))
                    .collect::<Vec<_>>(),
            )
        };
        let mut ranked: Vec<(f64, Rotation)> = signed_permutations()
            .iter()
            .map(|m| (fit(m, 1.0), *m))
            .collect();
        ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
        let scales: Vec<(f64, f64)> = [0.5, 0.75, 1.0, 1.5, 2.0]
            .iter()
            .map(|k| (*k, fit(&IDENTITY, *k)))
            .collect();
        let none = fit(&IDENTITY, 0.0);
        println!(
            "{file}: best {:.2} {:?}, next {:.2}, no gyroscope {none:.2}; own axes by scale {scales:.2?}",
            ranked[0].0, ranked[0].1, ranked[1].0
        );
        assert_eq!(
            ranked[0].1, IDENTITY,
            "{file}: the gyroscope's own axes fit best"
        );
        assert!(
            ranked[1].0 > 1.4 * ranked[0].0,
            "{file}: by a clear margin ({:.2}x)",
            ranked[1].0 / ranked[0].0
        );
        let best = scales
            .iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .expect("scales")
            .0;
        assert_eq!(best, 1.0, "{file}: best scale");
        assert!(ranked[0].0 < none, "{file}: better than no gyroscope");
    }
}

/// A ONE X2 file gets a moving track from its doubles (its LRV preview too, which takes the
/// original's trailer); the up direction swings while the camera is handheld.
#[test]
fn real_onex2_recordings_get_a_moving_up_track() {
    let Some(dir) = onex2_dir() else {
        println!("SKIPPED: no home folder for the ONE X2 recordings");
        return;
    };
    let p = dir.join("VID_20251031_150957_00_020.insv");
    if !p.is_file() {
        println!("SKIPPED: {} not found", p.display());
        return;
    }
    let track = level_track(&p, &|| false).expect("track");
    let spread = (0..=600)
        .map(|i| degrees_between(track.at(f64::from(i) / 10.0), track.at(0.0)))
        .fold(0.0, f64::max);
    println!(
        "ONE X2: track {:.2} .. {:.2} s, spread {spread:.1} degrees over 0..60 s",
        track.start(),
        track.end()
    );
    assert!(track.end() > 60.0 && spread > 5.0, "{spread}");
    let lrv = dir.join("LRV_20251031_150957_11_020.insv");
    if lrv.is_file() {
        assert_eq!(level_track(&lrv, &|| false).expect("lrv track"), track);
    }
}

fn degrees_between(a: [f64; 3], b: [f64; 3]) -> f64 {
    let n = (a.iter().map(|x| x * x).sum::<f64>() * b.iter().map(|x| x * x).sum::<f64>()).sqrt();
    ((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / n)
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

/// The X3 on the motorbike: a track for the whole ride whose up swings by tens of degrees (the
/// camera is tipped onto its side, then leans with the bike), from either file of the pair.
#[test]
fn the_real_x3_motorbike_ride_gets_a_moving_up_track() {
    let dir = camera_sample_root();
    let Some(p) = existing_camera_sample("insta360-x3-tilted/VID_20240415_213146_00_089.insv")
    else {
        return;
    };
    let started = std::time::Instant::now();
    let track = level_track(&p, &|| false).expect("track");
    println!(
        "level_track took {:?}: {:.2} .. {:.2} s",
        started.elapsed(),
        track.start(),
        track.end()
    );
    assert!(
        track.start() < 0.0 && track.end() > 40.0,
        "{} .. {}",
        track.start(),
        track.end()
    );
    // Upright at the start (the static level of a still camera would say the same).
    assert!(
        degrees_between(track.at(0.0), [0.0, 1.0, 0.0]) < 10.0,
        "{:?}",
        track.at(0.0)
    );
    // On its side during the ride: lens 1 looks at the sky.
    assert!(
        degrees_between(track.at(20.0), [0.0, 0.0, 1.0]) < 15.0,
        "{:?}",
        track.at(20.0)
    );
    // And it moves while riding: the up direction differs by more than a few degrees within
    // the ride, not only between the hand-held start and the mount.
    let ride: Vec<[f64; 3]> = (150..450).map(|i| track.at(f64::from(i) / 10.0)).collect();
    let spread = ride
        .iter()
        .map(|u| degrees_between(*u, ride[0]))
        .fold(0.0, f64::max);
    println!("spread over 15..45 s: {spread:.1} degrees");
    assert!(spread > 5.0, "{spread}");
    let twin = level_track(
        &dir.join("insta360-x3-tilted/VID_20240415_213146_10_089.insv"),
        &|| false,
    )
    .expect("twin");
    assert_eq!(twin, track);
}

/// Still cameras: over the first ten seconds the track agrees with the fixed level within 2
/// degrees (ONE RS 1-inch on its tripod, from the recording and from its LRV preview, and the
/// X3 on its tripod). The X5 sample has no track: its gyroscope is not proven (GYRO_FIT).
#[test]
fn real_still_recordings_get_a_track_that_agrees_with_the_fixed_level() {
    let dir = camera_sample_root();
    for (file, model, eq) in [
        (
            "insta360-oners-1inch/VID_20220625_140410_00_008.insv",
            "Insta360 OneRS",
            (6528, 3264),
        ),
        (
            "insta360-oners-1inch/LRV_20220625_140410_11_008.insv",
            "Insta360 OneRS",
            (6528, 3264),
        ),
        (
            "zenodo/VID_20231218_150323_10_022.insv",
            "Insta360 X3",
            (11904, 5952),
        ),
    ] {
        let Some(p) = existing_camera_sample(file) else {
            continue;
        };
        let track = level_track(&p, &|| false).expect(file);
        let trailer_file = insta360::primary_of(&p);
        let fixed = to_view(
            &imu_entry(Some(model), eq).expect(model).axes,
            insta360::read_up(&trailer_file).expect("still"),
        );
        let worst = (0..=100)
            .map(|i| degrees_between(track.at(f64::from(i) / 10.0), fixed))
            .fold(0.0, f64::max);
        println!("{file}: worst {worst:.2} degrees from the fixed level over 0..10 s");
        assert!(worst < 2.0, "{file}: {worst}");
    }
    let x5 = dir.join("insta360-x5/VID_20250416_143628_00_005.insv");
    if x5.is_file() {
        assert!(level_track(&x5, &|| false).is_none());
    }
    let osv = dir.join("dji-osmo360/CAM_20250715191201_0003_D.OSV");
    if osv.is_file() {
        assert!(level_track(&osv, &|| false).is_none());
    }
}

fn dji_lens(fx: f64, cx: f64, cy: f64, k: [f64; 5], angles: (f64, f64, f64)) -> dji::LensModel {
    dji::LensModel {
        fx,
        fy: fx,
        cx,
        cy,
        k,
        width: 3840.0,
        height: 3840.0,
        yaw: angles.0,
        pitch: angles.1,
        roll: angles.2,
    }
}

fn dji_calibration() -> dji::Calibration {
    dji::Calibration {
        lenses: [
            dji_lens(
                1046.38,
                1920.85,
                1916.73,
                [0.068134, -0.013797, 0.0117944, -0.00733225, 0.00104408],
                (179.546, 90.6169, -1.35563),
            ),
            dji_lens(
                1048.03,
                1910.77,
                1916.24,
                [0.0644356, -0.00886799, 0.00849704, -0.00639127, 0.000955506],
                (-0.522708, 90.5975, 0.403851),
            ),
        ],
    }
}

#[test]
fn a_dji_calibration_places_both_lenses_in_the_merged_frame() {
    let g = DualFisheye::from_dji(&dji_calibration());
    assert_eq!(g.level, None);
    let (a, b) = (g.lenses[0], g.lenses[1]);
    // Track 0 left, track 1 right; u = (cx + i W) / 2W, v = cy / H.
    assert!(
        (a.u - 1920.85 / 7680.0).abs() < 1e-9 && (b.u - (1910.77 + 3840.0) / 7680.0).abs() < 1e-9
    );
    assert!((a.v - 1916.73 / 3840.0).abs() < 1e-9 && (b.v - 1916.24 / 3840.0).abs() < 1e-9);
    assert!((a.half_fov - 99.11).abs() < 0.011 && (b.half_fov - 98.56).abs() < 0.011);
    // radius * H / half_fov is the focal length in pixels per radian.
    assert!((a.radius * 3840.0 / a.half_fov.to_radians() - 1046.38).abs() < 1e-6);
    assert!((b.radius * 3840.0 / b.half_fov.to_radians() - 1048.03).abs() < 1e-6);
    let close = |got: f64, want: f64| assert!((got - want).abs() < 1e-3, "{got} {want}");
    close(a.yaw, -179.5607);
    close(a.pitch, 0.6275);
    close(a.roll, -1.3557);
    close(b.yaw, 0.5185);
    close(b.pitch, 0.6012);
    close(b.roll, -0.4039);
    assert_eq!(
        a.k,
        [0.068134, -0.013797, 0.0117944, -0.00733225, 0.00104408]
    );
    assert_eq!(DualFisheye::nominal(200.0).lenses[0].k, [0.0; 5]);
}

#[test]
fn an_unusable_dji_calibration_falls_back_to_the_nominal_lenses() {
    let nominal = DualFisheye::nominal(200.0);
    let mut c = dji_calibration();
    c.lenses[1].fx = 100.0; // the polynomial never reaches the edge of the image
    assert_eq!(DualFisheye::from_dji(&c), nominal);
    let mut c = dji_calibration();
    c.lenses[0].cx = 3000.0; // centre far from the middle
    assert_eq!(DualFisheye::from_dji(&c), nominal);
    let mut c = dji_calibration();
    c.lenses[0].k[0] = f64::NAN;
    assert_eq!(DualFisheye::from_dji(&c), nominal);
}

#[test]
fn the_real_osmo_360_clip_is_a_calibrated_dual_fisheye() {
    let Some(p) = existing_camera_sample("dji-osmo360/CAM_20250715191201_0003_D.OSV") else {
        return;
    };
    let found = detect(&p).expect("projection").lenses.expect("lenses");
    assert_eq!(found.level, None);
    assert!(!Projection::dual_fisheye(found).can_level());
    let (a, b) = (found.lenses[0], found.lenses[1]);
    let near = |got: f64, want: f64, tol: f64| assert!((got - want).abs() <= tol, "{got} {want}");
    near(a.yaw, -179.5607, 2e-3);
    near(a.pitch, 0.6275, 2e-3);
    near(a.roll, -1.3557, 2e-3);
    near(b.yaw, 0.5185, 2e-3);
    near(b.pitch, 0.6012, 2e-3);
    near(b.roll, -0.4039, 2e-3);
    near(a.u, 1920.85 / 7680.0, 1e-5);
    near(b.u, (1910.77 + 3840.0) / 7680.0, 1e-5);
    near(a.v, 1916.73 / 3840.0, 1e-5);
    near(b.v, 1916.24 / 3840.0, 1e-5);
    near(a.half_fov, 99.11, 0.011);
    near(b.half_fov, 98.56, 0.011);
    assert!(a.k[0] > 0.06 && b.k[0] > 0.06);
}

#[test]
fn the_real_osmo_360_ii_clip_is_a_calibrated_dual_fisheye_starting_on_its_front_lens() {
    let Some(p) = existing_camera_sample("dji-osmo360-ii/CAM_20260822131942_0016_D_1.osv") else {
        return;
    };
    // Two HEVC tracks of equal size make the merged dual fisheye; the data, audio and preview
    // tracks do not count as video.
    let info = insta360::inspect(&p).expect("inspect");
    assert_eq!(info.layout, insta360::Layout::TwoTracks);
    assert_eq!(info.video_tracks.len(), 2);
    assert!(info.trailer.is_none() && info.has_audio);
    let found = detect(&p).expect("projection").lenses.expect("lenses");
    assert_eq!(found.level, None);
    assert!(!Projection::dual_fisheye(found).can_level());
    let (a, b) = (found.lenses[0], found.lenses[1]);
    println!(
        "360 II lens 1 (track 0): yaw {:.4} pitch {:.4} roll {:.4} u {:.5} v {:.5} fov {:.2}",
        a.yaw, a.pitch, a.roll, a.u, a.v, a.half_fov
    );
    println!(
        "360 II lens 2 (track 1): yaw {:.4} pitch {:.4} roll {:.4} u {:.5} v {:.5} fov {:.2}",
        b.yaw, b.pitch, b.roll, b.u, b.v, b.half_fov
    );
    // The front lens is lens 1 (track 0, the left half), the back lens lens 2.
    assert!(a.yaw.abs() < 1.0, "{}", a.yaw);
    assert!(b.yaw.abs() > 179.0, "{}", b.yaw);
    let near = |got: f64, want: f64, tol: f64| assert!((got - want).abs() <= tol, "{got} {want}");
    near(a.yaw, -0.1511, 2e-3);
    near(a.pitch, 0.8553, 2e-3);
    near(a.roll, 0.3143, 2e-3);
    near(b.yaw, 179.8963, 2e-3);
    near(b.pitch, 0.8467, 2e-3);
    near(b.roll, 0.0552, 2e-3);
    near(a.u, 1922.37 / 7680.0, 1e-5);
    near(b.u, (1917.94 + 3840.0) / 7680.0, 1e-5);
    near(a.v, 1919.53 / 3840.0, 1e-5);
    near(b.v, 1915.26 / 3840.0, 1e-5);
    assert!(a.k[0] > 0.06 && b.k[0] > 0.06);
    assert!(a.half_fov > 90.0 && b.half_fov > 90.0);
}

#[test]
fn override_to_projection() {
    let p = ProjectionOverride::Equirectangular {
        stereo: StereoLayout::TopBottom,
    }
    .to_projection();
    assert!(
        p.is_360() && p.stereo == StereoLayout::TopBottom && p.source == ProjectionSource::Override
    );
    let p = ProjectionOverride::Equirectangular180 {
        stereo: StereoLayout::Mono,
    }
    .to_projection();
    assert_eq!((p.coverage_h, p.coverage_v), (180.0, 180.0));
    let p = ProjectionOverride::Flat.to_projection();
    assert!(!p.is_360() && p.source == ProjectionSource::Override);
}

#[test]
fn a_coverage_below_the_shader_minimum_counts_as_the_full_sphere() {
    use super::detection::finish;
    let kind = ProjectionKind::Equirectangular;
    let at = |c: (f64, f64)| {
        let p = finish(kind, StereoLayout::Mono, (0.0, 0.0, 0.0), c).expect("360");
        (p.coverage_h, p.coverage_v)
    };
    assert_eq!(at((3.0, 3.0)), (360.0, 180.0));
    assert_eq!(at((9.9, 9.9)), (360.0, 180.0));
    assert_eq!(at((10.0, 10.0)), (10.0, 10.0));
    assert_eq!(at((180.0, 90.0)), (180.0, 90.0));
}

#[test]
fn a_sample_entry_with_an_lhvc_box_is_multilayer_hevc() {
    let with = mp4_with_entry(&bx(b"lhvC", &[0u8; 8]), b"vide", false, &[]);
    let without = mp4_with_entry(&bx(b"hvcC", &[0u8; 8]), b"vide", true, &[]);
    let n = |b: &Vec<u8>| mp4::multilayer_in(&mut Cursor::new(b), b.len() as u64);
    assert!(n(&with));
    assert!(!n(&without));
    // Truncated and garbage input is a plain no.
    assert!(!mp4::multilayer_in(
        &mut Cursor::new(&with[..with.len() / 2]),
        with.len() as u64 / 2
    ));
    assert!(!mp4::multilayer_in(&mut Cursor::new(vec![7u8; 300]), 300));
}
