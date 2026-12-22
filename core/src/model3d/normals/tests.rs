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
