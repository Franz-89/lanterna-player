//! A mesh as the renderer wants it: triangles, a normal for every corner (flat faces keep their own,
//! smooth ones share the average of the smooth faces around a point, split by sharp edges), welded
//! with the uv and colour of the corner.

use super::super::error::ModelError;
use super::super::mesh::{MAX_INDICES, MAX_VERTICES};
use super::super::normals::weld_keys;
use super::super::place::{Run, Shape};
use super::super::scene::Vertex;
use super::mesh::MeshData;

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: V3) -> V3 {
    let l = length(a);
    if l > 0.0 && l.is_finite() {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        [0.0; 3]
    }
}

fn point(d: &MeshData, corner: usize) -> V3 {
    let p = d.positions[d.corner_vert[corner] as usize];
    [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]
}

/// The normal of a face by Newell's method, which holds for any polygon, scaled by its area.
fn face_normal(d: &MeshData, start: usize, len: usize) -> V3 {
    let mut n = [0.0f64; 3];
    for k in 0..len {
        let a = point(d, start + k);
        let b = point(d, start + (k + 1) % len);
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    n
}

/// Triangles of a face as corner indices, pushed to `out`. Quads split along the shorter diagonal,
/// larger polygons by ear clipping in their own plane (a fan when that fails).
fn triangulate(
    d: &MeshData,
    start: usize,
    len: usize,
    normal: V3,
    budget: &mut u64,
    clipping: &mut Clipping,
    out: &mut Vec<[u32; 3]>,
) {
    let c = |k: usize| (start + k) as u32;
    match len {
        0..=2 => {}
        3 => out.push([c(0), c(1), c(2)]),
        4 => {
            let long = |a: usize, b: usize| length(sub(point(d, start + a), point(d, start + b)));
            if long(1, 3) < long(0, 2) {
                out.push([c(0), c(1), c(3)]);
                out.push([c(1), c(2), c(3)]);
            } else {
                out.push([c(0), c(1), c(2)]);
                out.push([c(0), c(2), c(3)]);
            }
        }
        _ => {
            if len > 256 || !ear_clip(d, start, len, normal, budget, out) {
                clipping.fanned += 1;
                for k in 1..len - 1 {
                    out.push([c(0), c(k), c(k + 1)]);
                }
            } else {
                clipping.clipped += 1;
            }
        }
    }
}

/// How the polygons of five corners or more were split.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Clipping {
    pub clipped: usize,
    pub fanned: usize,
}

/// Most steps of ear clipping spent on one mesh; the faces after that are fans.
pub(super) const EAR_BUDGET: u64 = 1 << 25;

/// Ear clipping of a simple polygon. Gives up (false, nothing pushed) when no ear is found or the
/// budget of steps runs out.
fn ear_clip(
    d: &MeshData,
    start: usize,
    len: usize,
    normal: V3,
    budget: &mut u64,
    out: &mut Vec<[u32; 3]>,
) -> bool {
    // Drop the axis the normal points along most.
    let axis = (0..3)
        .max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
        .unwrap_or(2);
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let flip = normal[axis] < 0.0;
    let pts: Vec<[f64; 2]> = (0..len)
        .map(|k| {
            let p = point(d, start + k);
            [p[u], p[v]]
        })
        .collect();
    let turn = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        let t = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if flip { -t } else { t }
    };
    let inside = |p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        turn(a, b, p) >= 0.0 && turn(b, c, p) >= 0.0 && turn(c, a, p) >= 0.0
    };
    let mut ring: Vec<usize> = (0..len).collect();
    let mut made = Vec::with_capacity(len - 2);
    while ring.len() > 3 {
        let n = ring.len();
        let ear = (0..n).find(|&i| {
            *budget = budget.saturating_sub(n as u64);
            if *budget == 0 {
                return true;
            }
            let (a, b, c) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
            if turn(pts[a], pts[b], pts[c]) <= 0.0 {
                return false;
            }
            !ring
                .iter()
                .any(|&o| o != a && o != b && o != c && inside(pts[o], pts[a], pts[b], pts[c]))
        });
        let Some(i) = ear else {
            return false;
        };
        if *budget == 0 {
            return false;
        }
        let (a, b, c) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
        made.push([(start + a) as u32, (start + b) as u32, (start + c) as u32]);
        ring.remove(i);
    }
    made.push([
        (start + ring[0]) as u32,
        (start + ring[1]) as u32,
        (start + ring[2]) as u32,
    ]);
    out.extend(made);
    true
}

/// A normal for each corner, and the group of corners that share it (the lowest corner of the
/// group). Corners of faces without area get a zero normal.
fn corner_normals(d: &MeshData, face_normals: &[V3]) -> (Vec<[f32; 3]>, Vec<u32>) {
    let nl = d.corner_vert.len();
    let mut normal = vec![[0.0f32; 3]; nl];
    let mut group: Vec<u32> = (0..nl as u32).collect();
    let mut face_of = vec![u32::MAX; nl];
    for (f, (&s, &n)) in d.face_start.iter().zip(&d.face_len).enumerate() {
        if n >= 3 {
            for c in s..s + n {
                face_of[c as usize] = f as u32;
            }
        }
    }
    let smooth = |f: u32| d.flat.get(f as usize).copied() != Some(true);

    // Corners by point.
    let nv = d.positions.len();
    let mut first = vec![0u32; nv + 1];
    for (c, &f) in face_of.iter().enumerate() {
        if f != u32::MAX {
            first[d.corner_vert[c] as usize + 1] += 1;
        }
    }
    for v in 0..nv {
        first[v + 1] += first[v];
    }
    let mut fill = first.clone();
    let mut by_point = vec![0u32; first[nv] as usize];
    for (c, &f) in face_of.iter().enumerate() {
        if f != u32::MAX {
            let v = d.corner_vert[c] as usize;
            by_point[fill[v] as usize] = c as u32;
            fill[v] += 1;
        }
    }

    // The corner before and after one in its face.
    let around = |c: usize| {
        let f = face_of[c] as usize;
        let (s, n) = (d.face_start[f] as usize, d.face_len[f] as usize);
        let k = c - s;
        (s + (k + n - 1) % n, s + (k + 1) % n)
    };
    let sharp = |a: u32, b: u32| d.sharp_edges.binary_search(&(a.min(b), a.max(b))).is_ok();

    fn root(parent: &mut [u32], mut x: u32) -> u32 {
        while parent[x as usize] != x {
            parent[x as usize] = parent[parent[x as usize] as usize];
            x = parent[x as usize];
        }
        x
    }
    let mut parent: Vec<u32> = Vec::new();
    let mut edges: Vec<(u32, u32)> = Vec::new();
    let mut sums: Vec<[f64; 3]> = Vec::new();
    for v in 0..nv {
        let corners = &by_point[first[v] as usize..first[v + 1] as usize];
        if corners.is_empty() {
            continue;
        }
        let k = corners.len();
        parent.clear();
        parent.extend(0..k as u32);
        // The edges at this point: (the other end, the local index of a corner using it).
        edges.clear();
        for (i, &c) in corners.iter().enumerate() {
            let (p, n) = around(c as usize);
            edges.push((d.corner_vert[p], i as u32));
            edges.push((d.corner_vert[n], i as u32));
        }
        edges.sort_unstable();
        let mut at = 0;
        while at < edges.len() {
            let end = at
                + edges[at..]
                    .iter()
                    .take_while(|e| e.0 == edges[at].0)
                    .count();
            // An edge between exactly two corners joins them unless something splits it.
            if end - at == 2 && edges[at].1 != edges[at + 1].1 {
                let (a, b) = (
                    corners[edges[at].1 as usize],
                    corners[edges[at + 1].1 as usize],
                );
                let (fa, fb) = (face_of[a as usize], face_of[b as usize]);
                let mut join = smooth(fa) && smooth(fb) && !sharp(v as u32, edges[at].0);
                if let (true, Some(limit)) = (join, d.smooth_cos) {
                    let (na, nb) = (
                        unit(face_normals[fa as usize]),
                        unit(face_normals[fb as usize]),
                    );
                    join = dot(na, nb) >= f64::from(limit);
                }
                if join {
                    let (ra, rb) = (
                        root(&mut parent, edges[at].1),
                        root(&mut parent, edges[at + 1].1),
                    );
                    if ra != rb {
                        parent[ra.max(rb) as usize] = ra.min(rb);
                    }
                }
            }
            at = end;
        }
        // The normal of a group: the faces around the point, each weighted by its corner angle.
        sums.clear();
        sums.resize(k, [0.0; 3]);
        let pv = {
            let p = d.positions[v];
            [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]
        };
        for (i, &c) in corners.iter().enumerate() {
            let f = face_of[c as usize];
            let r = root(&mut parent, i as u32) as usize;
            let (p, n) = around(c as usize);
            let weight = if smooth(f) {
                let (e0, e1) = (unit(sub(point(d, p), pv)), unit(sub(point(d, n), pv)));
                dot(e0, e1).clamp(-1.0, 1.0).acos()
            } else {
                1.0
            };
            let fnorm = unit(face_normals[f as usize]);
            for a in 0..3 {
                sums[r][a] += fnorm[a] * weight;
            }
            group[c as usize] = corners[r];
        }
        for (i, &c) in corners.iter().enumerate() {
            let f = face_of[c as usize];
            let r = root(&mut parent, i as u32) as usize;
            let total = if smooth(f) {
                unit(sums[r])
            } else {
                unit(face_normals[f as usize])
            };
            // A group that cancels out takes the normal of its own face.
            let total = if total == [0.0; 3] {
                unit(face_normals[f as usize])
            } else {
                total
            };
            normal[c as usize] = [total[0] as f32, total[1] as f32, total[2] as f32];
            if !smooth(f) {
                group[c as usize] = c;
            }
        }
    }
    (normal, group)
}

/// Builds the shape of `d`: `slots` is how many material slots the mesh has, `colors` whether the
/// vertex colours are drawn.
pub(crate) fn build(d: &MeshData, colors: bool) -> Result<Shape, ModelError> {
    build_within(d, colors, EAR_BUDGET).map(|b| b.0)
}

/// [`build`] with a budget of ear clipping steps; also says how many polygons (of five corners or
/// more) were ear clipped and how many were split as fans.
pub(crate) fn build_within(
    d: &MeshData,
    colors: bool,
    ear_budget: u64,
) -> Result<(Shape, Clipping), ModelError> {
    let nl = d.corner_vert.len();
    let face_normals: Vec<V3> = d
        .face_start
        .iter()
        .zip(&d.face_len)
        .map(|(&s, &n)| {
            if n >= 3 {
                face_normal(d, s as usize, n as usize)
            } else {
                [0.0; 3]
            }
        })
        .collect();
    let (normals, group) = corner_normals(d, &face_normals);

    // Triangles, grouped by material slot.
    let slot_of = |f: usize| usize::from(d.material.get(f).copied().unwrap_or(0));
    let mut tris: Vec<(u16, [u32; 3])> = Vec::new();
    let mut scratch = Vec::new();
    let mut budget = ear_budget;
    let mut clipping = Clipping::default();
    for f in 0..d.face_start.len() {
        scratch.clear();
        triangulate(
            d,
            d.face_start[f] as usize,
            d.face_len[f] as usize,
            face_normals[f],
            &mut budget,
            &mut clipping,
            &mut scratch,
        );
        if (tris.len() + scratch.len()) * 3 > MAX_INDICES {
            return Err(ModelError::malformed("the model has too many vertices"));
        }
        tris.extend(scratch.iter().map(|&t| (slot_of(f) as u16, t)));
    }
    tris.sort_by_key(|t| t.0);

    // Welded vertices: a corner is the same vertex as another when its point, normal group, uv and
    // colour agree.
    let use_color = colors && d.color.len() == nl;
    let use_uv = d.uv.len() == nl;
    let mut used = vec![false; nl];
    for (_, t) in &tris {
        for &c in t {
            used[c as usize] = true;
        }
    }
    let key_of = |c: usize| -> [u32; 5] {
        if !used[c] {
            return [u32::MAX, c as u32, 0, 0, 0];
        }
        let uv = if use_uv { d.uv[c] } else { [0.0; 2] };
        let rgba = if use_color { d.color[c] } else { [255; 4] };
        [
            d.corner_vert[c],
            group[c],
            uv[0].to_bits(),
            uv[1].to_bits(),
            u32::from_le_bytes(rgba),
        ]
    };
    let rep = weld_keys::<5, _>(nl, key_of);
    let mut id = vec![u32::MAX; nl];
    let mut vertices: Vec<Vertex> = Vec::new();
    for c in 0..nl {
        if !used[c] {
            continue;
        }
        let r = rep[c] as usize;
        if r == c {
            if vertices.len() >= MAX_VERTICES {
                return Err(ModelError::malformed("the model has too many vertices"));
            }
            id[c] = vertices.len() as u32;
            let uv = if use_uv { d.uv[c] } else { [0.0; 2] };
            vertices.push(Vertex {
                position: d.positions[d.corner_vert[c] as usize],
                normal: normals[c],
                uv: [uv[0], 1.0 - uv[1]],
                color: if use_color { d.color[c] } else { [255; 4] },
            });
        } else {
            id[c] = id[r];
        }
    }
    let mut indices = Vec::with_capacity(tris.len() * 3);
    let mut runs: Vec<Run> = Vec::new();
    for (slot, t) in &tris {
        match runs.last_mut() {
            Some(run) if run.slot == u32::from(*slot) => run.count += 3,
            _ => runs.push(Run {
                slot: u32::from(*slot),
                first: indices.len() as u32,
                count: 3,
            }),
        }
        indices.extend(t.iter().map(|&c| id[c as usize]));
    }
    let shape = Shape {
        vertices,
        indices,
        runs,
        normals: true,
        colors: use_color,
    };
    Ok((shape, clipping))
}
