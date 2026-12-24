//! UsdSkel at one pose: the skeleton's joints at the first sample of its animation (or at rest),
//! the skinning matrices `inverse(bind) * joint`, and linear blend skinning of a mesh's points.
//! The points come out in skeleton space; the mesh is then placed by the skeleton's own matrix.

use std::collections::HashMap;

use rayon::prelude::*;

use super::layer::Value;
use super::stage::Stage;
use super::xform::{ID, M4, from_f32, invert, mul, point, quaternion, scale, translation};

/// Joints one skeleton may have.
const MAX_JOINTS: usize = 1 << 16;

/// The skinning matrices of a skeleton in one pose and the names of its joints.
pub(super) struct Pose {
    matrices: Vec<M4>,
    index: HashMap<String, usize>,
}

fn matrices(v: Option<Value>) -> Option<Vec<M4>> {
    match v? {
        Value::Fs(16, f) => f
            .as_chunks::<16>()
            .0
            .iter()
            .map(|m| Some(from_f32(m)))
            .collect(),
        _ => None,
    }
}

fn names(stage: &Stage, prim: u32, name: &str) -> Option<Vec<String>> {
    match stage.attr(prim, name)?.value {
        Value::Ss(s) if s.len() <= MAX_JOINTS => Some(s),
        _ => None,
    }
}

/// The pose of `skeleton`, animated by `animation` when it names one.
pub(super) fn pose(stage: &Stage, skeleton: u32, animation: Option<u32>) -> Option<Pose> {
    let joints = names(stage, skeleton, "joints")?;
    let n = joints.len();
    let bind = matrices(stage.attr(skeleton, "bindTransforms").map(|a| a.value))?;
    let rest = matrices(stage.attr(skeleton, "restTransforms").map(|a| a.value));
    if bind.len() != n || n == 0 {
        return None;
    }
    let index: HashMap<String, usize> = joints.iter().cloned().zip(0..).collect();

    // Local transforms: from the animation where it has the joint, else the rest pose.
    let mut local: Vec<M4> = (0..n)
        .map(|i| rest.as_ref().and_then(|r| r.get(i)).copied().unwrap_or(ID))
        .collect();
    if let Some(anim) = animation
        && let Some(anim_joints) = names(stage, anim, "joints")
    {
        // A time sample wins over a default, as at a time of the animation.
        let get = |name: &str| {
            let a = stage.attr(anim, name)?;
            stage
                .layer(a.layer)
                .field(a.node, "timeSamples")
                .or(Some(a.value))
        };
        let (t, r, s) = (get("translations"), get("rotations"), get("scales"));
        if let (Some(Value::Fs(3, t)), Some(Value::Fs(4, r)), Some(Value::Fs(3, s))) = (t, r, s) {
            for (k, name) in anim_joints.iter().enumerate() {
                let Some(&j) = index.get(name) else { continue };
                if (k + 1) * 3 > t.len() || (k + 1) * 4 > r.len() || (k + 1) * 3 > s.len() {
                    break;
                }
                let d = |x: f32| f64::from(x);
                let ts = [d(t[k * 3]), d(t[k * 3 + 1]), d(t[k * 3 + 2])];
                let sc = [d(s[k * 3]), d(s[k * 3 + 1]), d(s[k * 3 + 2])];
                let q = [
                    d(r[k * 4]),
                    d(r[k * 4 + 1]),
                    d(r[k * 4 + 2]),
                    d(r[k * 4 + 3]),
                ];
                local[j] = mul(&mul(&scale(sc), &quaternion(q)), &translation(ts));
            }
        }
    }

    // Joint matrices in skeleton space: a joint's local matrix on its parent's.
    let parent: Vec<Option<usize>> = joints
        .iter()
        .map(|j| j.rsplit_once('/').and_then(|(p, _)| index.get(p).copied()))
        .collect();
    let mut world: Vec<Option<M4>> = vec![None; n];
    for start in 0..n {
        let mut chain = Vec::new();
        let mut at = Some(start);
        while let Some(j) = at {
            if world[j].is_some() || chain.len() > n {
                break;
            }
            chain.push(j);
            at = parent[j];
        }
        for &j in chain.iter().rev() {
            let above = parent[j].and_then(|p| world[p]).unwrap_or(ID);
            world[j] = Some(mul(&local[j], &above));
        }
    }
    let matrices = (0..n)
        .map(|j| {
            let inverse = invert(&bind[j]).unwrap_or(ID);
            mul(&inverse, &world[j].unwrap_or(ID))
        })
        .collect();
    Some(Pose { matrices, index })
}

/// A mesh moved by a pose: its points, and for each point the 3x3 matrix its normals go through
/// (the cofactors of the blended rotation part, which keeps normals square to the surface under
/// scaling).
pub(super) struct Skinned {
    pub points: Vec<f32>,
    pub normal_frames: Vec<f32>,
}

/// The 3x3 matrix whose product with a normal (a row) gives the normal after `m`.
fn cofactors(m: &[f64; 9]) -> [f64; 9] {
    let c = |a: usize, b: usize, d: usize, e: usize| m[a] * m[e] - m[b] * m[d];
    let det = m[0] * c(4, 5, 7, 8) - m[1] * c(3, 5, 6, 8) + m[2] * c(3, 4, 6, 7);
    let sign = if det < 0.0 { -1.0 } else { 1.0 };
    [
        c(4, 5, 7, 8),
        -c(3, 5, 6, 8),
        c(3, 4, 6, 7),
        -c(1, 2, 7, 8),
        c(0, 2, 6, 8),
        -c(0, 1, 6, 7),
        c(1, 2, 4, 5),
        -c(0, 2, 3, 5),
        c(0, 1, 3, 4),
    ]
    .map(|v| v * sign)
}

/// The points of a mesh moved by the pose, or `None` when the mesh has no usable weights.
pub(super) fn apply(stage: &Stage, mesh: u32, pose: &Pose) -> Option<Skinned> {
    let Value::Fs(3, points) = stage.attr(mesh, "points")?.value else {
        return None;
    };
    let n = points.len() / 3;
    let indices = match stage.attr(mesh, "primvars:skel:jointIndices")?.value {
        Value::Is(i) => i,
        _ => return None,
    };
    let weights = match stage.attr(mesh, "primvars:skel:jointWeights")?.value {
        Value::Fs(1, w) => w,
        _ => return None,
    };
    if n == 0 || indices.len() != weights.len() || indices.len() % n != 0 {
        return None;
    }
    let per = indices.len() / n;
    let geom = match stage
        .attr(mesh, "primvars:skel:geomBindTransform")
        .map(|a| a.value)
    {
        Some(Value::F(m)) if m.len() == 16 => m.try_into().ok()?,
        _ => ID,
    };
    // The mesh may list the joints its indices refer to.
    let map: Option<Vec<usize>> = names(stage, mesh, "skel:joints").map(|list| {
        list.iter()
            .map(|name| pose.index.get(name).copied().unwrap_or(usize::MAX))
            .collect()
    });
    let joint = |i: i32| -> Option<&M4> {
        let i = usize::try_from(i).ok()?;
        let j = match &map {
            Some(m) => *m.get(i)?,
            None => i,
        };
        pose.matrices.get(j)
    };
    let mut out = vec![0f32; points.len()];
    let mut frames = vec![0f32; points.len() * 3];
    let one = |(v, (out, frame)): (usize, (&mut [f32], &mut [f32]))| {
        let p = point(
            &geom,
            [
                f64::from(points[v * 3]),
                f64::from(points[v * 3 + 1]),
                f64::from(points[v * 3 + 2]),
            ],
        );
        let mut sum = [0.0f64; 3];
        let mut rot = [0.0f64; 9];
        let mut total = 0.0f64;
        for k in 0..per {
            let w = f64::from(weights[v * per + k]);
            if w == 0.0 {
                continue;
            }
            if let Some(m) = joint(indices[v * per + k]) {
                let q = point(m, p);
                for c in 0..3 {
                    sum[c] += w * q[c];
                }
                for r in 0..3 {
                    for c in 0..3 {
                        rot[r * 3 + c] += w * m[r * 4 + c];
                    }
                }
                total += w;
            }
        }
        // The weights count as they are relative to each other, whatever they add up to.
        for c in 0..3 {
            out[c] = if total > 0.0 {
                (sum[c] / total) as f32
            } else {
                p[c] as f32
            };
        }
        let mut f = if total > 0.0 {
            rot.map(|v| v / total)
        } else {
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]
        };
        // The bind transform sits before the joints.
        let g = [
            geom[0], geom[1], geom[2], geom[4], geom[5], geom[6], geom[8], geom[9], geom[10],
        ];
        let mut after = [0.0f64; 9];
        for r in 0..3 {
            for c in 0..3 {
                after[r * 3 + c] = (0..3).map(|k| g[r * 3 + k] * f[k * 3 + c]).sum();
            }
        }
        f = cofactors(&after);
        for (d, v) in frame.iter_mut().zip(f) {
            *d = v as f32;
        }
    };
    if n > 8192 {
        out.par_chunks_mut(3)
            .zip(frames.par_chunks_mut(9))
            .enumerate()
            .for_each(one);
    } else {
        out.chunks_mut(3)
            .zip(frames.chunks_mut(9))
            .enumerate()
            .for_each(one);
    }
    Some(Skinned {
        points: out,
        normal_frames: frames,
    })
}
