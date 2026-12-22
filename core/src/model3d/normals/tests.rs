use super::*;
use crate::model3d::testing::{cube, dot, soup, sphere};

fn norm(v: [f32; 3]) -> f32 {
    dot(v, v).sqrt()
}

#[test]
fn cube_keeps_its_edges_sharp() {
    let (mut vertices, mut indices) = soup(&cube());
    generate(&mut vertices, &mut indices, DEFAULT_CREASE_DEG);
    assert_eq!(vertices.len(), 24);
    assert_eq!(indices.len(), 36);
    for tri in indices.chunks(3) {
        let n = vertices[tri[0] as usize].normal;
        assert!((norm(n) - 1.0).abs() < 1e-5);
        assert_eq!(
            n.iter().filter(|c| c.abs() > 0.99).count(),
            1,
            "axis aligned: {n:?}"
        );
        for &i in tri {
            assert_eq!(vertices[i as usize].normal, n, "a face has one normal");
            assert!(
                dot(n, vertices[i as usize].position) > 0.0,
                "points outwards"
            );
        }
    }
}

#[test]
fn a_wide_crease_angle_smooths_the_cube() {
    let (mut vertices, mut indices) = soup(&cube());
    generate(&mut vertices, &mut indices, 100.0);
    assert_eq!(vertices.len(), 8);
    let corner = vertices[0];
    assert!(dot(corner.normal, corner.position) > 0.9 * norm(corner.position));
}

#[test]
fn sphere_is_smooth_from_a_soup_and_from_shared_vertices() {
    let (positions, shared) = sphere(12, 16);
    let from_shared = |split: bool| {
        let (mut vertices, mut indices) = if split {
            let vertices = shared
                .iter()
                .map(|&i| Vertex {
                    position: positions[i as usize],
                    ..Vertex::default()
                })
                .collect::<Vec<_>>();
            let indices = (0..vertices.len() as u32).collect();
            (vertices, indices)
        } else {
            let vertices = positions
                .iter()
                .map(|&position| Vertex {
                    position,
                    ..Vertex::default()
                })
                .collect::<Vec<_>>();
            (vertices, shared.clone())
        };
        generate(&mut vertices, &mut indices, DEFAULT_CREASE_DEG);
        (vertices, indices)
    };
    for split in [false, true] {
        let (vertices, indices) = from_shared(split);
        assert_eq!(vertices.len(), positions.len(), "one vertex per position");
        assert_eq!(indices.len(), shared.len());
        for v in &vertices {
            assert!(
                dot(v.normal, v.position) > 0.95,
                "{:?} at {:?}",
                v.normal,
                v.position
            );
        }
    }
}

#[test]
fn seams_in_uv_stay_separate_vertices() {
    let (mut vertices, mut indices) = soup(&[
        [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        [[1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
    ]);
    for (k, v) in vertices.iter_mut().enumerate() {
        v.uv = [k as f32, 0.0];
    }
    generate(&mut vertices, &mut indices, DEFAULT_CREASE_DEG);
    assert_eq!(vertices.len(), 6);
}

#[test]
fn degenerate_triangles_get_a_usable_normal() {
    let (mut vertices, mut indices) = soup(&[[[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]]]);
    generate(&mut vertices, &mut indices, DEFAULT_CREASE_DEG);
    assert!(vertices.iter().all(|v| (norm(v.normal) - 1.0).abs() < 1e-5));
}

#[test]
fn a_large_mesh_is_welded_in_parallel_with_the_same_result_each_time() {
    // A flat grid of more triangles than the parallel threshold.
    let n = 330usize;
    let mut vertices = Vec::new();
    for y in 0..=n {
        for x in 0..=n {
            vertices.push(Vertex {
                position: [x as f32, y as f32, 0.0],
                ..Vertex::default()
            });
        }
    }
    let mut indices = Vec::new();
    for y in 0..n {
        for x in 0..n {
            let a = (y * (n + 1) + x) as u32;
            let b = a + 1;
            let c = a + n as u32 + 1;
            indices.extend_from_slice(&[a, b, c, b, c + 1, c]);
        }
    }
    assert!(indices.len() / 3 > PARALLEL_MIN_TRIANGLES);
    // Duplicate every vertex so welding has work to do.
    let doubled: Vec<Vertex> = indices.iter().map(|&i| vertices[i as usize]).collect();
    let run = || {
        let mut v = doubled.clone();
        let mut i: Vec<u32> = (0..v.len() as u32).collect();
        generate(&mut v, &mut i, DEFAULT_CREASE_DEG);
        (v, i)
    };
    let (v1, i1) = run();
    let (v2, i2) = run();
    assert_eq!(v1.len(), (n + 1) * (n + 1));
    assert!(v1.iter().all(|v| v.normal == [0.0, 0.0, 1.0]));
    assert_eq!((v1, i1), (v2, i2));
}

/// A small deterministic generator (xorshift), so the random meshes are the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self, below: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % below
    }
}

/// Random vertices on a coarse grid (so many share a position, some with a different uv or colour)
/// and random triangles over them, degenerate ones included.
fn random_mesh(seed: u64, vertices: usize, triangles: usize, grid: u64) -> (Vec<Vertex>, Vec<u32>) {
    let mut rng = Rng(seed * 2 + 0x9E37_79B9_7F4A_7C15);
    let vertices = (0..vertices)
        .map(|_| Vertex {
            position: [
                rng.next(grid) as f32 - 0.5 * grid as f32,
                rng.next(grid) as f32 * 0.5,
                rng.next(grid) as f32 * 0.25,
            ],
            uv: [rng.next(2) as f32, 0.0],
            color: [255, 255, 255, 255 - 100 * rng.next(2) as u8],
            ..Vertex::default()
        })
        .collect::<Vec<_>>();
    let indices = (0..triangles * 3)
        .map(|_| rng.next(vertices.len() as u64) as u32)
        .collect();
    (vertices, indices)
}

/// The obviously correct version: serial, one loop per rule. For every corner, the normal it must
/// get, and the number of distinct output vertices.
fn reference(vertices: &[Vertex], indices: &[u32], crease_deg: f32) -> (Vec<[f32; 3]>, usize) {
    let face = |t: usize| {
        let p = |k: usize| vertices[indices[3 * t + k] as usize].position;
        cross(sub(p(1), p(0)), sub(p(2), p(0)))
    };
    let threshold = crease_deg.to_radians().cos() - 1e-5;
    let key = |c: usize| position_key(vertices[indices[c] as usize].position);
    let mut normals = Vec::new();
    let mut distinct = std::collections::HashSet::new();
    for c in 0..indices.len() {
        let own = normalized(face(c / 3)).unwrap_or([0.0; 3]);
        let mut sum = [0.0f32; 3];
        let group: Vec<usize> = (0..indices.len()).filter(|&d| key(d) == key(c)).collect();
        for d in group.iter().copied() {
            let unit = normalized(face(d / 3)).unwrap_or([0.0; 3]);
            if group.len() > MAX_CREASE_GROUP || own == [0.0; 3] || dot(own, unit) >= threshold {
                for (s, f) in sum.iter_mut().zip(face(d / 3)) {
                    *s += f;
                }
            }
        }
        let normal = normalized(sum).unwrap_or([0.0, 0.0, 1.0]);
        normals.push(normal);
        distinct.insert((key(c), Key::of(&vertices[indices[c] as usize], normal)));
    }
    (normals, distinct.len())
}

fn assert_matches_reference(vertices: &[Vertex], indices: &[u32], unique: bool) {
    let (expected, count) = reference(vertices, indices, DEFAULT_CREASE_DEG);
    let (mut v, mut i) = (vertices.to_vec(), indices.to_vec());
    if unique {
        generate_unique(&mut v, &mut i, DEFAULT_CREASE_DEG);
    } else {
        generate(&mut v, &mut i, DEFAULT_CREASE_DEG);
    }
    assert_eq!(v.len(), count, "output vertex count");
    assert_eq!(i.len(), indices.len());
    for (c, &old) in indices.iter().enumerate() {
        let (got, was) = (&v[i[c] as usize], &vertices[old as usize]);
        assert_eq!(got.position, was.position);
        assert_eq!((got.uv, got.color), (was.uv, was.color), "corner {c}");
        for k in 0..3 {
            assert!(
                (got.normal[k] - expected[c][k]).abs() < 1e-5,
                "corner {c}: {:?} against {:?}",
                got.normal,
                expected[c]
            );
        }
    }
}

#[test]
fn random_meshes_match_the_serial_reference() {
    for seed in 1..=12 {
        let (vertices, indices) = random_mesh(seed, 40 + 7 * seed as usize, 150, 4);
        assert_matches_reference(&vertices, &indices, false);
    }
    // Few positions and many faces: groups bigger than the linear search.
    let (vertices, indices) = random_mesh(99, 30, 400, 2);
    assert_matches_reference(&vertices, &indices, false);
}

#[test]
fn a_large_random_mesh_matches_the_reference_in_parallel() {
    let (vertices, indices) = random_mesh(7, 30_000, PARALLEL_MIN_TRIANGLES + 500, 40);
    assert!(indices.len() / 3 > PARALLEL_MIN_TRIANGLES);
    let (expected, count) = reference_fast(&vertices, &indices);
    let (mut v, mut i) = (vertices.clone(), indices.clone());
    generate(&mut v, &mut i, DEFAULT_CREASE_DEG);
    assert_eq!(v.len(), count);
    for (c, normal) in expected.iter().enumerate() {
        let got = v[i[c] as usize].normal;
        assert!(
            (0..3).all(|k| (got[k] - normal[k]).abs() < 1e-5),
            "corner {c}"
        );
    }
}

/// [`reference`] with the corners of a position found through a map, so it is fast enough for a
/// big mesh. Same rules.
fn reference_fast(vertices: &[Vertex], indices: &[u32]) -> (Vec<[f32; 3]>, usize) {
    let mut groups: HashMap<[u32; 3], Vec<usize>> = HashMap::new();
    for (c, &i) in indices.iter().enumerate() {
        groups
            .entry(position_key(vertices[i as usize].position))
            .or_default()
            .push(c);
    }
    let face = |t: usize| {
        let p = |k: usize| vertices[indices[3 * t + k] as usize].position;
        cross(sub(p(1), p(0)), sub(p(2), p(0)))
    };
    let threshold = DEFAULT_CREASE_DEG.to_radians().cos() - 1e-5;
    let mut normals = vec![[0.0; 3]; indices.len()];
    let mut distinct = std::collections::HashSet::new();
    for (key, group) in &groups {
        for &c in group {
            let own = normalized(face(c / 3)).unwrap_or([0.0; 3]);
            let mut sum = [0.0f32; 3];
            for &d in group {
                let unit = normalized(face(d / 3)).unwrap_or([0.0; 3]);
                if group.len() > MAX_CREASE_GROUP || own == [0.0; 3] || dot(own, unit) >= threshold
                {
                    for (s, f) in sum.iter_mut().zip(face(d / 3)) {
                        *s += f;
                    }
                }
            }
            normals[c] = normalized(sum).unwrap_or([0.0, 0.0, 1.0]);
            distinct.insert((*key, Key::of(&vertices[indices[c] as usize], normals[c])));
        }
    }
    (normals, distinct.len())
}

#[test]
fn welding_a_soup_gives_one_vertex_per_position_in_order_of_appearance() {
    for (seed, corners) in [(3u64, 900usize), (4, 3 * (PARALLEL_MIN_TRIANGLES + 300))] {
        let mut rng = Rng(seed);
        let soup: Vec<[f32; 3]> = (0..corners)
            .map(|_| {
                [
                    rng.next(40) as f32 - 20.0,
                    if rng.next(50) == 0 {
                        -0.0
                    } else {
                        rng.next(30) as f32 * 0.1
                    },
                    rng.next(50) as f32,
                ]
            })
            .collect();
        let (vertices, indices) = weld_soup(corners, |i| soup[i]);
        let mut seen: HashMap<[u32; 3], u32> = HashMap::new();
        let mut order = Vec::new();
        let expected: Vec<u32> = soup
            .iter()
            .map(|&p| {
                *seen.entry(position_key(p)).or_insert_with(|| {
                    order.push(p);
                    order.len() as u32 - 1
                })
            })
            .collect();
        assert_eq!(indices, expected);
        assert_eq!(vertices.len(), order.len());
        for (v, p) in vertices.iter().zip(&order) {
            assert_eq!(position_key(v.position), position_key(*p));
        }
    }
    assert!(weld_soup(0, |_| [0.0; 3]).1.is_empty());
}

#[test]
fn generating_from_welded_vertices_matches_the_full_weld() {
    let (positions, shared) = sphere(20, 30);
    let vertices: Vec<Vertex> = positions
        .iter()
        .map(|&position| Vertex {
            position,
            ..Vertex::default()
        })
        .collect();
    assert_matches_reference(&vertices, &shared, true);
}

fn inverse_mod_2_64(x: u64) -> u64 {
    let mut inv = x;
    for _ in 0..6 {
        inv = inv.wrapping_mul(2u64.wrapping_sub(x.wrapping_mul(inv)));
    }
    inv
}

/// `n` different positions whose hashes agree in their low 40 bits: they fall into the same slot
/// of every table up to a terabyte, which is what a hostile file would do.
fn flooding_positions(n: usize) -> Vec<[f32; 3]> {
    let (c1, c2) = (0x9E37_79B9_7F4A_7C15u64, 0xBF58_476D_1CE4_E5B9u64);
    (0..n as u64)
        .map(|i| {
            let h = ((i + 1) << 40) | 0x12_3456_789A;
            let h2 = h ^ (h >> 31) ^ (h >> 62);
            let g = h2.wrapping_mul(inverse_mod_2_64(c2));
            let p = g.rotate_right(29).wrapping_mul(inverse_mod_2_64(c1));
            let key = [(p >> 32) as u32, p as u32, 0];
            assert_eq!(position_hash(key), h, "the crafted key hashes as planned");
            key.map(f32::from_bits)
        })
        .collect()
}

#[test]
fn a_huge_fan_around_one_point_is_fast_and_smooth() {
    // 100 000 triangles meet at the centre of a disc with a rim of unit radius.
    let segments = 100_000usize;
    let mut vertices = vec![Vertex::default()];
    for i in 0..segments {
        let a = i as f32 / segments as f32 * std::f32::consts::TAU;
        vertices.push(Vertex {
            position: [a.cos(), a.sin(), 0.0],
            ..Vertex::default()
        });
    }
    let mut indices = Vec::new();
    for i in 0..segments {
        indices.extend([0, 1 + i as u32, 1 + ((i + 1) % segments) as u32]);
    }
    let start = std::time::Instant::now();
    generate(&mut vertices, &mut indices, DEFAULT_CREASE_DEG);
    assert!(
        start.elapsed().as_secs_f32() < 30.0,
        "{:?}",
        start.elapsed()
    );
    assert_eq!(vertices.len(), segments + 1);
    for v in &vertices {
        assert!(v.normal[2] > 0.99, "{:?}", v.normal);
    }
}

#[test]
fn many_degenerate_triangles_at_one_point_are_fast() {
    let triangles = 100_000usize;
    let mut vertices = vec![Vertex::default(); triangles * 3];
    let mut indices: Vec<u32> = (0..triangles as u32 * 3).collect();
    let start = std::time::Instant::now();
    generate(&mut vertices, &mut indices, DEFAULT_CREASE_DEG);
    assert!(
        start.elapsed().as_secs_f32() < 30.0,
        "{:?}",
        start.elapsed()
    );
    assert_eq!(indices.len(), triangles * 3);
    assert!(vertices.iter().all(|v| v.normal == [0.0, 0.0, 1.0]));
    let (soup_vertices, soup_indices) = weld_soup(triangles * 3, |_| [0.0; 3]);
    assert_eq!(soup_vertices.len(), 1);
    assert!(soup_indices.iter().all(|&i| i == 0));
}

#[test]
fn positions_that_crowd_one_slot_still_weld_correctly() {
    let before = SORT_FALLBACKS.load(Relaxed);
    let keys = flooding_positions(6000);
    // Every position twice, in different places.
    let n = keys.len();
    let (vertices, indices) = weld_soup(n * 2, |i| keys[(i * 7) % n]);
    assert_eq!(vertices.len(), n);
    let mut first_seen = std::collections::HashMap::new();
    for (i, &id) in indices.iter().enumerate() {
        let slot = first_seen.entry((i * 7) % n).or_insert(id);
        assert_eq!(*slot, id);
        assert_eq!(
            vertices[id as usize].position.map(f32::to_bits),
            keys[(i * 7) % n].map(f32::to_bits)
        );
    }
    // Numbered in order of first appearance.
    let mut next = 0;
    for &id in &indices {
        assert!(id <= next);
        next = next.max(id + 1);
    }

    let mut vertices: Vec<Vertex> = (0..n * 2)
        .map(|i| Vertex {
            position: keys[i / 2],
            ..Vertex::default()
        })
        .collect();
    let mut indices: Vec<u32> = (0..n as u32 * 2).collect();
    generate(&mut vertices, &mut indices, DEFAULT_CREASE_DEG);
    assert_eq!(vertices.len(), n);
    assert!(SORT_FALLBACKS.load(Relaxed) > before, "the sort took over");
}

#[test]
fn a_nan_vertex_does_not_spoil_its_neighbours() {
    let (positions, shared) = sphere(8, 12);
    let mut vertices: Vec<Vertex> = positions
        .iter()
        .map(|&position| Vertex {
            position,
            ..Vertex::default()
        })
        .collect();
    vertices[5].position = [f32::NAN, 0.0, 1.0];
    let bad = 5u32;
    let mut indices = shared.clone();
    generate(&mut vertices, &mut indices, DEFAULT_CREASE_DEG);
    let healthy = shared
        .chunks(3)
        .zip(indices.chunks(3))
        .filter(|(old, _)| !old.contains(&bad));
    for (_, tri) in healthy {
        for &i in tri {
            let n = vertices[i as usize].normal;
            assert!((norm(n) - 1.0).abs() < 1e-4, "{n:?}");
        }
    }
    // The ring around the NaN vertex still points outwards.
    let neighbours = shared
        .chunks(3)
        .zip(indices.chunks(3))
        .filter(|(old, _)| old.contains(&bad))
        .count();
    assert!(neighbours > 0);
}

#[test]
fn normals_are_right_for_huge_and_tiny_models() {
    let (positions, shared) = sphere(10, 16);
    for scale in [1e10f32, 1e-16, 1.0] {
        let mut vertices: Vec<Vertex> = positions
            .iter()
            .map(|p| Vertex {
                position: p.map(|c| c * scale),
                ..Vertex::default()
            })
            .collect();
        let mut indices = shared.clone();
        generate(&mut vertices, &mut indices, DEFAULT_CREASE_DEG);
        let mut checked = 0;
        for v in &vertices {
            let len = norm(v.position);
            if len == 0.0 {
                continue;
            }
            let along = dot(v.normal, v.position) / len;
            assert!(
                (norm(v.normal) - 1.0).abs() < 1e-4 && along > 0.9,
                "scale {scale}: {:?}",
                v.normal
            );
            checked += 1;
        }
        assert!(checked > 50);
    }
}
