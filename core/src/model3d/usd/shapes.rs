//! The geometric prims of the schema (cube, sphere, cylinder, cone, capsule, plane) as meshes with
//! smooth analytic normals, tessellated at a fixed density.

use std::f64::consts::{PI, TAU};

use super::layer::Value;
use super::stage::Stage;
use crate::model3d::place::{Run, Shape};
use crate::model3d::scene::Vertex;

const SEGMENTS: usize = 48;
const RINGS: usize = 16;

/// The parameters of a shape, which also identify it: equal parameters give equal meshes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Params {
    pub kind: String,
    /// Sizes as bits of `f64`: size or radius, height, width, length.
    pub numbers: [u64; 4],
    /// 0 X, 1 Y, 2 Z.
    pub axis: u8,
}

fn number(stage: &Stage, prim: u32, name: &str, default: f64) -> f64 {
    stage
        .attr(prim, name)
        .and_then(|a| a.value.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(default)
}

pub(super) fn params(stage: &Stage, prim: u32, kind: &str) -> Params {
    let axis = match stage.attr(prim, "axis").map(|a| a.value) {
        Some(Value::S(s)) if s == "X" => 0,
        Some(Value::S(s)) if s == "Y" => 1,
        _ => 2,
    };
    let n = |name, d| number(stage, prim, name, d).to_bits();
    Params {
        kind: kind.to_string(),
        numbers: [
            if kind == "Cube" {
                n("size", 2.0)
            } else {
                n("radius", 1.0)
            },
            n("height", 2.0),
            n("width", 2.0),
            n("length", 2.0),
        ],
        axis,
    }
}

/// A point with its normal, before the axis is applied.
type Ring = Vec<(f64, f64, f64, f64)>;

struct Builder {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    axis: u8,
}

impl Builder {
    fn place(&self, p: [f64; 3]) -> [f32; 3] {
        let [x, y, z] = p;
        let q = match self.axis {
            0 => [z, x, y],
            1 => [y, z, x],
            _ => [x, y, z],
        };
        q.map(|v| v as f32)
    }

    fn vertex(&mut self, p: [f64; 3], n: [f64; 3]) -> u32 {
        self.vertices.push(Vertex {
            position: self.place(p),
            normal: self.place(n),
            ..Vertex::default()
        });
        self.vertices.len() as u32 - 1
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend_from_slice(&[a, b, c, a, c, d]);
    }

    /// A surface of revolution about Z through the rings `(radius, z, normal radius, normal z)`,
    /// first ring first. A ring of radius 0 is a pole.
    fn revolve(&mut self, rings: &Ring, u_scale: f64) {
        let _ = u_scale;
        let mut previous: Option<Vec<u32>> = None;
        for &(r, z, nr, nz) in rings {
            let row: Vec<u32> = (0..=SEGMENTS)
                .map(|s| {
                    let a = TAU * s as f64 / SEGMENTS as f64;
                    let (sn, cs) = a.sin_cos();
                    self.vertex([r * cs, r * sn, z], [nr * cs, nr * sn, nz])
                })
                .collect();
            if let Some(prev) = &previous {
                for s in 0..SEGMENTS {
                    let (a0, a1, b1, b0) = (prev[s], prev[s + 1], row[s + 1], row[s]);
                    self.quad(a0, a1, b1, b0);
                }
            }
            previous = Some(row);
        }
    }
}

fn disc(b: &mut Builder, z: f64, r: f64, up: bool) {
    let nz = if up { 1.0 } else { -1.0 };
    let rings: Ring = if up {
        vec![(r, z, 0.0, nz), (0.0, z, 0.0, nz)]
    } else {
        vec![(0.0, z, 0.0, nz), (r, z, 0.0, nz)]
    };
    b.revolve(&rings, 1.0);
}

pub(super) fn build(p: &Params) -> Option<Shape> {
    let f = |i: usize| f64::from_bits(p.numbers[i]);
    let (radius, height) = (f(0), f(1));
    let mut b = Builder {
        vertices: Vec::new(),
        indices: Vec::new(),
        axis: p.axis,
    };
    match p.kind.as_str() {
        "Cube" => {
            let h = radius / 2.0;
            let faces: [([f64; 3], [f64; 3], [f64; 3]); 6] = [
                ([1., 0., 0.], [0., 1., 0.], [0., 0., 1.]),
                ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
                ([0., 1., 0.], [0., 0., 1.], [1., 0., 0.]),
                ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
                ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
                ([0., 0., -1.], [0., 1., 0.], [1., 0., 0.]),
            ];
            b.axis = 2;
            for (n, u, v) in faces {
                let at = |a: f64, c: f64| std::array::from_fn(|k| h * (n[k] + a * u[k] + c * v[k]));
                let ids = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
                    .map(|(a, c)| b.vertex(at(a, c), n));
                b.quad(ids[0], ids[1], ids[2], ids[3]);
            }
        }
        "Sphere" => {
            let rings: Ring = (0..=RINGS)
                .map(|i| {
                    let t = PI * i as f64 / RINGS as f64 - PI / 2.0;
                    (radius * t.cos(), radius * t.sin(), t.cos(), t.sin())
                })
                .collect();
            b.revolve(&rings, 1.0);
        }
        "Cylinder" => {
            let h = height / 2.0;
            b.revolve(&vec![(radius, -h, 1.0, 0.0), (radius, h, 1.0, 0.0)], 1.0);
            disc(&mut b, h, radius, true);
            disc(&mut b, -h, radius, false);
        }
        "Cone" => {
            let h = height / 2.0;
            let slope = radius / height;
            let len = (1.0 + slope * slope).sqrt();
            b.revolve(
                &vec![
                    (radius, -h, 1.0 / len, slope / len),
                    (0.0, h, 1.0 / len, slope / len),
                ],
                1.0,
            );
            disc(&mut b, -h, radius, false);
        }
        "Capsule" => {
            let h = height / 2.0;
            let mut rings: Ring = Vec::new();
            for i in 0..=RINGS / 2 {
                let t = PI / 2.0 * i as f64 / (RINGS / 2) as f64 - PI / 2.0;
                rings.push((radius * t.cos(), -h + radius * t.sin(), t.cos(), t.sin()));
            }
            for i in 0..=RINGS / 2 {
                let t = PI / 2.0 * i as f64 / (RINGS / 2) as f64;
                rings.push((radius * t.cos(), h + radius * t.sin(), t.cos(), t.sin()));
            }
            b.revolve(&rings, 1.0);
        }
        "Plane" => {
            let (w, l) = (f(2) / 2.0, f(3) / 2.0);
            let ids = [(-w, -l), (w, -l), (w, l), (-w, l)]
                .map(|(x, y)| b.vertex([x, y, 0.0], [0.0, 0.0, 1.0]));
            b.quad(ids[0], ids[1], ids[2], ids[3]);
        }
        _ => return None,
    }
    let count = b.indices.len() as u32;
    Some(Shape {
        vertices: b.vertices,
        indices: b.indices,
        runs: vec![Run {
            slot: 0,
            first: 0,
            count,
        }],
        normals: true,
        colors: false,
    })
}
