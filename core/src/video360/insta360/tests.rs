use super::*;
use crate::video360::test_support::{
    camera_sample_root, mp4_box as bx, mp4_full_box as full, put_varint,
};
use std::io::Cursor;

#[test]
fn the_second_file_of_a_pair_maps_to_the_first_only_when_the_first_exists() {
    let dir = tempfile::tempdir().unwrap();
    let p = |n: &str| dir.path().join(n);
    for n in [
        "VID_1_00_001.insv",
        "VID_1_10_001.insv",
        "VID_2_10_002.insv",
    ] {
        std::fs::write(p(n), b"x").unwrap();
    }
    assert_eq!(primary_of(&p("VID_1_10_001.insv")), p("VID_1_00_001.insv"));
    assert_eq!(primary_of(&p("VID_1_00_001.insv")), p("VID_1_00_001.insv"));
    assert_eq!(primary_of(&p("VID_2_10_002.insv")), p("VID_2_10_002.insv"));
    assert_eq!(primary_of(&p("LRV_1_11_001.insv")), p("LRV_1_11_001.insv"));
    assert_eq!(primary_of(&p("clip.mp4")), p("clip.mp4"));
}

const X2: &str = "2_1482.470_1513.140_1518.280_0.492_-1.413_-178.142_1482.010_4550.000_1515.690_-0.543_-1.860_-0.179_6080_3040_3113";
const X2_V3: &str = "2_1.728590_2321.880_2321.940_1512.330_1519.220_0.490_-1.578_-178.365_0.000000_0.000000_0.000000_0.23391263_-0.15899757_-0.96212435_-0.00025045_-0.00007145_6080_3040_41_1.728590_2320.510_2320.900_4550.470_1514.220_-0.548_-2.069_0.039_0.000217_-0.000584_-0.019881_0.25523773_-0.30717510_-0.71009547_0.00047156_0.00009364_6080_3040_41_199680";
const X5: &str = "2_2646.039_2688.390_2703.290_0.372_-0.441_90.142_2651.758_8078.340_2692.770_-0.361_-0.363_89.439_10752_5376_113";
const ONE_RS: &str = "2_1632.300_1605.970_1629.610_-0.045_-0.138_179.385_1629.170_4870.500_1627.020_0.150_-0.366_0.672_6528_3264_3134";
pub(crate) const X3: &str = "2_2886.200_2971.070_3001.140_0.050_-0.146_90.082_2896.550_8929.650_2980.540_-0.056_-0.187_90.277_11904_5952_2887";
const X4: &str = "2_2899.550_4000.090_2998.810_-0.589_0.120_89.441_2893.330_12000.570_3004.390_0.499_0.036_90.032_16000_6000_1095";

fn bytes_field(out: &mut Vec<u8>, number: u8, data: &[u8]) {
    put_varint(out, u64::from(number) << 3 | 2);
    put_varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

fn field(out: &mut Vec<u8>, number: u8, s: &str) {
    bytes_field(out, number, s.as_bytes());
}

fn varint_field(out: &mut Vec<u8>, number: u8, val: u64) {
    put_varint(out, u64::from(number) << 3);
    put_varint(out, val);
}

/// Metadata protobuf: serial (1), model (2), firmware (3), calibration (5).
pub(crate) fn metadata(model: &str, calib: &str) -> Vec<u8> {
    let mut m = Vec::new();
    field(&mut m, 1, "IAQEB2309WADYA");
    field(&mut m, 2, model);
    field(&mut m, 3, "v1.0.83_build11");
    field(&mut m, 5, calib);
    m
}

/// One record: data then its descriptor (`format`, `id`, `size` u32 LE).
pub(crate) fn record(id: u8, format: u8, data: &[u8]) -> Vec<u8> {
    let mut v = data.to_vec();
    v.extend_from_slice(&[format, id]);
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v
}

fn footer(body_len: usize, version: u32) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f.extend_from_slice(&((body_len + 72) as u32).to_le_bytes());
    f.extend_from_slice(&version.to_le_bytes());
    f.extend_from_slice(MAGIC);
    f
}

/// `prefix` bytes standing for the MP4, then the records, then the footer.
pub(crate) fn with_trailer(prefix: &[u8], records: &[Vec<u8>], version: u32) -> Vec<u8> {
    let body: Vec<u8> = records.concat();
    [prefix.to_vec(), body.clone(), footer(body.len(), version)].concat()
}

fn read(b: &[u8]) -> Option<TrailerInfo> {
    read_trailer_reader(&mut Cursor::new(b), b.len() as u64)
}

#[test]
fn trailer_reads_only_a_complete_window_crop() {
    let read_crop = |crop: Option<&[u8]>| {
        let mut meta = metadata("Insta360 X4", X4);
        if let Some(crop) = crop {
            bytes_field(&mut meta, 27, crop);
        }
        let trailer = read(&with_trailer(&[], &[record(1, 1, &meta)], 3)).unwrap();
        assert_eq!(trailer.model.as_deref(), Some("Insta360 X4"));
        trailer.window_crop
    };
    let mut crop = Vec::new();
    varint_field(&mut crop, 1, 8000);
    varint_field(&mut crop, 2, 6000);
    varint_field(&mut crop, 3, 5632);
    varint_field(&mut crop, 4, 5632);
    assert_eq!(read_crop(Some(&crop[..crop.len() - 1])), None);
    assert_eq!(read_crop(None), None);
    bytes_field(&mut crop, 5, b"extra");
    assert_eq!(
        read_crop(Some(&crop)),
        Some(WindowCrop {
            source_width: 8000,
            source_height: 6000,
            cropped_width: 5632,
            cropped_height: 5632,
        })
    );
}

#[test]
fn trailer_yields_model_calibration_and_version() {
    let recs = [
        record(2, 0, &[7u8; 100]),
        record(1, 1, &metadata("Insta360 X3", X3)),
        record(3, 0, &[1u8; 50]),
        record(10, 0, &[0u8; 35]),
    ];
    let t = read(&with_trailer(&[9u8; 1000], &recs, 3)).expect("trailer");
    assert_eq!(t.version, 3);
    assert_eq!(t.model.as_deref(), Some("Insta360 X3"));
    let c = t.calibration.expect("calibration");
    assert_eq!((c.eq_width, c.eq_height), (11904, 5952));
    assert_eq!(c.lenses[1].cx, 8929.650);
}

#[test]
fn trailer_with_unreadable_descriptors_falls_back_to_scanning() {
    // Garbage descriptor: the walk finds nothing, the scan finds both strings.
    let mut meta = metadata("Insta360 X5", X5);
    meta.extend_from_slice(&[0xff; 20]);
    let body = [meta, vec![0xee; 40]].concat();
    let t = read(&[vec![1u8; 500], body.clone(), footer(body.len(), 3)].concat()).expect("trailer");
    assert_eq!(t.model.as_deref(), Some("Insta360 X5"));
    assert_eq!(t.calibration.expect("calibration").eq_height, 5376);
}

#[test]
fn trailer_without_metadata_still_reports_the_version() {
    let t = read(&with_trailer(&[0u8; 64], &[record(2, 0, &[0u8; 10])], 3)).expect("trailer");
    assert_eq!((t.model, t.calibration, t.version), (None, None, 3));
}

#[test]
fn garbage_truncated_wrong_magic_and_absurd_length_give_none() {
    assert!(read(&[]).is_none());
    assert!(read(&[0u8; 71]).is_none());
    assert!(read(&[0xabu8; 5000]).is_none());
    let good = with_trailer(
        &[0u8; 100],
        &[record(1, 1, &metadata("Insta360 X3", X3))],
        3,
    );
    // Wrong magic.
    let mut bad = good.clone();
    let n = bad.len();
    bad[n - 1] ^= 1;
    assert!(read(&bad).is_none());
    // Length larger than the file.
    let mut bad = good.clone();
    let n = bad.len();
    bad[n - 40..n - 36].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(read(&bad).is_none());
    // Length smaller than the footer.
    let mut bad = good.clone();
    bad[n - 40..n - 36].copy_from_slice(&10u32.to_le_bytes());
    assert!(read(&bad).is_none());
    // Record size running past the trailer: the walk gives up, the version is still reported.
    let mut bad = good.clone();
    bad[n - 78 + 2..n - 78 + 6].copy_from_slice(&u32::MAX.to_le_bytes());
    let t = read(&bad).expect("trailer");
    assert!(
        t.calibration.is_some(),
        "the scan still finds the calibration"
    );
    // Truncated at every length: never a panic.
    for cut in 0..good.len() {
        let _ = read(&good[..cut]);
    }
}

#[test]
fn calibration_of_the_four_real_cameras_parses() {
    let c = parse_calibration(X2).expect("x2");
    assert_eq!((c.eq_width, c.eq_height), (6080, 3040));
    assert_eq!(
        c.lenses[0],
        LensCalibration {
            radius: 1482.470,
            cx: 1513.140,
            cy: 1518.280,
            angles: [0.492, -1.413, -178.142]
        }
    );
    assert_eq!(c.lenses[1].cx, 4550.0);
    let c = parse_calibration(X5).expect("x5");
    assert_eq!((c.eq_width, c.eq_height), (10752, 5376));
    let c = parse_calibration(ONE_RS).expect("one rs");
    assert_eq!((c.eq_width, c.eq_height), (6528, 3264));
    assert_eq!(c.lenses[1].angles, [0.150, -0.366, 0.672]);
    let c = parse_calibration(X3).expect("x3");
    assert_eq!((c.eq_width, c.eq_height), (11904, 5952));
    let c = parse_calibration(X4).expect("x4");
    assert_eq!((c.eq_width, c.eq_height), (16000, 6000));
    // The trailing integer is optional.
    let short = X2.rsplit_once('_').unwrap().0;
    assert_eq!(parse_calibration(short), parse_calibration(X2));
}

#[test]
fn calibration_rejects_anything_else() {
    assert!(parse_calibration("").is_none());
    assert!(parse_calibration("1_1_2_3_4_5_6_7_8_9_10_11_12_13_14").is_none());
    assert!(parse_calibration("3_1482.470_1513.140").is_none());
    assert!(parse_calibration(&X2.replace("6080", "x")).is_none());
    assert!(parse_calibration(&X2.replace("_3040_", "_0_")).is_none());
    assert!(parse_calibration(&format!("{X2}_9")).is_none());
    assert!(parse_calibration(&X2.replace("1513.140", "NaN")).is_none());
}

#[test]
fn offset_v3_parses_real_coefficients_and_rejects_bad_strings() {
    let v3 = parse_offset_v3(X2_V3).expect("real ONE X2 offset_v3");
    assert_eq!((v3.eq_width, v3.eq_height), (6080, 3040));
    assert!((v3.lenses[0].xi - 1.728590).abs() < 1e-9);
    assert!((v3.lenses[0].fx - 2321.880).abs() < 1e-9);
    assert!((v3.lenses[0].fy - 2321.940).abs() < 1e-9);
    assert_eq!(v3.lenses[0].angles, [0.490, -1.578, -178.365]);
    assert_eq!(v3.lenses[0].k, [0.23391263, -0.15899757, -0.96212435]);
    assert_eq!(v3.lenses[0].p, [-0.00025045, -0.00007145]);
    assert_eq!(v3.lenses[1].translation, [0.000217, -0.000584, -0.019881]);
    assert_eq!(v3.lenses[1].k, [0.25523773, -0.30717510, -0.71009547]);
    assert_eq!(v3.lenses[1].p, [0.00047156, 0.00009364]);

    // Trailing token is optional (39 tokens vs 40 tokens).
    let short = X2_V3.rsplit_once('_').unwrap().0;
    assert_eq!(parse_offset_v3(short), Some(v3.clone()));

    assert!(parse_offset_v3("").is_none());
    assert!(parse_offset_v3(&X2_V3.replacen("2_", "1_", 1)).is_none());
    assert!(parse_offset_v3(&X2_V3.replace("1.728590", "-0.1")).is_none());
    assert!(parse_offset_v3(&X2_V3.replace("2321.880", "0.0")).is_none());
    assert!(parse_offset_v3(&X2_V3.replace("_6080_3040_41_", "_6080_0_41_")).is_none());
    assert!(parse_offset_v3(&X2_V3.replacen("_6080_3040_41_", "_6000_3040_41_", 1)).is_none());
    assert!(parse_offset_v3(&X2_V3.replace("2321.880", "NaN")).is_none());
    assert!(parse_offset_v3(&format!("{X2_V3}_extra")).is_none());
}

#[test]
fn trailer_extracts_file_group_record_types_and_offset_v3_from_descriptors_and_index() {
    let mut group = Vec::new();
    varint_field(&mut group, 1, 6);
    varint_field(&mut group, 2, 1);
    field(&mut group, 3, "GROUP-ABC-01");

    let mut meta = metadata("Insta360 ONE X2", X2);
    bytes_field(&mut meta, 26, &group);
    varint_field(&mut meta, 47, 3);
    field(&mut meta, 54, X2_V3);
    varint_field(&mut meta, 57, 3);
    varint_field(&mut meta, 58, 1);

    let check = |t: TrailerInfo| {
        assert_eq!(t.model.as_deref(), Some("Insta360 ONE X2"));
        assert_eq!(t.fov_type, Some(3));
        assert_eq!(t.focus_sensor, Some(3));
        assert_eq!(t.expect_output_type, Some(1));
        assert_eq!(t.offset_v3, parse_offset_v3(X2_V3));
        assert_eq!(
            t.file_group,
            Some(FileGroupInfo {
                kind: 6,
                index: 1,
                identify: Some("GROUP-ABC-01".to_string()),
            })
        );
    };

    // Standard per-record descriptors.
    check(read(&with_trailer(&[5u8; 200], &[record(1, 1, &meta)], 3)).expect("descriptor trailer"));

    // X5-style RECORD_INDEX table pointing at record 1 without per-record descriptors.
    let mut index = Vec::new();
    index.extend_from_slice(&[1u8, 1]);
    index.extend_from_slice(&(meta.len() as u32).to_le_bytes());
    index.extend_from_slice(&0u32.to_le_bytes());
    let body = [meta.clone(), record(0, 0, &index)].concat();
    let indexed = [vec![7u8; 64], body.clone(), footer(body.len(), 3)].concat();
    check(read(&indexed).expect("indexed trailer"));

    // Empty `identify` string inside FileGroupInfo maps to `None`; malformed nested bytes are ignored.
    let mut empty_id_group = Vec::new();
    varint_field(&mut empty_id_group, 1, 0);
    varint_field(&mut empty_id_group, 2, 0);
    field(&mut empty_id_group, 3, "");
    let mut partial = metadata("Insta360 ONE X2", X2);
    bytes_field(&mut partial, 26, &empty_id_group);
    field(&mut partial, 54, "bad_offset_v3");
    let t = read(&with_trailer(&[0u8; 64], &[record(1, 1, &partial)], 3)).expect("partial");
    assert_eq!(t.offset_v3, None);
    assert_eq!(
        t.file_group,
        Some(FileGroupInfo {
            kind: 0,
            index: 0,
            identify: None,
        })
    );

    let mut corrupt_group = metadata("Insta360 ONE X2", X2);
    bytes_field(&mut corrupt_group, 26, &[0xff, 0xff]);
    let t = read(&with_trailer(
        &[0u8; 64],
        &[record(1, 1, &corrupt_group)],
        3,
    ))
    .expect("corrupt");
    assert!(t.calibration.is_some());
    assert_eq!(t.file_group, None);
}

#[test]
fn scaled_calibration_maps_the_sensor_space_onto_the_video() {
    let c = parse_calibration(X5).unwrap();
    let s = c.scaled(1, 3840);
    let k = 3840.0 / 5376.0;
    assert!((s.cx - (8078.34 - 5376.0) * k).abs() < 1e-9);
    assert!((s.radius - 2651.758 * k).abs() < 1e-9);
    assert!((s.cy - 2692.770 * k).abs() < 1e-9);
    assert_eq!(s.angles, c.lenses[1].angles);
    let s0 = c.scaled(0, 3840);
    assert!((s0.cx - 2688.390 * k).abs() < 1e-9);
    // Out-of-range lens index does not panic.
    assert_eq!(c.scaled(7, 3840), s);
    // X4: each lens is 8000 x 6000 in the sensor space and the video keeps the centred square.
    let c = parse_calibration(X4).unwrap();
    assert!((c.in_own_image(0).cx - (4000.090 - 1000.0)).abs() < 1e-9);
    assert!((c.in_own_image(1).cx - (12000.570 - 9000.0)).abs() < 1e-9);
    assert!((c.scaled(1, 3840).cx - 3000.570 * 0.64).abs() < 1e-9);
}

#[test]
fn twin_of_swaps_the_lens_number_of_pair_files() {
    let p = Path::new(r"C:\clips\VID_20250901_103740_00_015.insv");
    assert_eq!(
        twin_of(p),
        Some(PathBuf::from(r"C:\clips\VID_20250901_103740_10_015.insv"))
    );
    let q = Path::new("VID_20250901_103740_10_015.INSV");
    assert_eq!(
        twin_of(q),
        Some(PathBuf::from("VID_20250901_103740_00_015.INSV"))
    );
    assert_eq!(twin_of(Path::new("LRV_20220625_140410_11_008.insv")), None);
    assert_eq!(twin_of(Path::new("LRV_20220625_140410_11_008.lrv")), None);
    assert_eq!(twin_of(Path::new("holiday.insv")), None);
    assert_eq!(twin_of(Path::new("VID_00_015.mp4")), None);
    assert_eq!(twin_of(Path::new("_00_015.insv")), None);
    assert_eq!(twin_of(Path::new("VID_x_00_.insv")), None);
    assert_eq!(twin_of(Path::new("")), None);
}

#[test]
fn an_lrv_preview_maps_to_its_full_quality_recording() {
    // Forward slashes: a separator on every platform, so the test runs on Linux too.
    let original = PathBuf::from("clips/VID_20220625_140410_00_008.insv");
    assert_eq!(
        lrv_original_of(Path::new("clips/LRV_20220625_140410_11_008.insv")),
        Some(original.clone())
    );
    assert_eq!(
        lrv_original_of(Path::new("clips/LRV_20220625_140410_11_008.lrv")),
        Some(original)
    );
    assert_eq!(
        lrv_original_of(Path::new("lrv_1_2_11_3.LRV")),
        Some(PathBuf::from("VID_1_2_00_3.insv"))
    );
    assert_eq!(
        lrv_original_of(Path::new("VID_20220625_140410_00_008.insv")),
        None
    );
    assert_eq!(
        lrv_original_of(Path::new("LRV_20220625_140410_10_008.insv")),
        None
    );
    assert_eq!(lrv_original_of(Path::new("LRV__11_008.insv")), None);
    assert_eq!(lrv_original_of(Path::new("LRV_11_008.insv")), None);
    assert_eq!(lrv_original_of(Path::new("LRV_x_11_.insv")), None);
    assert_eq!(lrv_original_of(Path::new("LRV_x_11_8.mp4")), None);
    assert_eq!(lrv_original_of(Path::new("")), None);
}

#[test]
fn the_lrv_next_to_a_recording_is_found_by_date_time_and_number() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("VID_20220625_140410_00_008.insv");
    for name in [
        "VID_20220625_140410_00_008.insv",
        "VID_20220625_140410_10_008.insv",
        "LRV_20220625_140410_11_009.insv",
        "LRV_20220625_150000_11_008.insv",
    ] {
        std::fs::write(dir.path().join(name), b"x").unwrap();
    }
    assert_eq!(lrv_of(&original), None);
    std::fs::write(dir.path().join("LRV_20220625_140410_11_008.insv"), b"x").unwrap();
    assert_eq!(
        lrv_of(&original),
        Some(dir.path().join("LRV_20220625_140410_11_008.insv"))
    );
    assert_eq!(
        lrv_of(&dir.path().join("missing_dir").join("VID_1_2_00_3.insv")),
        None
    );
}

#[test]
fn name_check_accepts_insv_and_lrv_in_any_case() {
    assert!(is_insta360_name(Path::new("a.insv")));
    assert!(is_insta360_name(Path::new("a.LRV")));
    assert!(!is_insta360_name(Path::new("a.mp4")));
    assert!(!is_insta360_name(Path::new("insv")));
}

// --- synthetic MP4 -------------------------------------------------------------------

fn trak(handler: &[u8; 4], entry_kind: &[u8; 4], w: u16, h: u16) -> Vec<u8> {
    let mut body = vec![0u8; 24];
    body.extend_from_slice(&w.to_be_bytes());
    body.extend_from_slice(&h.to_be_bytes());
    body.extend_from_slice(&[0u8; 50]);
    let entry = bx(entry_kind, &body);
    let stsd = full(b"stsd", &[&1u32.to_be_bytes()[..], &entry].concat());
    let stbl = bx(b"stbl", &stsd);
    let minf = bx(b"minf", &stbl);
    let hdlr = full(b"hdlr", &[&[0u8; 4][..], handler, &[0u8; 12]].concat());
    let mdia = bx(b"mdia", &[full(b"mdhd", &[0u8; 20]), hdlr, minf].concat());
    bx(b"trak", &[full(b"tkhd", &[0u8; 80]), mdia].concat())
}

fn mp4(traks: &[Vec<u8>]) -> Vec<u8> {
    let moov = bx(
        b"moov",
        &[full(b"mvhd", &[0u8; 96]), traks.concat()].concat(),
    );
    [
        bx(b"ftyp", b"isom\0\0\0\0isom"),
        bx(b"mdat", &vec![0u8; 20_000]),
        moov,
    ]
    .concat()
}

fn tracks_of(b: &[u8]) -> Option<Mp4Tracks> {
    read_tracks(&mut Cursor::new(b), b.len() as u64)
}

#[test]
fn lrv_offers_full_resolution_only_with_both_files_of_a_split_recording() {
    let dir = tempfile::tempdir().unwrap();
    let preview = dir.path().join("LRV_20220625_140410_11_008.lrv");
    let primary = dir.path().join("VID_20220625_140410_00_008.insv");
    let twin = dir.path().join("VID_20220625_140410_10_008.insv");
    assert_eq!(full_resolution_for_lrv(&preview), None);

    std::fs::write(&twin, []).unwrap();
    assert_eq!(full_resolution_for_lrv(&preview), None);
    std::fs::write(&primary, mp4(&[trak(b"vide", b"hvc1", 2880, 2880)])).unwrap();
    assert_eq!(full_resolution_for_lrv(&preview), Some(primary.clone()));
    assert_eq!(
        full_resolution_for_lrv(&preview.with_extension("INSV")),
        Some(primary.clone())
    );
    assert_eq!(full_resolution_for_lrv(&primary), None);
    assert_eq!(
        full_resolution_for_lrv(&dir.path().join("LRV_20220625_140410_11_009.lrv")),
        None
    );
    std::fs::remove_file(&twin).unwrap();
    std::fs::create_dir(&twin).unwrap();
    assert_eq!(full_resolution_for_lrv(&preview), None);
}

#[test]
fn full_resolution_lookup_ignores_letter_case_and_returns_the_disk_path() {
    let dir = tempfile::tempdir().unwrap();
    let preview = dir.path().join("LRV_20220625_140410_11_008.lrv");
    let primary = dir.path().join("VID_20220625_140410_00_008.INSV");
    let twin = dir.path().join("VID_20220625_140410_10_008.Insv");
    std::fs::write(&twin, []).unwrap();
    std::fs::write(&primary, mp4(&[trak(b"vide", b"hvc1", 2880, 2880)])).unwrap();
    assert_eq!(full_resolution_for_lrv(&preview), Some(primary.clone()));
    assert_eq!(file_ignoring_case(&twin), Some(twin));
    assert_eq!(
        file_ignoring_case(&dir.path().join("vid_missing_00_001.insv")),
        None
    );
}

#[test]
fn lrv_offers_full_resolution_for_a_single_original_with_both_lenses() {
    let dir = tempfile::tempdir().unwrap();
    let preview = dir.path().join("LRV_20250416_143628_11_005.insv");
    let primary = dir.path().join("VID_20250416_143628_00_005.insv");
    let front = trak(b"vide", b"hvc1", 3840, 3840);
    let meta = record(1, 1, &metadata("Insta360 X5", X2));
    let write = |rear| {
        let data = mp4(&[front.clone(), rear]);
        std::fs::write(
            &primary,
            with_trailer(&data, std::slice::from_ref(&meta), 3),
        )
        .unwrap();
    };

    write(trak(b"vide", b"mjpg", 3840, 3840));
    assert_eq!(full_resolution_for_lrv(&preview), None);
    write(trak(b"vide", b"hvc1", 1920, 1920));
    assert_eq!(full_resolution_for_lrv(&preview), None);
    write(trak(b"vide", b"hvc1", 3840, 3840));
    assert_eq!(full_resolution_for_lrv(&preview), Some(primary));
}

#[test]
fn mp4_with_two_video_tracks_audio_and_a_cover_lists_only_the_videos() {
    let b = mp4(&[
        trak(b"vide", b"hvc1", 3840, 3840),
        trak(b"soun", b"mp4a", 0, 0),
        trak(b"vide", b"mjpg", 1920, 960),
        trak(b"vide", b"hvc1", 3840, 3840),
    ]);
    let t = tracks_of(&b).expect("tracks");
    assert_eq!(
        t.video,
        vec![
            VideoTrack {
                width: 3840,
                height: 3840
            };
            2
        ]
    );
    assert!(t.audio);
}

#[test]
fn mp4_without_audio_and_truncated_mp4_do_not_panic() {
    let b = mp4(&[trak(b"vide", b"avc1", 736, 368)]);
    let t = tracks_of(&b).expect("tracks");
    assert_eq!(
        t.video,
        vec![VideoTrack {
            width: 736,
            height: 368
        }]
    );
    assert!(!t.audio);
    for cut in 0..b.len() {
        let _ = tracks_of(&b[..cut]);
    }
    assert!(tracks_of(&[0xffu8; 300]).is_none());
}

#[test]
fn a_sample_entry_that_runs_past_its_stsd_gives_no_picture_size() {
    let mut b = mp4(&[trak(b"vide", b"avc1", 736, 368)]);
    // The entry sits right after the `stsd` header (size, type, version, count): its size claims
    // far more than the `stsd` holds, so the width and height it carries are not read.
    let stsd = b.windows(4).position(|w| w == b"stsd").unwrap() - 4;
    b[stsd + 16..stsd + 20].copy_from_slice(&5000u32.to_be_bytes());
    let t = tracks_of(&b).expect("tracks");
    assert!(t.video.is_empty());
}

#[test]
fn inspect_classifies_files_on_disk() {
    let dir = std::env::temp_dir().join(format!("lanterna-insta360-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let meta = record(1, 1, &metadata("Insta360 ONE X2", X2));
    let video = |n: usize| mp4(&vec![trak(b"vide", b"avc1", 2880, 2880); n]);
    let with_audio = mp4(&[
        trak(b"vide", b"avc1", 2880, 2880),
        trak(b"soun", b"mp4a", 0, 0),
    ]);
    let write = |name: &str, data: Vec<u8>| {
        let p = dir.join(name);
        std::fs::write(&p, data).unwrap();
        p
    };

    // Pair: primary has the trailer.
    let p00 = write(
        "VID_20231218_150323_00_022.insv",
        with_trailer(&with_audio, std::slice::from_ref(&meta), 3),
    );
    let i = inspect(&p00).expect("pair");
    assert_eq!(
        i.layout,
        Layout::PairOfFiles {
            primary: p00.clone(),
            twin: None
        }
    );
    assert!(i.has_audio && i.trailer.is_some());
    let p10 = write("VID_20231218_150323_10_022.insv", with_audio.clone());
    let i = inspect(&p00).unwrap();
    assert_eq!(
        i.layout,
        Layout::PairOfFiles {
            primary: p00.clone(),
            twin: Some(p10.clone())
        }
    );
    // Opening the other lens reports the same primary and its trailer.
    let i = inspect(&p10).unwrap();
    assert_eq!(
        i.layout,
        Layout::PairOfFiles {
            primary: p00.clone(),
            twin: Some(p10.clone())
        }
    );
    assert_eq!(i.trailer.unwrap().model.as_deref(), Some("Insta360 ONE X2"));
    assert_eq!(i.video_tracks.len(), 1);
    std::fs::remove_file(&p00).unwrap();
    let i = inspect(&p10).unwrap();
    assert_eq!(
        i.layout,
        Layout::PairOfFiles {
            primary: p10.clone(),
            twin: None
        }
    );
    assert!(i.trailer.is_none());

    // Two tracks in one file.
    // An X5-style name (`_00_`) holding two tracks is one file, not a pair.
    let x5 = write(
        "VID_20250416_143628_00_005.insv",
        with_trailer(&video(2), std::slice::from_ref(&meta), 3),
    );
    assert_eq!(inspect(&x5).unwrap().layout, Layout::TwoTracks);
    let two = write(
        "VID_20250416_143628_00_005b.insv",
        with_trailer(&video(2), std::slice::from_ref(&meta), 3),
    );
    assert_eq!(inspect(&two).unwrap().layout, Layout::TwoTracks);
    // The second lens cannot be read: still one file with two tracks (one usable), not a pair
    // whose twin is missing.
    let broken = mp4(&[
        trak(b"vide", b"avc1", 2880, 2880),
        trak(b"vide", b"avc1", 0, 0),
    ]);
    let broken = write(
        "VID_20250416_143628_00_006.insv",
        with_trailer(&broken, std::slice::from_ref(&meta), 3),
    );
    let i = inspect(&broken).unwrap();
    assert_eq!(i.layout, Layout::TwoTracks);
    assert_eq!(
        i.video_tracks,
        vec![VideoTrack {
            width: 2880,
            height: 2880
        }]
    );
    // Side-by-side preview.
    let lrv = mp4(&[trak(b"vide", b"avc1", 736, 368)]);
    let lrv = write(
        "LRV_20220625_140410_11_008.insv",
        with_trailer(&lrv, std::slice::from_ref(&meta), 3),
    );
    assert_eq!(inspect(&lrv).unwrap().layout, Layout::SideBySide);
    // Not Insta360: no trailer, wrong extension, missing file.
    let plain = write("plain.insv", video(1));
    assert!(inspect(&plain).is_none());
    let mp4_file = write("clip.mp4", with_trailer(&video(2), &[meta], 3));
    assert!(inspect(&mp4_file).is_none());
    assert!(inspect(&dir.join("absent.insv")).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn name_check_accepts_osv_in_any_case_and_osv_is_never_a_pair_or_preview() {
    assert!(is_insta360_name(Path::new("CAM_20250715191201_0003_D.OSV")));
    assert!(is_insta360_name(Path::new("a.osv")));
    for n in ["CAM_1_00_001.osv", "CAM_1_10_001.OSV", "LRV_1_11_001.osv"] {
        assert_eq!(twin_of(Path::new(n)), None);
        assert_eq!(lrv_original_of(Path::new(n)), None);
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("CAM_1_10_001.osv");
    std::fs::write(&p, b"x").unwrap();
    std::fs::write(dir.path().join("CAM_1_00_001.osv"), b"x").unwrap();
    assert_eq!(primary_of(&p), p);
    assert!(!is_second_lens_file(&p));
    assert_eq!(lrv_of(&p), None);
}

#[test]
fn osv_with_two_equal_tracks_is_two_tracks_without_a_trailer() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, data: Vec<u8>| {
        let p = dir.path().join(name);
        std::fs::write(&p, data).unwrap();
        p
    };
    let two = mp4(&[
        trak(b"vide", b"hvc1", 3840, 3840),
        trak(b"vide", b"hvc1", 3840, 3840),
        trak(b"soun", b"mp4a", 0, 0),
    ]);
    let i = inspect(&write("CAM_20250715191201_0003_D.OSV", two)).expect("osv");
    assert_eq!(i.layout, Layout::TwoTracks);
    assert!(i.trailer.is_none() && i.has_audio);
    assert_eq!(
        i.video_tracks,
        vec![
            VideoTrack {
                width: 3840,
                height: 3840
            };
            2
        ]
    );
    // One track, or lenses of different sizes: not a dual fisheye.
    assert!(
        inspect(&write(
            "one.osv",
            mp4(&[trak(b"vide", b"hvc1", 3840, 3840)])
        ))
        .is_none()
    );
    let odd = mp4(&[
        trak(b"vide", b"hvc1", 3840, 3840),
        trak(b"vide", b"hvc1", 1920, 1920),
    ]);
    assert!(inspect(&write("odd.osv", odd)).is_none());
}

// --- motion data -------------------------------------------------------------------------

/// Metadata protobuf with the motion fields: first frame (24), 16-bit samples (62) and the
/// accelerometer range (65.1), each only when given.
fn imu_metadata(
    model: &str,
    first_frame: Option<u64>,
    raw: bool,
    acc_range: Option<u64>,
) -> Vec<u8> {
    let mut m = metadata(model, X5);
    if let Some(t) = first_frame {
        put_varint(&mut m, 24 << 3);
        put_varint(&mut m, t);
    }
    put_varint(&mut m, 62 << 3);
    put_varint(&mut m, u64::from(raw));
    if let Some(range) = acc_range {
        let mut inner = Vec::new();
        put_varint(&mut inner, 1 << 3);
        put_varint(&mut inner, range);
        put_varint(&mut inner, 2 << 3);
        put_varint(&mut inner, 2000);
        put_varint(&mut m, 65 << 3 | 2);
        put_varint(&mut m, inner.len() as u64);
        m.extend_from_slice(&inner);
    }
    m
}

/// 16-bit samples (timestamp, accelerometer in g at a 32 g range, a still gyroscope).
fn raw_samples(samples: &[(u64, [f64; 3])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (t, a) in samples {
        out.extend_from_slice(&t.to_le_bytes());
        for v in a {
            out.extend_from_slice(
                &((v * 1024.0).round() as i32 + 32768)
                    .clamp(0, 65535)
                    .to_le_bytes()[..2],
            );
        }
        out.extend_from_slice(&[0x00, 0x80, 0x00, 0x80, 0x00, 0x80]);
    }
    out
}

/// Double samples (timestamp, accelerometer in g, a still gyroscope).
fn double_samples(samples: &[(u64, [f64; 3])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (t, a) in samples {
        out.extend_from_slice(&t.to_le_bytes());
        for v in a.iter().chain(&[0.0; 3]) {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

/// `n` samples `step` apart from `t0`, all reading `a`.
fn steady(t0: u64, step: u64, n: u64, a: [f64; 3]) -> Vec<(u64, [f64; 3])> {
    (0..n).map(|i| (t0 + i * step, a)).collect()
}

fn up_of(b: &[u8]) -> Option<[f64; 3]> {
    read_up_reader(&mut Cursor::new(b), b.len() as u64)
}

fn assert_close(got: [f64; 3], want: [f64; 3]) {
    let n = norm(want);
    assert!(
        got.iter().zip(want).all(|(g, w)| (g - w / n).abs() < 2e-3),
        "{got:?} != {want:?}"
    );
}

#[test]
fn sixteen_bit_samples_give_the_up_direction_from_the_first_frame_on() {
    // 1 kHz in microseconds; the video starts 2 s in, after the camera was turned upright.
    let tilted = [-0.8, 0.0, 0.6];
    let mut s = steady(5_000_000, 1000, 2000, [0.0, 1.0, 0.0]);
    s.extend(steady(7_000_000, 1000, 12_000, tilted));
    let recs = [
        record(
            1,
            1,
            &imu_metadata("Insta360 X3", Some(7_000_000), true, Some(32)),
        ),
        record(3, 0, &raw_samples(&s)),
        record(10, 0, &[0u8; 35]),
    ];
    assert_close(
        up_of(&with_trailer(&[0u8; 100], &recs, 3)).expect("up"),
        tilted,
    );
    // Without the first frame the window starts with the samples and mixes both directions,
    // which disagree too much to give a level.
    let recs = [
        record(1, 1, &imu_metadata("Insta360 X3", None, true, Some(32))),
        record(3, 0, &raw_samples(&s)),
    ];
    assert!(up_of(&with_trailer(&[0u8; 100], &recs, 3)).is_none());
    // A first frame after the last sample means the clocks do not match: no level, rather than
    // one from the pre-roll.
    let recs = [
        record(
            1,
            1,
            &imu_metadata("Insta360 X3", Some(20_000_000), true, Some(32)),
        ),
        record(3, 0, &raw_samples(&s)),
    ];
    assert!(up_of(&with_trailer(&[0u8; 100], &recs, 3)).is_none());
}

#[test]
fn the_first_frame_is_found_even_when_the_sample_rate_is_uneven() {
    // A long pause in the samples puts the first frame far from where a steady rate would.
    let tilted = [-0.8, 0.0, 0.6];
    let mut s = steady(0, 1000, 5000, [0.0, 1.0, 0.0]);
    s.extend(steady(1_000_000_000, 1000, 12_000, tilted));
    let recs = [
        record(
            1,
            1,
            &imu_metadata("Insta360 X5", Some(1_000_000_000), true, Some(32)),
        ),
        record(3, 0, &raw_samples(&s)),
    ];
    assert_close(up_of(&with_trailer(&[], &recs, 3)).expect("up"), tilted);
}

#[test]
fn sixteen_bit_samples_without_a_range_are_measured_against_their_own_one_g() {
    let up = [0.2, -0.9, 0.1];
    let recs = [
        record(1, 1, &imu_metadata("Insta360 X5", None, true, None)),
        record(3, 0, &raw_samples(&steady(0, 1000, 3000, up))),
    ];
    assert_close(up_of(&with_trailer(&[], &recs, 3)).expect("up"), up);
}

#[test]
fn double_samples_in_milliseconds_give_the_up_direction() {
    // ONE X2: 500 Hz, timestamps in milliseconds, readings in g.
    let up = [0.7, -0.7, 0.1];
    let recs = [
        record(
            1,
            1,
            &imu_metadata("Insta360 ONE X2", Some(4414), false, None),
        ),
        record(3, 0, &double_samples(&steady(2808, 2, 9000, up))),
    ];
    assert_close(up_of(&with_trailer(&[1u8; 10], &recs, 3)).expect("up"), up);
}

#[test]
fn records_listed_only_in_the_record_index_are_found() {
    // X5 layout: the index closes the trailer and the records before it have no descriptors.
    let meta = imu_metadata("Insta360 X5", None, true, Some(32));
    let imu = raw_samples(&steady(0, 1000, 3000, [-1.0, 0.0, 0.0]));
    let mut index = Vec::new();
    for (id, at, len) in [(1u8, 0usize, meta.len()), (3, meta.len(), imu.len())] {
        index.extend_from_slice(&[id, 0]);
        index.extend_from_slice(&(len as u32).to_le_bytes());
        index.extend_from_slice(&(at as u32).to_le_bytes());
    }
    index.extend_from_slice(&[0u8; 10]);
    let body = [meta, imu, record(0, 0, &index)].concat();
    let file = [vec![7u8; 64], body.clone(), footer(body.len(), 3)].concat();
    assert_close(up_of(&file).expect("up"), [-1.0, 0.0, 0.0]);
    // An index entry that runs past the trailer is ignored.
    let mut bad = index.clone();
    bad[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    let body = [vec![0u8; 10], record(0, 0, &bad)].concat();
    assert!(up_of(&[body.clone(), footer(body.len(), 3)].concat()).is_none());
}

/// Feeds `try_read` every prefix and every suffix of `bytes` cut at multiples of `step`.
fn try_truncations(bytes: &[u8], step: usize, mut try_read: impl FnMut(&[u8])) {
    for cut in (0..bytes.len()).step_by(step) {
        try_read(&bytes[..cut]);
        try_read(&bytes[cut..]);
    }
}

/// `len` deterministic pseudo-random bytes (xorshift32 from `seed`).
fn noise_bytes(seed: u32, len: usize) -> Vec<u8> {
    let mut x = seed;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

#[test]
fn missing_truncated_or_garbage_motion_data_gives_no_up_and_never_panics() {
    let meta = record(1, 1, &imu_metadata("Insta360 X3", None, true, Some(32)));
    // No motion record, one sample only, no metadata.
    assert!(up_of(&with_trailer(&[], std::slice::from_ref(&meta), 3)).is_none());
    let one = record(3, 0, &raw_samples(&steady(0, 1000, 1, [0.0, 1.0, 0.0])));
    assert!(up_of(&with_trailer(&[], &[meta.clone(), one], 3)).is_none());
    let full = record(3, 0, &raw_samples(&steady(0, 1000, 3000, [0.0, 1.0, 0.0])));
    assert!(up_of(&with_trailer(&[], std::slice::from_ref(&full), 3)).is_none());
    // Every truncation of a good file, and garbage samples.
    let good = with_trailer(&[0u8; 32], &[meta.clone(), full], 3);
    assert!(up_of(&good).is_some());
    try_truncations(&good, 997, |bytes| {
        let _ = up_of(bytes);
    });
    let noise = noise_bytes(0x1234_5678, 60_000);
    let _ = up_of(&with_trailer(&[], &[meta.clone(), record(3, 0, &noise)], 3));
    let doubles = record(
        1,
        1,
        &imu_metadata("Insta360 ONE X2", Some(u64::MAX), false, None),
    );
    let _ = up_of(&with_trailer(&[], &[doubles, record(3, 0, &noise)], 3));
    // NaN readings are skipped, not averaged.
    let mut s = steady(0, 2, 6000, [1.0, 0.0, 0.0]);
    s[10].1 = [f64::NAN; 3];
    let nan = record(1, 1, &imu_metadata("Insta360 ONE X2", None, false, None));
    assert_close(
        up_of(&with_trailer(
            &[],
            &[nan, record(3, 0, &double_samples(&s))],
            3,
        ))
        .expect("up"),
        [1.0, 0.0, 0.0],
    );
}

#[test]
fn vibration_averages_out_and_accelerating_blocks_are_dropped() {
    // 1 kHz, gravity along -x with a strong 250 Hz vibration on every axis (a motorbike).
    let up = [-0.93, 0.17, 0.32];
    let shake = |i: u64| if i % 4 < 2 { 1.5 } else { -1.5 };
    let mut s: Vec<(u64, [f64; 3])> = (0..10_000)
        .map(|i| (i * 1000, up.map(|v| v + shake(i))))
        .collect();
    // 2 s of hard braking (an extra 0.5 g forward) are left out of the average.
    for (_, a) in &mut s[3000..5000] {
        a[1] += 0.5;
    }
    assert_close(up_from_samples(&s, true).expect("up"), up);
}

#[test]
fn a_camera_turning_all_the_time_or_in_free_fall_gives_no_up() {
    // Up turns a full circle in 10 s: the blocks disagree.
    let s: Vec<(u64, [f64; 3])> = (0..10_000)
        .map(|i| {
            let a = i as f64 / 10_000.0 * std::f64::consts::TAU;
            (i * 1000, [a.cos(), a.sin(), 0.0])
        })
        .collect();
    assert!(up_from_samples(&s, true).is_none());
    assert!(up_from_samples(&steady(0, 1000, 5000, [0.0, 0.0, 0.0]), true).is_none());
    assert!(up_from_samples(&steady(0, 1000, 5000, [0.0, 0.0, 0.0]), false).is_none());
    assert!(up_from_samples(&[], true).is_none());
    assert!(up_from_samples(&steady(7, 0, 100, [0.0, 1.0, 0.0]), true).is_none());
}

/// 16-bit samples `(timestamp, accelerometer counts, gyroscope counts)`, both offset by 32768.
fn raw_motion(samples: &[(u64, [i32; 3], [i32; 3])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (t, a, g) in samples {
        out.extend_from_slice(&t.to_le_bytes());
        for v in a.iter().chain(g) {
            out.extend_from_slice(&((v + 32768) as u16).to_le_bytes());
        }
    }
    out
}

/// The record's format and its samples as stored.
struct Motion {
    format: MotionFormat,
    samples: Vec<RawMotion>,
}

fn motion_of(b: &[u8]) -> Option<Motion> {
    let mut format = None;
    let samples = read_motion_reader(&mut Cursor::new(b), b.len() as u64, &|| false, |f| {
        format = Some(f);
        Some(|s| s)
    })?;
    Some(Motion {
        format: format?,
        samples,
    })
}

#[test]
fn the_whole_motion_record_gives_times_accelerations_and_rotations() {
    // 16-bit at 1 kHz in microseconds, 32 g and 2000 degrees per second full scale; the video
    // starts 1 ms after the second sample.
    let s: Vec<(u64, [i32; 3], [i32; 3])> = (0..5)
        .map(|i| {
            (
                7_000_000 + i * 1000,
                [-1024, 512, 0],
                [i as i32 * 100, -32768, 32767],
            )
        })
        .collect();
    let recs = [
        record(
            1,
            1,
            &imu_metadata("Insta360 X3", Some(7_002_000), true, Some(32)),
        ),
        record(3, 0, &raw_motion(&s)),
    ];
    let m = motion_of(&with_trailer(&[0u8; 100], &recs, 3)).expect("motion");
    assert!(m.format.sixteen_bit);
    assert_eq!(m.format.gyro_range, Some(2000.0));
    assert_eq!(m.samples.len(), 5);
    let times: Vec<f64> = m.samples.iter().map(|x| x.t).collect();
    assert!(
        times
            .iter()
            .zip([-0.002, -0.001, 0.0, 0.001, 0.002])
            .all(|(a, b)| (a - b).abs() < 1e-9),
        "{times:?}"
    );
    assert_eq!(m.samples[3].acc, [-1.0, 0.5, 0.0]);
    assert_eq!(m.samples[3].gyro, [300.0, -32768.0, 32767.0]);
    // Doubles in milliseconds (ONE X2): as stored; without a first frame the clock starts at
    // the first sample.
    let mut d = Vec::new();
    for i in 0..4u64 {
        d.extend_from_slice(&(2808 + 2 * i).to_le_bytes());
        for v in [0.1, -0.9, 0.2, 0.5 * i as f64, -1.25, 3.0] {
            d.extend_from_slice(&f64::to_le_bytes(v));
        }
    }
    let recs = [
        record(1, 1, &imu_metadata("Insta360 ONE X2", None, false, None)),
        record(3, 0, &d),
    ];
    let m = motion_of(&with_trailer(&[1u8; 10], &recs, 3)).expect("motion");
    assert!(!m.format.sixteen_bit);
    assert_eq!(m.format.gyro_range, None);
    assert_eq!(
        m.samples.iter().map(|x| x.t).collect::<Vec<_>>(),
        vec![0.0, 0.002, 0.004, 0.006]
    );
    assert_eq!(m.samples[2].acc, [0.1, -0.9, 0.2]);
    assert_eq!(m.samples[2].gyro, [1.0, -1.25, 3.0]);
}

#[test]
fn missing_truncated_or_garbage_motion_records_give_none_and_never_panic() {
    let s: Vec<(u64, [i32; 3], [i32; 3])> = (0..3000)
        .map(|i| (i * 1000, [0, -1024, 0], [5, -5, 0]))
        .collect();
    let meta = record(1, 1, &imu_metadata("Insta360 X5", None, true, Some(32)));
    let good = with_trailer(
        &[0u8; 32],
        &[meta.clone(), record(3, 0, &raw_motion(&s))],
        3,
    );
    assert_eq!(motion_of(&good).expect("motion").samples.len(), 3000);
    // No motion record, one sample, no accelerometer range for 16-bit samples, a first frame
    // after the last sample, a first sample more than MAX_MOTION_LATE after the first frame.
    assert!(motion_of(&with_trailer(&[], std::slice::from_ref(&meta), 3)).is_none());
    assert!(
        motion_of(&with_trailer(
            &[],
            &[meta.clone(), record(3, 0, &raw_motion(&s[..1]))],
            3
        ))
        .is_none()
    );
    let no_range = record(1, 1, &imu_metadata("Insta360 X5", None, true, None));
    assert!(
        motion_of(&with_trailer(
            &[],
            &[no_range, record(3, 0, &raw_motion(&s))],
            3
        ))
        .is_none()
    );
    let late = record(
        1,
        1,
        &imu_metadata("Insta360 X5", Some(10_000_000), true, Some(32)),
    );
    assert!(
        motion_of(&with_trailer(
            &[],
            &[late.clone(), record(3, 0, &raw_motion(&s))],
            3
        ))
        .is_none()
    );
    let shifted: Vec<(u64, [i32; 3], [i32; 3])> =
        s.iter().map(|(t, a, g)| (t + 13_500_000, *a, *g)).collect();
    assert!(
        motion_of(&with_trailer(
            &[],
            &[late.clone(), record(3, 0, &raw_motion(&shifted))],
            3
        ))
        .is_none(),
        "3.5 s late: mismatched clocks"
    );
    let in_time: Vec<(u64, [i32; 3], [i32; 3])> =
        s.iter().map(|(t, a, g)| (t + 12_500_000, *a, *g)).collect();
    assert_eq!(
        motion_of(&with_trailer(
            &[],
            &[late, record(3, 0, &raw_motion(&in_time))],
            3
        ))
        .expect("2.5 s late")
        .samples[0]
            .t,
        2.5
    );
    // Every truncation, and noise.
    try_truncations(&good, 499, |bytes| {
        let _ = motion_of(bytes);
    });
    let noise = noise_bytes(0x9e37_79b9, 40_000);
    let _ = motion_of(&with_trailer(&[], &[meta.clone(), record(3, 0, &noise)], 3));
    let doubles = record(
        1,
        1,
        &imu_metadata("Insta360 ONE X2", Some(u64::MAX), false, None),
    );
    assert!(
        motion_of(&with_trailer(
            &[],
            &[doubles.clone(), record(3, 0, &noise)],
            3
        ))
        .is_none_or(|m| m
            .samples
            .iter()
            .all(|s| s.t.is_finite() && s.acc.iter().chain(&s.gyro).all(|v| v.is_finite())))
    );
    assert!(motion_of(&noise).is_none());
}

#[test]
fn a_cancelled_motion_read_stops_between_chunks_and_a_refused_format_reads_nothing() {
    // More than one MOTION_CHUNK of 16-bit samples.
    let s: Vec<(u64, [i32; 3], [i32; 3])> = (0..220_000)
        .map(|i| (i * 1000, [0, -1024, 0], [5, -5, 0]))
        .collect();
    assert!(s.len() as u64 * 20 > MOTION_CHUNK);
    let file = with_trailer(
        &[0u8; 32],
        &[
            record(1, 1, &imu_metadata("Insta360 X3", None, true, Some(32))),
            record(3, 0, &raw_motion(&s)),
        ],
        3,
    );
    let read = |cancel_after: Option<usize>| {
        let seen = std::cell::Cell::new(0usize);
        let out = read_motion_reader(
            &mut Cursor::new(&file[..]),
            file.len() as u64,
            &|| cancel_after.is_some_and(|n| seen.get() >= n),
            |_| {
                Some(|m: RawMotion| {
                    seen.set(seen.get() + 1);
                    m.t
                })
            },
        );
        (out.map(|v| v.len()), seen.get())
    };
    assert_eq!(read(None), (Some(220_000), 220_000));
    // Cancelled after the first sample: the first chunk is converted, the second never read.
    let per_chunk = (MOTION_CHUNK / 20) as usize;
    assert_eq!(read(Some(1)), (None, per_chunk));
    // Cancelled before anything was read.
    assert_eq!(read(Some(0)), (None, 0));
    // A caller that does not want this format stops the read before any sample.
    let refused = read_motion_reader(
        &mut Cursor::new(&file[..]),
        file.len() as u64,
        &|| false,
        |f| f.gyro_range.is_none().then_some(|m: RawMotion| m.t),
    );
    assert_eq!(refused, None);
}

// --- real files (skipped when the sample folder is missing) --------------------------------

fn samples() -> Option<PathBuf> {
    let dir = camera_sample_root();
    if dir.is_dir() {
        Some(dir)
    } else {
        println!("SKIPPED: sample folder {} not found", dir.display());
        None
    }
}

fn timed(p: &Path) -> InsvInfo {
    let t = std::time::Instant::now();
    let i = inspect(p);
    println!("inspect {} took {:?}", p.display(), t.elapsed());
    i.unwrap_or_else(|| panic!("inspect {} failed", p.display()))
}

#[test]
fn real_insta360_files_are_recognised() {
    let Some(dir) = samples() else { return };
    let x3 = dir.join("zenodo").join("VID_20231218_150323_00_022.insv");
    if x3.is_file() {
        let i = timed(&x3);
        assert!(
            matches!(&i.layout, Layout::PairOfFiles { twin: Some(_), .. }),
            "{:?}",
            i.layout
        );
        let t = i.trailer.expect("trailer");
        assert!(t.calibration.is_some());
        assert_eq!(t.model.as_deref(), Some("Insta360 X3"));
        assert_eq!(i.video_tracks.len(), 1);
        assert!(i.has_audio);
    }
    let x5 = dir
        .join("insta360-x5")
        .join("VID_20250416_143628_00_005.insv");
    if x5.is_file() {
        let i = timed(&x5);
        assert_eq!(i.layout, Layout::TwoTracks);
        assert_eq!(
            i.video_tracks,
            vec![
                VideoTrack {
                    width: 3840,
                    height: 3840
                };
                2
            ]
        );
        assert_eq!(
            i.trailer.expect("trailer").model.as_deref(),
            Some("Insta360 X5")
        );
    }
    let lrv = dir
        .join("insta360-oners-1inch")
        .join("LRV_20220625_140410_11_008.insv");
    if lrv.is_file() {
        let i = timed(&lrv);
        assert_eq!(i.layout, Layout::SideBySide);
        assert_eq!(i.video_tracks.len(), 1);
        assert!(i.trailer.expect("trailer").calibration.is_some());
    }
}

#[test]
fn real_insta360_files_give_the_up_direction_of_their_motion_data() {
    let Some(dir) = samples() else { return };
    // Measured with an independent script over the first 10 s from the first frame.
    for (file, want) in [
        (
            "insta360-x5/VID_20250416_143628_00_005.insv",
            [-0.933, 0.173, 0.316],
        ),
        (
            "zenodo/VID_20231218_150323_00_022.insv",
            [-0.999, 0.018, 0.039],
        ),
        (
            "insta360-oners-1inch/VID_20220625_140410_00_008.insv",
            [-0.999, 0.016, 0.031],
        ),
        (
            "insta360-oners-1inch/LRV_20220625_140410_11_008.insv",
            [-0.999, 0.016, 0.031],
        ),
    ] {
        let p = dir.join(file);
        if !p.is_file() {
            continue;
        }
        let t = std::time::Instant::now();
        let up = read_up(&p).unwrap_or_else(|| panic!("no up direction in {file}"));
        println!("read_up {file} took {:?}: {up:?}", t.elapsed());
        assert!(
            up.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.01),
            "{file}: {up:?}"
        );
    }
}

#[test]
fn the_full_resolution_question_is_about_the_entry_that_starts_playing() {
    let dir = tempfile::tempdir().unwrap();
    let preview = dir.path().join("LRV_20220625_140410_11_008.lrv");
    let primary = dir.path().join("VID_20220625_140410_00_008.insv");
    let twin = dir.path().join("VID_20220625_140410_10_008.insv");
    let note = dir.path().join("notes.txt");
    std::fs::write(&preview, []).unwrap();
    std::fs::write(&note, []).unwrap();
    let other = dir.path().join("other.mp4");

    // Names only: an LRV that starts the open qualifies, whatever the disk holds.
    assert_eq!(preview_entry(std::slice::from_ref(&preview)), Some(0));
    assert_eq!(
        preview_entry(&[note.clone(), preview.clone(), other.clone()]),
        Some(1)
    );
    // A preview after another media file is not the one that starts playing.
    assert_eq!(preview_entry(&[other.clone(), preview.clone()]), None);
    assert_eq!(preview_entry(std::slice::from_ref(&primary)), None);
    assert_eq!(preview_entry(&[dir.path().join("LRV_clip.mp4")]), None);
    assert_eq!(
        preview_entry(&[PathBuf::from("http://host/LRV_20220625_140410_11_008.lrv")]),
        None
    );
    assert_eq!(preview_entry(&[]), None);

    // With the disk: the original has to be there and complete.
    assert_eq!(full_resolution_offer(std::slice::from_ref(&preview)), None);
    std::fs::write(&twin, []).unwrap();
    std::fs::write(&primary, mp4(&[trak(b"vide", b"hvc1", 2880, 2880)])).unwrap();
    assert_eq!(
        full_resolution_offer(std::slice::from_ref(&preview)),
        Some((0, primary.clone()))
    );
    assert_eq!(
        full_resolution_offer(&[note, preview, other]),
        Some((1, primary))
    );
}
