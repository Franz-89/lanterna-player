//! Meshes and file images built in code for the tests.

use super::scene::Vertex;

pub(crate) type Triangle = [[f32; 3]; 3];

/// The unit cube centred on the origin, 12 triangles wound counter-clockwise seen from outside.
pub(crate) fn cube() -> Vec<Triangle> {
    let quads: [[[f32; 3]; 4]; 6] = [
        [[1., -1., -1.], [1., 1., -1.], [1., 1., 1.], [1., -1., 1.]],
        [
            [-1., -1., -1.],
            [-1., -1., 1.],
            [-1., 1., 1.],
            [-1., 1., -1.],
        ],
        [[-1., 1., -1.], [-1., 1., 1.], [1., 1., 1.], [1., 1., -1.]],
        [
            [-1., -1., -1.],
            [1., -1., -1.],
            [1., -1., 1.],
            [-1., -1., 1.],
        ],
        [[-1., -1., 1.], [1., -1., 1.], [1., 1., 1.], [-1., 1., 1.]],
        [
            [-1., -1., -1.],
            [-1., 1., -1.],
            [1., 1., -1.],
            [1., -1., -1.],
        ],
    ];
    quads
        .iter()
        .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
        .collect()
}

/// A sphere of radius 1 as shared positions and triangles that face outwards.
pub(crate) fn sphere(rings: usize, segments: usize) -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut positions = vec![[0., 1., 0.], [0., -1., 0.]];
    for r in 1..rings {
        let theta = std::f32::consts::PI * r as f32 / rings as f32;
        for s in 0..segments {
            let phi = std::f32::consts::TAU * s as f32 / segments as f32;
            positions.push([
                theta.sin() * phi.cos(),
                theta.cos(),
                theta.sin() * phi.sin(),
            ]);
        }
    }
    let at = |r: usize, s: usize| (2 + (r - 1) * segments + s % segments) as u32;
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for s in 0..segments {
        tris.push([0, at(1, s), at(1, s + 1)]);
        tris.push([1, at(rings - 1, s + 1), at(rings - 1, s)]);
    }
    for r in 1..rings - 1 {
        for s in 0..segments {
            tris.push([at(r, s), at(r + 1, s), at(r + 1, s + 1)]);
            tris.push([at(r, s), at(r + 1, s + 1), at(r, s + 1)]);
        }
    }
    let mut indices = Vec::new();
    for t in tris {
        let p = t.map(|i| positions[i as usize]);
        let n = [
            (p[1][1] - p[0][1]) * (p[2][2] - p[0][2]) - (p[1][2] - p[0][2]) * (p[2][1] - p[0][1]),
            (p[1][2] - p[0][2]) * (p[2][0] - p[0][0]) - (p[1][0] - p[0][0]) * (p[2][2] - p[0][2]),
            (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]),
        ];
        let c: [f32; 3] = std::array::from_fn(|k| p[0][k] + p[1][k] + p[2][k]);
        let outward = n[0] * c[0] + n[1] * c[1] + n[2] * c[2] > 0.0;
        if outward {
            indices.extend_from_slice(&t);
        } else {
            indices.extend_from_slice(&[t[0], t[2], t[1]]);
        }
    }
    (positions, indices)
}

pub(crate) fn soup(triangles: &[Triangle]) -> (Vec<Vertex>, Vec<u32>) {
    let vertices = triangles
        .iter()
        .flatten()
        .map(|&position| Vertex {
            position,
            ..Vertex::default()
        })
        .collect::<Vec<_>>();
    let indices = (0..vertices.len() as u32).collect();
    (vertices, indices)
}

pub(crate) fn binary_stl(header: &[u8], triangles: &[Triangle]) -> Vec<u8> {
    let mut out = header.to_vec();
    out.resize(80, 0);
    out.extend_from_slice(&(triangles.len() as u32).to_le_bytes());
    for t in triangles {
        out.extend_from_slice(&[0u8; 12]);
        for v in t {
            for c in v {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
        out.extend_from_slice(&[0u8; 2]);
    }
    out
}

pub(crate) fn ascii_stl(triangles: &[Triangle]) -> String {
    let mut out = String::from("solid test\n");
    for t in triangles {
        out.push_str("  facet normal 0 0 0\n    outer loop\n");
        for v in t {
            out.push_str(&format!("      vertex {} {} {}\n", v[0], v[1], v[2]));
        }
        out.push_str("    endloop\n  endfacet\n");
    }
    out.push_str("endsolid test\n");
    out
}

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// A scene with nothing in it, to put points into.
pub(crate) fn empty_scene(format: super::ModelFormat) -> super::Scene {
    super::Scene {
        format,
        vertices: Vec::new(),
        indices: Vec::new(),
        parts: Vec::new(),
        materials: Vec::new(),
        textures: Vec::new(),
        bounds: super::Bounds::default(),
        up: super::UpAxis::Y,
        warnings: Vec::new(),
        vertex_colors: false,
        points: Vec::new(),
        cloud: Default::default(),
    }
}
