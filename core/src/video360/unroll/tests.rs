use std::hint::black_box;
use std::time::Instant;

use super::*;
use crate::video360::alignment::level_rotation;

fn direction((width, height): (u32, u32), x: f64, y: f64) -> [f64; 3] {
    let lon = 2.0 * PI * (x / f64::from(width) - 0.5);
    let lat = PI * (0.5 - y / f64::from(height));
    [lon.sin() * lat.cos(), lat.sin(), lon.cos() * lat.cos()]
}

fn rotate(d: [f64; 3], rotation: &Rotation) -> [f64; 3] {
    rotation.map(|row| row.into_iter().zip(d).map(|(a, b)| a * b).sum())
}

fn turn(a: f64, b: f64, angle: f64) -> (f64, f64) {
    let (sin, cos) = angle.to_radians().sin_cos();
    (a * cos - b * sin, a * sin + b * cos)
}

/// Direct counterpart of sphere.glsl, in source pixels.
fn reference(lens: FisheyeLens, (w, h): (u32, u32), [x, y, z]: [f64; 3]) -> [f64; 3] {
    let (x, z) = turn(x, z, lens.yaw);
    let (y, z) = turn(y, z, lens.pitch);
    let (x, y) = turn(x, y, lens.roll);
    let length = x.hypot(y);
    let theta = length.atan2(z);
    if theta >= lens.half_fov.to_radians() {
        return [0.0; 3];
    }
    let distorted = theta
        + lens
            .k
            .iter()
            .enumerate()
            .map(|(i, k)| k * theta.powi(3 + 2 * i as i32))
            .sum::<f64>();
    let radius = distorted * lens.radius * f64::from(h) / lens.half_fov.to_radians();
    let (dx, dy) = if length > 1e-7 {
        (x / length, -y / length)
    } else {
        (0.0, 0.0)
    };
    let wgt = ((lens.half_fov - theta.to_degrees()) / (2.0 * (lens.half_fov - 90.0)).max(1.0))
        .clamp(0.0, 1.0);
    [
        lens.u * f64::from(w) + dx * radius,
        lens.v * f64::from(h) + dy * radius,
        wgt * wgt * (3.0 - 2.0 * wgt),
    ]
}

fn at(map: &Map<'_>, x: usize, y: usize, lens: usize) -> [i32; 3] {
    let step = 1 << map.shift;
    let (col, row) = ((x >> map.shift).min(map.width - 2), y >> map.shift);
    let at = row * map.width + col;
    let corners = [at, at + 1, at + map.width, at + map.width + 1].map(|i| map.grid[i][lens]);
    Span::new(
        corners,
        ((x - col * step) as i32, (y % step) as i32),
        map.shift,
        0,
    )
    .next(map.shift)
}

#[test]
fn grid_matches_direct_lens_geometry_at_full_size() {
    let source = (5792, 2880);
    let level = level_rotation([0.38, 0.82, -0.31]).unwrap();
    for (fov, k) in [
        (202.0, [-0.025, 0.005, -0.0007, 0.00005, -0.000001]),
        (280.0, [0.0; 5]),
    ] {
        let mut lenses = DualFisheye::nominal(fov);
        lenses.lenses[0].roll = 92.4;
        lenses.lenses[0].yaw = -1.6;
        lenses.lenses[0].pitch = 2.4;
        lenses.lenses[0].k = k;
        lenses.lenses[1].roll = -89.0;
        lenses.lenses[1].pitch = -2.0;
        lenses.lenses[1].k = k.map(|k| k * 0.85);
        let mut unroller = Unroller::new(lenses, source);
        let size = unroller.size();
        let map = unroller.map(Some(&level));
        let mut max_uv: f64 = 0.0;
        let mut max_weight: f64 = 0.0;
        // The odd strides visit every position in a cell, including both sides of the wrap.
        for y in (0..size.1).step_by(7).chain([size.1 - 1]) {
            for x in (0..size.0).step_by(7).chain([size.0 - 1]) {
                let d = rotate(
                    direction(size, f64::from(x) + 0.5, f64::from(y) + 0.5),
                    &level,
                );
                for (i, lens) in lenses.lenses.into_iter().enumerate() {
                    let [u, v, weight] = reference(lens, source, d);
                    let p = at(&map, 2 * x as usize + 1, 2 * y as usize + 1, i);
                    max_weight =
                        max_weight.max((weight - f64::from(p[2]) / f64::from(BLEND_ONE)).abs());
                    if weight > 0.0 {
                        // A just-visible sliver can have four weights rounded to zero.
                        // Check the UV only in cells that are used for that lens.
                        if p == [0; 3] {
                            assert!(weight < 0.0002);
                        } else {
                            let dx = u - f64::from(p[0]) / f64::from(COORD_ONE);
                            let dy = v - f64::from(p[1]) / f64::from(COORD_ONE);
                            max_uv = max_uv.max(dx.hypot(dy));
                        }
                    }
                }
            }
        }
        assert!(max_uv < 0.1, "{fov}: {max_uv:.4} source pixels");
        assert!(max_weight < 0.006, "{fov}: blend error {max_weight}");
        for y in [1, 2879, 5759] {
            for i in 0..2 {
                assert_eq!(at(&map, 0, y, i), at(&map, 2 * size.0 as usize, y, i));
            }
        }
    }
}

fn signal([x, y, z]: [f64; 3]) -> f64 {
    512.0 + 210.0 * (3.0 * x + 1.2 * y).sin() + 180.0 * (2.5 * z - 1.3 * y).cos()
}

/// The world ray captured at a source texel, using the inverse equidistant lens.
fn scene(lens: FisheyeLens, size: (u32, u32), x: f64, y: f64, level: &Rotation) -> f64 {
    let x = x - lens.u * f64::from(size.0);
    let y = lens.v * f64::from(size.1) - y;
    let r = x.hypot(y);
    let theta = (r / (lens.radius * f64::from(size.1)) * lens.half_fov.to_radians()).min(PI);
    let scale = if r == 0.0 { 0.0 } else { theta.sin() / r };
    let (x, y) = turn(x * scale, y * scale, -lens.roll);
    let (y, z) = turn(y, theta.cos(), -lens.pitch);
    let (x, z) = turn(x, z, -lens.yaw);
    let inverse = [0, 1, 2].map(|i| [level[0][i], level[1][i], level[2][i]]);
    signal(rotate([x, y, z], &inverse))
}

#[test]
fn tilted_rolled_lenses_recover_a_scene_in_luma_and_left_sited_chroma() {
    let size = (768, 384);
    let mut lenses = DualFisheye::nominal(206.0);
    for (i, lens) in lenses.lenses.iter_mut().enumerate() {
        lens.roll = if i == 0 { 90.0 } else { -90.0 };
        lens.pitch = if i == 0 { 4.0 } else { -2.0 };
        // The usable circle and the cubic taps fit entirely inside the lens half.
        lens.radius = 0.46;
    }
    let level = level_rotation([-0.44, 0.7, 0.35]).unwrap();
    let mut unroller = Unroller::new(lenses, size);
    let map = unroller.map(Some(&level));
    for chroma in [false, true] {
        let div = if chroma { 2 } else { 1 };
        let (w, h) = (size.0 / div, size.1 / div);
        let stride = w as usize + 11;
        let mut src = vec![65535u16; stride * h as usize];
        let mut out = vec![65535u16; stride * h as usize];
        let centre = |x, y| {
            (
                f64::from(x * div) + 0.5,
                f64::from(y * div) + if chroma { 1.0 } else { 0.5 },
            )
        };
        for y in 0..h {
            for x in 0..w {
                let lens = lenses.lenses[usize::from(x >= w / 2)];
                let (sx, sy) = centre(x, y);
                src[y as usize * stride + x as usize] =
                    scene(lens, size, sx, sy, &level).round() as u16;
            }
        }
        map.plane(&src, &mut out, (stride, stride), 1, chroma, 1023);
        let mut peak: f64 = 0.0;
        let mut sum = 0.0;
        for y in 0..h {
            let row = &out[y as usize * stride..][..stride];
            assert!(row[w as usize..].iter().all(|value| *value == 65535));
            for (x, sample) in row[..w as usize].iter().enumerate() {
                let (sx, sy) = centre(x as u32, y);
                let error = f64::from(*sample) - signal(direction(size, sx, sy));
                peak = peak.max(error.abs());
                sum += error * error;
            }
        }
        let rms = (sum / f64::from(w * h)).sqrt();
        assert!(
            peak < 2.0 && rms < 0.51,
            "chroma {chroma}: max {peak}, RMS {rms}"
        );
    }
}

#[test]
fn taps_stay_in_the_lens_and_cubic_overshoot_is_clamped() {
    let data: Vec<u16> = (0..8)
        .flat_map(|_| [0, 0, 1023, 1023, 65535, 65535, 65535, 65535])
        .collect();
    let lens = Raster {
        source: &data,
        stride: 8,
        left: 0,
        right: 3,
        bottom: 7,
        taps: cubic_weights(),
    };
    let at = |x| (x * f64::from(COORD_ONE)) as i32;
    assert_eq!(lens.sample::<1, false>(at(4.0), at(4.0)), [1023]);
    assert_eq!(lens.sample::<1, true>(at(9.0), at(4.0)), [1023]);
    let span = |x| Span {
        value: [at(x), at(1.0), BLEND_ONE],
        advance: [0; 3],
        visible: true,
    };
    let mut out = [0u16];
    single::<_, 1, false>(&mut out, lens, span(3.0), 0, 1023);
    assert_eq!(out, [1023]);
    single::<_, 1, false>(&mut out, lens, span(1.0), 0, 1023);
    assert_eq!(out, [0]);
    assert_eq!(Unroller::size_for((26, 13)), (24, 12));
}

#[test]
#[ignore = "release timing on twelve logical processors"]
fn unroll_5760_yuv420_timing() {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(12)
        .build()
        .unwrap();
    let size = (5760, 2880);
    let mut lenses = DualFisheye::nominal(200.0);
    lenses.lenses[0].roll = 90.0;
    lenses.lenses[1].roll = -90.0;
    let mut unroller = Unroller::new(lenses, size);
    let levels: Vec<_> = (0..12)
        .map(|i| level_rotation([0.03 * f64::from(i), 0.97, -0.15]).unwrap())
        .collect();
    pool.install(|| {
        for depth in [8, 10] {
            if depth == 8 {
                time_frames(&mut unroller, &levels, 255u8);
            } else {
                time_frames(&mut unroller, &levels, 1023u16);
            }
        }
    });
}

fn time_frames<T: Sample>(unroller: &mut Unroller, levels: &[Rotation], max: T) {
    let (w, h) = unroller.size();
    let y = (w * h) as usize;
    let uv = y / 4;
    let source: Vec<T> = (0..y + 2 * uv)
        .map(|i| T::from_value(i as i32 & max.value()))
        .collect();
    let mut output = vec![T::default(); source.len()];
    let mut samples = Vec::new();
    for level in levels {
        let start = Instant::now();
        let map = unroller.map(Some(level));
        let mapped = start.elapsed();
        map.plane(
            &source[..y],
            &mut output[..y],
            (w as usize, w as usize),
            1,
            false,
            max,
        );
        let luma = start.elapsed() - mapped;
        let strides = (w as usize / 2, w as usize / 2);
        for at in [y, y + uv] {
            map.plane(
                &source[at..at + uv],
                &mut output[at..at + uv],
                strides,
                1,
                true,
                max,
            );
        }
        black_box(&output);
        let elapsed = start.elapsed();
        samples.push((elapsed, mapped, luma));
    }
    samples.sort_unstable();
    let (elapsed, mapped, luma) = samples[samples.len() / 2];
    let ms = |part: std::time::Duration| part.as_secs_f64() * 1000.0;
    println!(
        "{}-bit 5760x2880 4:2:0: {:.1} ms/frame (median, map {:.1}, luma {:.1}, chroma {:.1})",
        max.value().ilog2() + 1,
        ms(elapsed),
        ms(mapped),
        ms(luma),
        ms(elapsed - mapped - luma)
    );
}
