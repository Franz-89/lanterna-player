use super::*;
use crate::common::binary::bmff::box_header;
use crate::common::binary::ebml::*;
use crate::video360::test_support::{mp4_box as bx, mp4_full_box as full};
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
