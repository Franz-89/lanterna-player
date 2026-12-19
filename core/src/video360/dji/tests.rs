use super::*;
use crate::video360::test_support::{
    existing_camera_sample, mp4_box as bx, mp4_full_box as full, put_varint,
};
use std::io::Cursor;

fn real_sample() -> Option<std::path::PathBuf> {
    existing_camera_sample("dji-osmo360/CAM_20250715191201_0003_D.OSV")
}

// ---- protobuf and MP4 builders

fn var(v: u64) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, v);
    out
}

fn vi(n: u32, v: u64) -> Vec<u8> {
    [var(u64::from(n) << 3), var(v)].concat()
}

fn f32f(n: u32, x: f32) -> Vec<u8> {
    [var(u64::from(n) << 3 | 5), x.to_le_bytes().to_vec()].concat()
}

fn len(n: u32, b: &[u8]) -> Vec<u8> {
    [var(u64::from(n) << 3 | 2), var(b.len() as u64), b.to_vec()].concat()
}

/// `DewarpParams` of the real clip's slave lens, with `fx` and the tangential terms changeable.
fn lens_msg(fx: f32, tangential: Option<[f32; 2]>) -> Vec<u8> {
    let mut m = Vec::new();
    for (n, x) in [
        (1, fx),
        (2, 1046.17),
        (3, 1920.85),
        (4, 1916.73),
        (5, 0.068134),
        (6, -0.013797),
        (7, 0.0117944),
        (8, -0.00733225),
        (10, 3840.0),
        (11, 3840.0),
        (12, 179.546),
        (13, 90.6169),
        (14, -1.35563),
        (15, 0.00104408),
    ] {
        m.extend(f32f(n, x));
    }
    if let Some(p) = tangential {
        m.extend(len(20, &[p[0].to_le_bytes(), p[1].to_le_bytes()].concat()));
    }
    m
}

/// A first `djmd` sample: `ClipMeta` of `product` (and IMU rate), `StreamMeta` with the lens slots.
fn first_sample(product: &str, slots: &[(u32, Vec<u8>)], mode: Option<u64>) -> Vec<u8> {
    let proto: &[u8] = if product.contains("360") && !product.contains("II") {
        b"dvtm_oq101.proto"
    } else {
        b"dvtm_other.proto"
    };
    let header = [len(1, proto), len(10, product.as_bytes())].concat();
    let clip = [len(1, &header), len(10, &vi(1, 1000))].concat();
    let pano: Vec<u8> = slots.iter().flat_map(|(n, m)| len(*n, m)).collect();
    let mut stream = len(6, &pano);
    if let Some(m) = mode {
        stream.extend(vi(7, m));
    }
    [len(1, &clip), len(2, &stream)].concat()
}

/// A later sample: one `FrameMeta` with the attitude packet.
fn frame_sample(stamp: u32, quaternions: &[[f32; 4]]) -> Vec<u8> {
    let mut att = vi(1, u64::from(stamp));
    for q in quaternions {
        let msg: Vec<u8> = q
            .iter()
            .enumerate()
            .flat_map(|(i, x)| f32f(i as u32 + 1, *x))
            .collect();
        att.extend(len(3, &msg));
    }
    let fused = len(1, &att);
    let imu = len(2, &fused);
    len(3, &len(3, &imu))
}

fn be(v: u32) -> Vec<u8> {
    v.to_be_bytes().to_vec()
}

/// An MP4 with a decoy video track and a `djmd` track holding `samples`, `per_chunk` samples to a
/// chunk. Samples are stored back to back after a decoy `free` box.
fn mp4(samples: &[Vec<u8>], per_chunk: usize) -> Vec<u8> {
    let ftyp = bx(b"ftyp", b"isom\0\0\0\0");
    let data: Vec<u8> = samples.concat();
    let first = (ftyp.len() + 8) as u32;
    let mut offsets = Vec::new();
    let mut at = first;
    for chunk in samples.chunks(per_chunk) {
        offsets.push(at);
        at += chunk.iter().map(|s| s.len() as u32).sum::<u32>();
    }
    let sizes: Vec<u8> = samples.iter().flat_map(|s| be(s.len() as u32)).collect();
    let stbl = [
        full(b"stsd", &[be(1), bx(b"djmd", &[0u8; 8])].concat()),
        full(
            b"stsc",
            &[be(1), be(1), be(per_chunk as u32), be(1)].concat(),
        ),
        full(b"stsz", &[be(0), be(samples.len() as u32), sizes].concat()),
        full(
            b"stco",
            &[
                be(offsets.len() as u32),
                offsets.iter().flat_map(|o| be(*o)).collect(),
            ]
            .concat(),
        ),
    ]
    .concat();
    let trak = |entry: &[u8; 4], stbl: &[u8]| {
        let stsd = full(b"stsd", &[be(1), bx(entry, &[0u8; 8])].concat());
        let stbl = if entry == b"djmd" {
            bx(b"stbl", stbl)
        } else {
            bx(b"stbl", &stsd)
        };
        bx(b"trak", &bx(b"mdia", &bx(b"minf", &stbl)))
    };
    let moov = bx(
        b"moov",
        &[trak(b"hvc1", &[]), trak(b"djmd", &stbl)].concat(),
    );
    [ftyp, bx(b"mdat", &data), moov].concat()
}

fn slots_for(product: &str) -> Vec<u8> {
    first_sample(
        product,
        &[
            (1, lens_msg(1046.38, Some([-0.0005, 0.0006]))),
            (2, lens_msg(1048.03, Some([-0.0005, 0.0006]))),
        ],
        None,
    )
}

/// A first `djmd` sample of the wa530 schema: the product name and proto file name in the header,
/// the IMU rate at `ClipMeta` field 8, the lens slots at `StreamMeta` field 5, the mode at 6.
fn wa_first_sample(
    product: &str,
    proto: &str,
    slots: &[(u32, Vec<u8>)],
    mode: Option<u64>,
) -> Vec<u8> {
    let header = [len(1, proto.as_bytes()), len(10, product.as_bytes())].concat();
    let clip = [len(1, &header), len(8, &vi(1, 1000))].concat();
    let pano: Vec<u8> = slots.iter().flat_map(|(n, m)| len(*n, m)).collect();
    let mut stream = len(5, &pano);
    if let Some(m) = mode {
        stream.extend(vi(6, m));
    }
    [len(1, &clip), len(2, &stream)].concat()
}

/// A wa530 frame: raw readings `(gyroscope, accelerometer)` from `stamp` (microseconds) and, when
/// given, the single fused attitude (`DeviceAttitude`, field 4) with its own timestamp.
fn wa_frame_sample(
    stamp: u64,
    raw: &[([f32; 3], [f32; 3])],
    fused: Option<(u32, &[[f32; 4]])>,
) -> Vec<u8> {
    let mut imu = Vec::new();
    if let Some((t, quaternions)) = fused {
        let mut att = vi(1, u64::from(t));
        for q in quaternions {
            let msg: Vec<u8> = q
                .iter()
                .enumerate()
                .flat_map(|(i, x)| f32f(i as u32 + 1, *x))
                .collect();
            att.extend(len(3, &msg));
        }
        imu.extend(len(4, &att));
    }
    let mut r = vi(1, stamp);
    for (g, a) in raw {
        let msg: Vec<u8> = g
            .iter()
            .chain(a)
            .enumerate()
            .flat_map(|(i, x)| f32f(i as u32 + 1, *x))
            .collect();
        r.extend(len(2, &msg));
    }
    imu.extend(len(5, &r));
    len(3, &len(3, &imu))
}

// ---- tests

#[test]
fn damaged_and_truncated_samples_give_none_and_never_panic() {
    let good = slots_for("Osmo 360");
    assert!(parse_calibration(&good).is_some());
    for n in 0..good.len() {
        assert_eq!(parse_calibration(&good[..n]), None, "prefix of {n} bytes");
    }
    for junk in [
        &[0xffu8; 40][..],
        &[0x0a, 0xff, 0xff, 0xff, 0xff, 0x0f][..],
        &[0x0b, 0x01][..],
        &[0x00][..],
        &[][..],
    ] {
        assert_eq!(parse_calibration(junk), None);
        assert!(fields(junk).count() <= 1);
    }
    // Flipping any single byte never panics (it may still parse).
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 0xa5;
        let _ = parse_calibration(&bad);
    }
    assert_eq!(
        read_calibration_reader(&mut Cursor::new(&good[..]), good.len() as u64),
        None
    );
    assert_eq!(
        read_motion_reader(&mut Cursor::new(&[1u8, 2, 3][..]), 3),
        None
    );
}

#[test]
fn only_the_osmo_360_schema_is_read() {
    assert!(parse_calibration(&slots_for("Osmo 360")).is_some());
    assert!(parse_calibration(&slots_for("DJI Osmo360")).is_some());
    assert_eq!(parse_calibration(&slots_for("Osmo Action 5")), None);
    // The wa530 products need the wa530 layout: the Osmo 360's slots (field 6) are not read for them.
    assert_eq!(parse_calibration(&slots_for("Osmo 360 II")), None);
}

#[test]
fn the_schema_is_chosen_by_product_name_then_by_proto_file_name() {
    let schema = |product: &str, proto: &str| {
        let header = [len(1, proto.as_bytes()), len(10, product.as_bytes())].concat();
        Schema::of_clip(&len(1, &header))
    };
    for product in ["Osmo 360", "DJI Osmo360", "DJI OSMO 360"] {
        assert_eq!(
            schema(product, "dvtm_OQ101.proto"),
            Some(Schema::Oq101),
            "{product}"
        );
        // The product name wins over a proto file name of the other schema.
        assert_eq!(
            schema(product, "dvtm_wa530.proto"),
            Some(Schema::Oq101),
            "{product}"
        );
    }
    for product in [
        "Osmo 360 II",
        "DJI Osmo 360 II",
        "Osmo 360 Air",
        "DJI Avata360",
        "DJI Avata 360",
    ] {
        assert_eq!(
            schema(product, "dvtm_OQ102.proto"),
            Some(Schema::Wa530),
            "{product}"
        );
        assert_eq!(
            schema(product, "dvtm_oq101.proto"),
            Some(Schema::Wa530),
            "{product}"
        );
    }
    // An unknown product name falls back on the proto file name, and "OQ102" says nothing.
    assert_eq!(
        schema("Some Camera", "dvtm_oq101.proto"),
        Some(Schema::Oq101)
    );
    assert_eq!(schema("", "dvtm_wa530.proto"), Some(Schema::Wa530));
    assert_eq!(schema("Some Camera", "dvtm_OQ102.proto"), None);
    assert_eq!(schema("Osmo Action 5", "dvtm_ac203.proto"), None);
    assert_eq!(Schema::of_clip(&[]), None);
}

#[test]
fn the_wa530_master_lens_is_on_track_0_and_the_osmo_360_s_on_track_1() {
    let lens = |fx: f32| lens_msg(fx, Some([0.1, 0.1]));
    // Field 1 is the slave, 2 the master, in both schemas.
    let wa = wa_first_sample(
        "Osmo 360 II",
        "dvtm_OQ102.proto",
        &[(1, lens(1000.0)), (2, lens(1001.0))],
        None,
    );
    let c = parse_calibration(&wa).expect("wa530");
    assert_eq!(c.lenses.map(|l| l.fx.round()), [1001.0, 1000.0]);
    let oq = first_sample("Osmo 360", &[(1, lens(1000.0)), (2, lens(1001.0))], None);
    assert_eq!(
        parse_calibration(&oq)
            .expect("oq101")
            .lenses
            .map(|l| l.fx.round()),
        [1000.0, 1001.0]
    );
    assert_eq!(
        (Schema::Wa530.master_track(), Schema::Oq101.master_track()),
        (0, 1)
    );
    // The housing mode is field 6 of the wa530 StreamMeta (1: lens guards, pair 3).
    let pair = |n: u32, fx: f32| [(n, lens(fx)), (n + 1, lens(fx + 1.0))];
    let all: Vec<_> = pair(1, 100.0).into_iter().chain(pair(5, 500.0)).collect();
    let guards =
        parse_calibration(&wa_first_sample("Osmo 360 Air", "x", &all, Some(1))).expect("guards");
    assert_eq!(guards.lenses.map(|l| l.fx.round()), [501.0, 500.0]);
    // The wa530 rate is field 8 of ClipMeta, not 10.
    let mut rate_in_oq_field = wa_first_sample("Osmo 360 II", "x", &[(1, lens(1.0))], None);
    rate_in_oq_field.extend(len(1, &len(10, &vi(1, 1000))));
    let file = mp4(&[rate_in_oq_field], 1);
    assert_eq!(
        read_motion_reader(&mut Cursor::new(&file[..]), file.len() as u64),
        None
    );
}

#[test]
fn wa530_motion_comes_from_the_raw_readings_with_the_fused_attitude_beside_them() {
    let theta = 0.001f32;
    let q = |i: f32| [(i * theta / 2.0).cos(), 0.0, 0.0, (i * theta / 2.0).sin()];
    let reading = |gz: f32| ([0.0, 0.0, gz], [0.0, 0.0, -1.0]);
    let mut p0 = wa_first_sample(
        "Osmo 360 II",
        "dvtm_OQ102.proto",
        &[(1, lens_msg(1000.0, None)), (2, lens_msg(1001.0, None))],
        None,
    );
    // Raw readings with their own timestamp (microseconds); the fused attitude's stamp is the one
    // that places them when it is there.
    p0.extend(wa_frame_sample(
        5_000_000,
        &[reading(1.0), reading(2.0), reading(3.0)],
        Some((100, &[q(0.0), q(1.0), q(2.0)])),
    ));
    // No fused attitude in this frame: the raw timestamp places the readings (2000 us later); one
    // reading is not finite and is skipped.
    let p1 = wa_frame_sample(
        5_002_100,
        &[reading(4.0), ([f32::NAN, 0.0, 0.0], [0.0; 3]), reading(6.0)],
        None,
    );
    // Not even raw readings: skipped.
    let p2 = len(3, &len(3, &[]));
    let file = mp4(&[p0, p1, p2], 2);
    let m = read_motion_reader(&mut Cursor::new(&file[..]), file.len() as u64).expect("motion");
    assert_eq!(m.rate_hz, 1000.0);
    // Packet 1 has no stamp from the attitude: its timestamp (truncated to 32 bits) is compared with
    // packet 0's fused one, so only its readings' order and spacing are asserted.
    assert_eq!(m.samples.len(), 5);
    assert_eq!(
        m.samples.iter().map(|s| s.frame).collect::<Vec<_>>(),
        vec![0, 0, 0, 1, 1]
    );
    let t: Vec<i64> = m.samples.iter().map(|s| s.t_us).collect();
    assert_eq!(&t[..3], &[0, 1000, 2000]);
    assert_eq!(t[4] - t[3], 2000);
    // The gyroscope is the raw one (not derived from the attitudes) and the accelerometer is kept.
    assert_eq!(
        m.samples.iter().map(|s| s.gyro[2]).collect::<Vec<_>>(),
        vec![1.0, 2.0, 3.0, 4.0, 6.0]
    );
    assert!(m.samples.iter().all(|s| s.acc == Some([0.0, 0.0, -1.0])));
    // The fused attitude is as stored where there is one, the identity where there is none.
    assert!((m.samples[1].attitude[3] - (theta / 2.0).sin() as f64).abs() < 1e-7);
    assert_eq!(m.samples[3].attitude, [1.0, 0.0, 0.0, 0.0]);
    // The Osmo 360 keeps deriving the gyroscope and has no accelerometer.
    let oq = mp4(
        &[{
            let mut p = slots_for("Osmo 360");
            p.extend(frame_sample(0, &[q(0.0), q(1.0)]));
            p
        }],
        1,
    );
    let m = read_motion_reader(&mut Cursor::new(&oq[..]), oq.len() as u64).expect("oq101");
    assert!(m.samples.iter().all(|s| s.acc.is_none()));
    assert!((m.samples[1].gyro[2] - 1.0).abs() < 1e-3);
}

#[test]
fn the_pair_is_chosen_by_housing_mode_then_by_order() {
    let pair = |a: u32, fx: f32| {
        [
            (a, lens_msg(fx, Some([0.1, 0.1]))),
            (a + 1, lens_msg(fx + 1.0, Some([0.1, 0.1]))),
        ]
    };
    let fx_of = |slots: &[(u32, Vec<u8>)], mode| {
        parse_calibration(&first_sample("Osmo 360", slots, mode))
            .map(|c| c.lenses.map(|l| l.fx.round()))
    };
    let all: Vec<_> = [
        (1, 100.0),
        (3, 300.0),
        (5, 500.0),
        (7, 700.0),
        (9, 900.0),
        (11, 1100.0),
    ]
    .into_iter()
    .flat_map(|(a, fx)| pair(a, fx))
    .collect();
    // Slave (odd field) is track 0, master track 1.
    assert_eq!(fx_of(&all, None), Some([100.0, 101.0]));
    assert_eq!(fx_of(&all, Some(1)), Some([500.0, 501.0]));
    assert_eq!(fx_of(&all, Some(2)), Some([900.0, 901.0]));
    // Without the first pair, and with half a pair in front: the next filled non-housing pair.
    let rest: Vec<_> = all.iter().filter(|(n, _)| *n >= 4).cloned().collect();
    assert_eq!(fx_of(&rest, None), Some([1100.0, 1101.0]));
    let half: Vec<_> = pair(1, 100.0)
        .into_iter()
        .take(1)
        .chain(pair(3, 300.0))
        .collect();
    assert_eq!(fx_of(&half, None), Some([300.0, 301.0]));
    // A housing mode whose pair is missing falls back to the bare camera.
    assert_eq!(fx_of(&pair(1, 100.0), Some(2)), Some([100.0, 101.0]));
    // Only housing pairs: nothing.
    let housing: Vec<_> = pair(5, 500.0).into_iter().chain(pair(7, 700.0)).collect();
    assert_eq!(fx_of(&housing, None), None);
    // A slot without a focal length is not filled.
    let empty = [(1, lens_msg(0.0, None)), (2, lens_msg(1000.0, None))];
    assert_eq!(fx_of(&empty, None), None);
}

#[test]
fn without_tangential_terms_k3_and_k4_are_not_radial() {
    let k = |m: Vec<u8>| parse_lens(&m).k;
    let with = k(lens_msg(1000.0, Some([-0.0005, 0.0006])));
    assert!(
        (with[2] - 0.0117944).abs() < 1e-7
            && (with[3] + 0.00733225).abs() < 1e-7
            && (with[4] - 0.00104408).abs() < 1e-8,
        "{with:?}"
    );
    for none in [
        k(lens_msg(1000.0, None)),
        k(lens_msg(1000.0, Some([0.0, 0.0]))),
    ] {
        assert_eq!((none[2], none[3]), (0.0, 0.0));
        assert!((none[0] - 0.068134).abs() < 1e-7 && (none[4] - 0.00104408).abs() < 1e-8);
    }
    // Repeated unpacked fixed32 values count as well.
    let mut m = lens_msg(1000.0, None);
    m.extend(f32f(20, 0.001));
    assert!((parse_lens(&m).k[2] - 0.0117944).abs() < 1e-7);
}

fn real_lens() -> LensModel {
    let l = parse_lens(&lens_msg(1046.38, Some([-0.0005, 0.0006])));
    LensModel { fy: 1046.17, ..l }
}

#[test]
fn the_usable_field_is_where_the_polynomial_reaches_the_nearest_edge() {
    let slave = real_lens();
    let slave_fov = slave.usable_half_fov().expect("fov");
    // The step of 0.01 degree after the exact 99.105 where fx * theta_d reaches the nearest edge (cy).
    assert!((slave_fov - 99.11).abs() < 0.0011, "{slave_fov}");
    let master = LensModel {
        fx: 1048.03,
        cx: 1910.77,
        cy: 1916.24,
        k: [0.0644356, -0.00886799, 0.00849704, -0.00639127, 0.000955506],
        ..slave.clone()
    };
    let master_fov = master.usable_half_fov().expect("fov");
    assert!((master_fov - 98.56).abs() < 0.0011, "{master_fov}");
    // Equidistant lens with its image circle 1000 px in radius, 500 px/rad: reaches it at 2 rad.
    let plain = LensModel {
        fx: 500.0,
        cx: 1000.0,
        cy: 1000.0,
        width: 2000.0,
        height: 2000.0,
        k: [0.0; 5],
        ..slave.clone()
    };
    assert!((plain.usable_half_fov().unwrap() - 2.0f64.to_degrees()).abs() < 0.011);
    // Never reaches the edge within 180 degrees: unusable. Folds back first: stops at the fold.
    assert_eq!(
        LensModel {
            fx: 100.0,
            ..plain.clone()
        }
        .usable_half_fov(),
        None
    );
    let fold = LensModel {
        fx: 300.0,
        k: [-0.5, 0.0, 0.0, 0.0, 0.0],
        ..plain
    };
    // theta_d = t (1 - 0.5 t^2) peaks at t = sqrt(2/3) = 46.8 degrees, below the target.
    assert!((fold.usable_half_fov().unwrap() - 46.77).abs() < 0.05);
    assert_eq!(LensModel { cx: -5.0, ..slave }.usable_half_fov(), None);
}

#[test]
fn dji_angles_become_the_view_lens_angles() {
    let close = |got: (f64, f64, f64), want: (f64, f64, f64)| {
        assert!(
            (got.0 - want.0).abs() < 1e-3
                && (got.1 - want.1).abs() < 1e-3
                && (got.2 - want.2).abs() < 1e-3,
            "{got:?} {want:?}"
        );
    };
    close(
        view_angles(179.546, 90.6169, -1.35563),
        (-179.5607, 0.6275, -1.3557),
    );
    close(
        view_angles(-0.522708, 90.5975, 0.403851),
        (0.5185, 0.6012, -0.4039),
    );
    close(view_angles(0.0, 90.0, 0.0), (0.0, 0.0, 0.0));
}

#[test]
fn a_synthetic_file_gives_calibration_and_motion() {
    let theta = 0.001f32; // radians per reading about z
    let q = |i: f32| [(i * theta / 2.0).cos(), 0.0, 0.0, (i * theta / 2.0).sin()];
    // Packet 0 also carries ClipMeta/StreamMeta (as in the real file); packet 1's timestamp wraps.
    let mut p0 = slots_for("Osmo 360");
    p0.extend(frame_sample(u32::MAX - 999, &[q(0.0), q(1.0), q(2.0)]));
    let mut neg = q(5.0);
    for x in &mut neg {
        *x = -*x;
    }
    // The sign flip must not show up as a spin; a NaN and a zero reading are skipped.
    let p1 = frame_sample(
        1000,
        &[
            q(3.0),
            q(4.0),
            neg,
            [f32::NAN, 0.0, 0.0, 0.0],
            [0.0; 4],
            q(6.0),
        ],
    );
    let p2 = vec![0xffu8; 5];
    for per_chunk in [1, 2, 3] {
        let file = mp4(&[p0.clone(), p1.clone(), p2.clone()], per_chunk);
        let n = file.len() as u64;
        let cal = read_calibration_reader(&mut Cursor::new(&file[..]), n).expect("calibration");
        assert_eq!(cal.lenses[0].fx.round(), 1046.0);
        assert_eq!(cal.lenses[1].fx.round(), 1048.0);
        let m = read_motion_reader(&mut Cursor::new(&file[..]), n).expect("motion");
        assert_eq!(m.rate_hz, 1000.0);
        let t: Vec<i64> = m.samples.iter().map(|s| s.t_us).collect();
        let frames: Vec<u32> = m.samples.iter().map(|s| s.frame).collect();
        // Packet 1 starts 2000 us after packet 0 across the wrap; its 6 readings (two skipped) keep their slots.
        assert_eq!(
            t,
            vec![0, 1000, 2000, 2000, 3000, 4000, 7000],
            "{per_chunk}"
        );
        assert_eq!(frames, vec![0, 0, 0, 1, 1, 1, 1]);
        assert_eq!(m.samples[0].gyro, [0.0; 3]);
        // 0.001 rad per reading, 1000 readings per second: 1 rad/s about z (in the quaternion's frame).
        for s in &m.samples[1..3] {
            assert!(
                (s.gyro[2] - 1.0).abs() < 1e-3 && s.gyro[0].abs() < 1e-6 && s.gyro[1].abs() < 1e-6,
                "{:?}",
                s.gyro
            );
        }
        // The negated reading is stored as it was, and still spins the same way.
        assert!(m.samples[5].attitude[0] < 0.0);
        assert!(
            (m.samples[5].gyro[2] - 1.0).abs() < 1e-3,
            "{:?}",
            m.samples[5].gyro
        );
        assert!(
            m.samples
                .iter()
                .all(|s| s.gyro.iter().all(|g| g.is_finite()))
        );
    }
}

#[test]
fn the_motion_needs_a_sampling_rate() {
    let header = len(1, &len(10, b"Osmo 360"));
    let p0 = [len(1, &header), frame_sample(0, &[[1.0, 0.0, 0.0, 0.0]])].concat();
    let file = mp4(&[p0], 1);
    assert_eq!(
        read_motion_reader(&mut Cursor::new(&file[..]), file.len() as u64),
        None
    );
}

#[test]
fn a_file_without_a_djmd_track_has_neither() {
    let file = bx(
        b"moov",
        &bx(
            b"trak",
            &bx(
                b"mdia",
                &bx(
                    b"minf",
                    &bx(
                        b"stbl",
                        &full(b"stsd", &[be(1), bx(b"hvc1", &[0u8; 8])].concat()),
                    ),
                ),
            ),
        ),
    );
    assert_eq!(
        read_calibration_reader(&mut Cursor::new(&file[..]), file.len() as u64),
        None
    );
    assert_eq!(
        read_motion_reader(&mut Cursor::new(&file[..]), file.len() as u64),
        None
    );
    assert_eq!(read_calibration(Path::new("Z:/missing/file.osv")), None);
    assert_eq!(read_motion(Path::new("Z:/missing/file.osv")), None);
}

#[test]
fn the_real_osmo_360_clip_has_its_calibration() {
    let Some(p) = real_sample() else { return };
    let c = read_calibration(&p).expect("calibration");
    let (slave, master) = (&c.lenses[0], &c.lenses[1]);
    let near = |a: f64, b: f64, tol: f64| (a - b).abs() <= tol;
    assert!(
        near(slave.fx, 1046.38, 0.01)
            && near(slave.cx, 1920.85, 0.01)
            && near(slave.cy, 1916.73, 0.01),
        "{slave:?}"
    );
    assert!(
        near(master.fx, 1048.03, 0.01)
            && near(master.cx, 1910.77, 0.01)
            && near(master.cy, 1916.24, 0.01),
        "{master:?}"
    );
    assert!(
        near(slave.k[0], 0.068134, 1e-6)
            && near(slave.k[2], 0.0117944, 1e-6)
            && near(slave.k[4], 0.00104408, 1e-7)
    );
    assert!(near(master.k[0], 0.0644356, 1e-6) && near(master.k[3], -0.00639127, 1e-6));
    assert_eq!((slave.width, slave.height), (3840.0, 3840.0));
    // The usable fields (the search steps by 0.01 degree).
    assert!(
        near(slave.usable_half_fov().unwrap(), 99.11, 0.011)
            && near(master.usable_half_fov().unwrap(), 98.56, 0.011)
    );
    assert!(near(slave.yaw, 179.546, 1e-3) && near(master.yaw, -0.522708, 1e-3));
}

#[test]
fn the_real_osmo_360_clip_has_its_motion() {
    let Some(p) = real_sample() else { return };
    let m = read_motion(&p).expect("motion");
    assert_eq!(m.rate_hz, 1000.0);
    assert!(
        (22_000..=24_500).contains(&m.samples.len()),
        "{}",
        m.samples.len()
    );
    assert!(
        m.samples.windows(2).all(|w| w[1].t_us > w[0].t_us),
        "t_us is not increasing"
    );
    assert!(
        m.samples
            .iter()
            .all(|s| (s.attitude.iter().map(|x| x * x).sum::<f64>().sqrt() - 1.0).abs() < 1e-2)
    );
    assert!(
        m.samples
            .iter()
            .all(|s| s.gyro.iter().all(|g| g.is_finite()))
    );
    assert_eq!(m.samples[0].frame, 0);
    assert!(m.samples.last().unwrap().frame >= 580);
    // 585 frames at 25 fps are 23.4 s.
    let seconds = m.samples.last().unwrap().t_us as f64 * 1e-6;
    assert!((22.0..25.0).contains(&seconds), "{seconds}");
}

/// The Osmo 360 II sample: a level motorbike ride, 10.3 s.
fn real_sample_ii() -> Option<std::path::PathBuf> {
    existing_camera_sample("dji-osmo360-ii/CAM_20260822131942_0016_D_1.osv")
}

#[test]
fn the_real_osmo_360_ii_clip_has_its_calibration_master_lens_first() {
    let Some(p) = real_sample_ii() else { return };
    let c = read_calibration(&p).expect("calibration");
    let (master, slave) = (&c.lenses[0], &c.lenses[1]);
    let near = |a: f64, b: f64, tol: f64| assert!((a - b).abs() <= tol, "{a} {b}");
    // Track 0 holds the master lens (slot 2 of the first pair, native refine).
    near(master.fx, 1050.21, 0.01);
    near(master.fy, 1050.05, 0.01);
    near(master.cx, 1922.37, 0.01);
    near(master.cy, 1919.53, 0.01);
    for (got, want) in
        master
            .k
            .iter()
            .zip([0.0603333, -0.00535294, 0.00550366, -0.0051927, 0.000793635])
    {
        near(*got, want, 1e-6);
    }
    near(master.yaw, 0.155815, 1e-4);
    near(master.pitch, 90.8544, 1e-3);
    near(master.roll, -0.314221, 1e-4);
    near(slave.fx, 1053.16, 0.01);
    near(slave.fy, 1052.9, 0.01);
    near(slave.cx, 1917.94, 0.01);
    near(slave.cy, 1915.26, 0.01);
    for (got, want) in
        slave
            .k
            .iter()
            .zip([0.0607044, -0.00599649, 0.00463063, -0.0047307, 0.000739646])
    {
        near(*got, want, 1e-6);
    }
    near(slave.yaw, -179.895, 1e-3);
    near(slave.pitch, 90.8466, 1e-3);
    near(slave.roll, 0.0551802, 1e-4);
    assert_eq!((master.width, master.height), (3840.0, 3840.0));
}

#[test]
fn the_real_osmo_360_ii_clip_has_raw_motion_data() {
    let Some(p) = real_sample_ii() else { return };
    let m = read_motion(&p).expect("motion");
    assert_eq!(m.rate_hz, 1000.0);
    println!(
        "Osmo 360 II: {} readings, last at {:.3} s",
        m.samples.len(),
        m.samples.last().unwrap().t_us as f64 * 1e-6
    );
    assert!(
        (10_300..=10_450).contains(&m.samples.len()),
        "{}",
        m.samples.len()
    );
    assert!(
        m.samples.windows(2).all(|w| w[1].t_us > w[0].t_us),
        "t_us is not increasing"
    );
    assert!(
        m.samples
            .iter()
            .all(|s| s.gyro.iter().all(|g| g.is_finite()))
    );
    // Gravity shows in the mean over the ride, not in single readings: engine vibration swings
    // the magnitude of one reading from 0.4 to 4.6 g (median 1.9 g).
    let mean: Vec<f64> = (0..3)
        .map(|k| {
            m.samples
                .iter()
                .map(|s| s.acc.expect("raw accelerometer")[k])
                .sum::<f64>()
                / m.samples.len() as f64
        })
        .collect();
    let magnitude = mean.iter().map(|x| x * x).sum::<f64>().sqrt();
    println!("Osmo 360 II: mean acc {mean:.3?}, {magnitude:.3} g");
    assert!((0.9..1.1).contains(&magnitude), "{magnitude}");
    assert!(
        (-1.1..-0.9).contains(&mean[2]) && mean[0].abs() < 0.3 && mean[1].abs() < 0.3,
        "{mean:?}"
    );
    assert_eq!(m.samples[0].frame, 0);
    assert!(m.samples.last().unwrap().frame >= 250);
    let seconds = m.samples.last().unwrap().t_us as f64 * 1e-6;
    assert!((9.5..11.0).contains(&seconds), "{seconds}");
}
