//! The node tree: which meshes are placed where, and how a placement moves positions and normals.

use ::gltf::json::{self, scene::Node};

use super::super::error::ModelError;
use super::accessor::bad;

/// Column-major 4x4 matrix, `m[column * 4 + row]` as in glTF.
type Mat4 = [f32; 16];

const IDENTITY: Mat4 = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

/// More visits than this mean the node graph loops or repeats a subtree exponentially.
const MAX_NODE_VISITS: usize = 2_000_000;
/// Most placements of meshes that have geometry; every one becomes a job of its own.
const MAX_PLACEMENTS: usize = 1 << 18;

fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    out
}

fn local_matrix(node: &Node) -> Mat4 {
    if let Some(m) = node.matrix {
        return m;
    }
    let t = node.translation.unwrap_or([0.0; 3]);
    let s = node.scale.unwrap_or([1.0; 3]);
    let [x, y, z, w] = node.rotation.map_or([0.0, 0.0, 0.0, 1.0], |q| q.0);
    let len = (x * x + y * y + z * z + w * w).sqrt();
    let [x, y, z, w] = if len > 0.0 {
        [x / len, y / len, z / len, w / len]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    };
    let r = [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y + z * w),
            2. * (x * z - y * w),
        ],
        [
            2. * (x * y - z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z + x * w),
        ],
        [
            2. * (x * z + y * w),
            2. * (y * z - x * w),
            1. - 2. * (x * x + y * y),
        ],
    ];
    let mut m = IDENTITY;
    for c in 0..3 {
        for row in 0..3 {
            m[c * 4 + row] = r[c][row] * s[c];
        }
        m[12 + c] = t[c];
    }
    m
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// A placement of a mesh: what happens to its positions and normals.
pub(super) struct Placement {
    pub mesh: usize,
    m: Mat4,
    /// Columns of the cofactor matrix of the upper 3x3, signed by the determinant: the normal matrix
    /// up to a positive scale.
    normal: [[f32; 3]; 3],
    identity: bool,
    /// A mirroring transform reverses the winding of every triangle.
    pub flip: bool,
}

impl Placement {
    fn new(mesh: usize, m: Mat4) -> Self {
        let c0 = [m[0], m[1], m[2]];
        let c1 = [m[4], m[5], m[6]];
        let c2 = [m[8], m[9], m[10]];
        let n0 = cross(c1, c2);
        let det = c0[0] * n0[0] + c0[1] * n0[1] + c0[2] * n0[2];
        let sign = if det < 0.0 { -1.0 } else { 1.0 };
        let scaled = |v: [f32; 3]| v.map(|x| x * sign);
        Self {
            mesh,
            m,
            normal: [scaled(n0), scaled(cross(c2, c0)), scaled(cross(c0, c1))],
            identity: m == IDENTITY,
            flip: det < 0.0,
        }
    }

    #[inline]
    pub fn point(&self, p: [f32; 3]) -> [f32; 3] {
        if self.identity {
            return p;
        }
        let m = &self.m;
        [
            m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
            m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
            m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
        ]
    }

    /// The transformed normal, unit length (a zero vector stays zero).
    #[inline]
    pub fn normal(&self, n: [f32; 3]) -> [f32; 3] {
        let c = &self.normal;
        let v = if self.identity {
            n
        } else {
            [
                c[0][0] * n[0] + c[1][0] * n[1] + c[2][0] * n[2],
                c[0][1] * n[0] + c[1][1] * n[1] + c[2][1] * n[2],
                c[0][2] * n[0] + c[1][2] * n[1] + c[2][2] * n[2],
            ]
        };
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if len > 0.0 && len.is_finite() {
            [v[0] / len, v[1] / len, v[2] / len]
        } else {
            [0.0; 3]
        }
    }
}

/// Where the meshes of the default scene are placed.
pub(super) struct Placements {
    /// Every placement of a mesh that has something to draw, in file order.
    pub list: Vec<Placement>,
    /// How many times each mesh is placed, with or without geometry: the primitives that are
    /// skipped are counted from this, once per mesh.
    pub uses: Vec<usize>,
}

/// Every placement of a mesh in the default scene: the scene named by the file, else the first,
/// else every node nobody is a child of. A file with meshes and no nodes places each mesh as is.
///
/// `cost[mesh]` is the `[vertices, indices]` one placement of a mesh adds. The walk stops with an
/// error as soon as the placements add more than `limit`, so a tree that repeats a big mesh a
/// million times never gets as far as allocating anything. A placement of a mesh with nothing to
/// draw is only counted in `uses`.
pub(super) fn placements(
    root: &json::Root,
    cost: &[[usize; 2]],
    limit: [usize; 2],
) -> Result<Placements, ModelError> {
    let mut total = [0usize; 2];
    let mut uses = vec![0usize; root.meshes.len()];
    let mut out: Vec<Placement> = Vec::new();
    let mut place = |mesh: usize, m: Mat4, out: &mut Vec<Placement>| {
        uses[mesh] += 1;
        let c = cost.get(mesh).copied().unwrap_or([0; 2]);
        if c[0] > 0 {
            total = [total[0].saturating_add(c[0]), total[1].saturating_add(c[1])];
            if total[0] > limit[0] || total[1] > limit[1] || out.len() >= MAX_PLACEMENTS {
                return Err(bad("the model has too many vertices"));
            }
            out.push(Placement::new(mesh, m));
        }
        Ok(())
    };
    if root.nodes.is_empty() {
        for i in 0..root.meshes.len() {
            place(i, IDENTITY, &mut out)?;
        }
        return Ok(Placements { list: out, uses });
    }
    let roots: Vec<usize> = match root
        .scene
        .and_then(|s| root.scenes.get(s.value()))
        .or_else(|| root.scenes.first())
    {
        Some(scene) => scene.nodes.iter().map(|n| n.value()).collect(),
        None => {
            let mut is_child = vec![false; root.nodes.len()];
            for child in root.nodes.iter().flat_map(|n| n.children.iter().flatten()) {
                if let Some(c) = is_child.get_mut(child.value()) {
                    *c = true;
                }
            }
            (0..root.nodes.len()).filter(|&i| !is_child[i]).collect()
        }
    };
    let mut out = Vec::new();
    let mut visits = 0usize;
    // Reversed, so that the tree is walked in file order.
    let mut stack: Vec<(usize, Mat4)> = roots.iter().rev().map(|&n| (n, IDENTITY)).collect();
    while let Some((index, parent)) = stack.pop() {
        visits += 1;
        if visits > MAX_NODE_VISITS {
            return Err(bad("the node tree loops or is far too large"));
        }
        let node = root
            .nodes
            .get(index)
            .ok_or_else(|| bad("a node index is out of range"))?;
        let world = mul(&parent, &local_matrix(node));
        if let Some(mesh) = node.mesh {
            if mesh.value() >= root.meshes.len() {
                return Err(bad("a mesh index is out of range"));
            }
            place(mesh.value(), world, &mut out)?;
        }
        if stack.len() + node.children.as_ref().map_or(0, Vec::len) > MAX_NODE_VISITS {
            return Err(bad("the node tree loops or is far too large"));
        }
        for child in node.children.iter().flatten().rev() {
            stack.push((child.value(), world));
        }
    }
    Ok(Placements { list: out, uses })
}
