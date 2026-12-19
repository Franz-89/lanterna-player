//! Motion data.

use super::*;

/// One reading of the camera's attitude.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionSample {
    /// Microseconds since the first reading of the first packet: the packet's device-clock timestamp
    /// (which wraps; differences are taken modulo 2^32) plus `j` readings at the clip's rate. Raw
    /// readings are never earlier than 1 microsecond after the one before.
    pub t_us: i64,
    /// Video frame index (the packet index).
    pub frame: u32,
    /// The camera's own fused attitude `w, x, y, z`, as stored; the identity when the packet has
    /// readings but no fused attitude (or fewer attitudes than readings).
    pub attitude: [f64; 4],
    /// Angular rate of the camera about its own sensor axes, rad/s. The raw gyroscope reading when
    /// the file has one ([`Schema::Wa530`]); otherwise `2 log(q_prev^-1 q) / dt` of consecutive fused
    /// attitudes (made sign-continuous first), zero for the first reading.
    pub gyro: [f64; 3],
    /// The raw accelerometer reading in g, in the sensor's axes (gravity included: the mean over the
    /// Osmo 360 II sample is 1 g, -0.99 on z, while single readings swing between 0.4 and 4.6 g with
    /// the engine's vibration); `None` when the file stores no raw readings ([`Schema::Oq101`]).
    pub acc: Option<[f64; 3]>,
}

/// The motion data of a clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    /// Readings per second (`ClipMeta.IMU_sampling_rate`, 1000 on both samples).
    pub rate_hz: f64,
    pub samples: Vec<MotionSample>,
}

/// What one packet (frame) holds of the motion data: the device-clock timestamp of the first
/// reading, the fused attitudes and the raw readings `(gyroscope rad/s, accelerometer g)`.
struct Packet {
    stamp: u32,
    quaternions: Vec<[f64; 4]>,
    raw: Vec<([f64; 3], [f64; 3])>,
}

/// The quaternions of a `DeviceAttitude` (`current`): timestamp field 1, one quaternion per field 3.
fn parse_attitude(current: &[u8]) -> (u32, Vec<[f64; 4]>) {
    let timestamp = match first(current, 1) {
        Some(Value::Varint(t)) => t as u32,
        _ => 0,
    };
    let quaternions = fields(current)
        .filter_map(|(n, v)| match v {
            Value::Bytes(b) if n == 3 => Some(b),
            _ => None,
        })
        .map(|q| {
            let mut out = [0.0f64; 4];
            for (n, v) in fields(q) {
                if let (1..=4, Some(x)) = (n, v.number()) {
                    out[n as usize - 1] = x;
                }
            }
            out
        })
        .collect();
    (timestamp, quaternions)
}

/// The motion data of one packet. `FrameMeta` (3) holds `FrameMetaOfIMU` (3), whose fused attitude is
/// field 2 (`DeviceMultiAttitude`, its `current_frame` field 1) on the Osmo 360. The wa530 schema
/// also has a single `DeviceAttitude` at field 4 and the raw readings (`DeviceRawAttitude`) at field
/// 5: timestamp in microseconds (field 1, the first reading) and one `ImuRawData` per reading
/// (field 2: gyroscope x, y, z in rad/s as fields 1 to 3, accelerometer x, y, z in g as fields 4 to
/// 6, floats). `None` when the packet has neither.
fn parse_packet(sample: &[u8], schema: Schema) -> Option<Packet> {
    let imu = message(message(sample, 3)?, 3)?;
    let multi = message(imu, 2).and_then(|m| message(m, 1));
    let fused = match schema {
        Schema::Oq101 => multi,
        Schema::Wa530 => message(imu, 4).or(multi),
    };
    let (mut stamp, quaternions) = fused.map_or((0, Vec::new()), parse_attitude);
    let mut raw = Vec::new();
    if schema == Schema::Wa530
        && let Some(r) = message(imu, 5)
    {
        if fused.is_none()
            && let Some(Value::Varint(t)) = first(r, 1)
        {
            stamp = t as u32;
        }
        for (n, v) in fields(r) {
            let Value::Bytes(b) = v else { continue };
            if n != 2 {
                continue;
            }
            let mut x = [0.0f64; 6];
            for (i, v) in fields(b) {
                if let (1..=6, Some(f)) = (i, v.number()) {
                    x[i as usize - 1] = f;
                }
            }
            raw.push(([x[0], x[1], x[2]], [x[3], x[4], x[5]]));
        }
    }
    (fused.is_some() || !raw.is_empty()).then_some(Packet {
        stamp,
        quaternions,
        raw,
    })
}

fn quaternion_product(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

/// The rotation vector (`2 log`) of the turn from `from` to `to`, both unit quaternions of the same
/// sign (`dot >= 0`).
fn rotation_vector(from: [f64; 4], to: [f64; 4]) -> [f64; 3] {
    let conjugate = [from[0], -from[1], -from[2], -from[3]];
    let q = quaternion_product(conjugate, to);
    let v = [q[1], q[2], q[3]];
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if n < 1e-12 {
        // Tiny turn: 2 log q = 2 v / w.
        let w = if q[0].abs() > 1e-12 { q[0] } else { 1.0 };
        return v.map(|x| 2.0 * x / w);
    }
    let angle = 2.0 * n.atan2(q[0]);
    v.map(|x| x / n * angle)
}

/// [`read_motion`] on any seekable source of `len` bytes.
pub fn read_motion_reader<R: Read + Seek>(r: &mut R, len: u64) -> Option<Motion> {
    let packets = read_samples(r, len, MAX_PACKETS)?;
    let clip = message(packets.first()?, 1)?;
    let schema = Schema::of_clip(clip)?;
    let rate = first(message(clip, schema.rate_field())?, 1)?.number()?;
    if !(rate.is_finite() && rate > 0.0) {
        return None;
    }
    let mut samples = Vec::new();
    let mut base = 0i64;
    let mut last_stamp: Option<u32> = None;
    let mut last: Option<(i64, [f64; 4])> = None;
    let mut last_t: Option<i64> = None;
    for (frame, packet) in packets.iter().enumerate() {
        let Some(Packet {
            stamp,
            quaternions,
            raw,
        }) = parse_packet(packet, schema)
        else {
            continue;
        };
        if let Some(previous) = last_stamp {
            base += i64::from(stamp.wrapping_sub(previous));
        }
        last_stamp = Some(stamp);
        // The raw readings, when there are any, set the readings; else the fused attitudes do.
        for j in 0..quaternions.len().max(raw.len()) {
            let q = quaternions.get(j).copied();
            let reading = raw.get(j).copied();
            let mut t_us = base + (j as f64 * 1e6 / rate).round() as i64;
            // The device clock's packets start up to 0.125 ms off their nominal spacing, so a packet
            // of 41 readings can run into the next one (seen on the Osmo 360 II): raw readings are
            // kept in order, 1 microsecond apart where they would otherwise tie or cross.
            if reading.is_some()
                && let Some(t) = last_t
            {
                t_us = t_us.max(t + 1);
            }
            if let Some(q) = q {
                let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
                if !(norm.is_finite() && norm > 1e-9) {
                    continue;
                }
            }
            if reading.is_some_and(|(g, a)| !g.iter().chain(&a).all(|x| x.is_finite())) {
                continue;
            }
            // Same hemisphere as the previous reading, so the difference is the short way round.
            let continuous = q.map(|q| match last {
                Some((_, p)) if p.iter().zip(&q).map(|(a, b)| a * b).sum::<f64>() < 0.0 => {
                    q.map(|x| -x)
                }
                _ => q,
            });
            let derived = match (last, continuous) {
                (Some((t, p)), Some(c)) if t_us > t => {
                    let dt = (t_us - t) as f64 * 1e-6;
                    rotation_vector(p, c).map(|x| x / dt)
                }
                _ => [0.0; 3],
            };
            samples.push(MotionSample {
                t_us,
                frame: frame as u32,
                attitude: q.unwrap_or([1.0, 0.0, 0.0, 0.0]),
                gyro: reading.map_or(derived, |(g, _)| g),
                acc: reading.map(|(_, a)| a),
            });
            last_t = Some(t_us);
            if let Some(c) = continuous {
                last = Some((t_us, c));
            }
        }
    }
    (!samples.is_empty()).then_some(Motion {
        rate_hz: rate,
        samples,
    })
}

/// The camera's motion data over the whole clip: one `djmd` sample per frame, read one by one. Meant
/// for a later continuous horizon levelling; nothing uses it yet.
///
/// What the Osmo 360 stores, and what it does not:
/// - Only DJI's FUSED attitude (`IMU_attitude_after_fusion.current_frame`, about 40 quaternions per
///   frame at the clip's rate), computed in the camera from its gyroscope and accelerometer. The raw
///   gyroscope and accelerometer readings are not in its file. [`MotionSample::gyro`] is therefore
///   derived from the fused attitude, in the sensor's frame, and [`MotionSample::acc`] is `None`.
/// - The Osmo 360 II (and Air, Avata360, [`Schema::Wa530`]) stores both: about 40 raw readings per
///   frame at 1000 Hz (10 372 in 258 packets on a 10.3 s clip),
///   which become [`MotionSample::gyro`] and [`MotionSample::acc`], plus the fused attitude when the
///   packet has it.
/// - The per-frame `camera_acc` (`FrameMetaOfCamera` field 10) is linear acceleration WITHOUT gravity
///   (magnitudes 0.6 to 5 on the sample), so it does not tell which way is up and is not used.
/// - How the sensor's axes lie in the 360 view (the sensor-to-view mapping) is unknown, and on the
///   sample the first 4 seconds of the fused attitude claim a 20 degree tilt that the picture does not
///   show. That is why the Osmo 360 is not levelled yet (`DualFisheye::can_level` stays false).
/// - No DJI camera is levelled: the sensor-to-view axis mapping is not verified on any of them. The
///   only Osmo 360 II sample is a level motorbike ride, whose accelerometer reads about -1 g on the
///   sensor's z axis throughout, which fixes one axis and says nothing of the others.
pub fn read_motion(path: &Path) -> Option<Motion> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    read_motion_reader(&mut f, len)
}
