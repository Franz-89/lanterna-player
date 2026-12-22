//! Normals for meshes that have none: smooth on curved surfaces, sharp across creases.
//!
//! Every pass is data-parallel for large meshes and the result never depends on the number of
//! threads: groups and their corners are always visited in index order.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use super::mesh::{PARALLEL_MIN_TRIANGLES, for_each_index, for_each_mut, inclusive_scan, par_map};
use super::scene::Vertex;

/// Faces that meet at an angle above this keep a sharp edge.
pub(crate) const DEFAULT_CREASE_DEG: f32 = 40.0;

/// Groups with more corners than this skip the crease test (all faces average): the test is
/// quadratic in the group size, and such a point is a degenerate fan.
const MAX_CREASE_GROUP: usize = 256;
/// Groups of up to this size look for an equal vertex in a list; bigger ones use a map.
const LINEAR_SEARCH_MAX: usize = 16;
/// Welded positions handled by one parallel task.
const GROUPS_PER_TASK: usize = 2048;

type Vec3 = [f32; 3];

/// One corner of a triangle, placed in the list of the corners that share its position.
#[derive(Clone, Copy)]
struct Corner {
    /// Index into the index buffer.
    corner: u32,
    /// Place of the first corner of the same group with the same vertex data as this one.
    first_equal: u32,
    normal: Vec3,
}

/// Fills the normals of `vertices` from the triangles in `indices`.
///
/// Vertices at the same position are welded for the computation. A corner takes the average of
/// the adjacent face normals (weighted by area) that lie within `crease_deg` of its own face;
/// corners with the same result, uv and colour share one output vertex, so a cube comes out with
/// 24 vertices and a sphere keeps one per position. The index buffer keeps its length and the order
/// of its corners (parts stay valid); unused vertices are dropped.
pub(crate) fn generate(vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>, crease_deg: f32) {
    let tris = indices.len() / 3;
    indices.truncate(tris * 3);
    if tris == 0 {
        vertices.clear();
        return;
    }
    let parallel = tris > PARALLEL_MIN_TRIANGLES;
    let corners = tris * 3;
    let n = vertices.len();
    let rep = weld(vertices, parallel, vertices.len() >= indices.len());

    let pos = |i: u32| vertices[i as usize].position;
    let face: Vec<Vec3> = par_map(tris, parallel, |t| {
        let (a, b, c) = (
            pos(indices[3 * t]),
            pos(indices[3 * t + 1]),
            pos(indices[3 * t + 2]),
        );
        cross(sub(b, a), sub(c, a))
    });
    let unit: Vec<Vec3> = par_map(tris, parallel, |t| normalized(face[t]).unwrap_or([0.0; 3]));

    // The corners of each welded position, side by side: `start[g]..start[g + 1]`.
    let cursor: Vec<AtomicU32> = par_map(n, parallel, |_| AtomicU32::new(0));
    for_each_index(corners, parallel, |c| {
        cursor[rep[indices[c] as usize] as usize].fetch_add(1, Relaxed);
    });
    let mut start: Vec<u32> = std::iter::once(0)
        .chain(cursor.iter().map(|c| c.load(Relaxed)))
        .collect();
    inclusive_scan(&mut start, parallel);
    for_each_index(n, parallel, |g| cursor[g].store(start[g], Relaxed));
    let slots: Vec<AtomicU32> = par_map(corners, parallel, |_| AtomicU32::new(0));
    for_each_index(corners, parallel, |c| {
        let g = rep[indices[c] as usize] as usize;
        let slot = cursor[g].fetch_add(1, Relaxed);
        slots[slot as usize].store(c as u32, Relaxed);
    });
    let mut places: Vec<Corner> = par_map(corners, parallel, |j| Corner {
        corner: slots[j].load(Relaxed),
        first_equal: 0,
        normal: [0.0; 3],
    });
    drop((slots, cursor));

    let threshold = crease_deg.to_radians().cos() - 1e-5;
    let same_data = |a: &Vertex, b: &Vertex| a.uv == b.uv && a.color == b.color;
    let process = |base: usize, group: &mut [Corner]| {
        let k = group.len();
        if k > 1 {
            group.sort_unstable_by_key(|p| p.corner);
        }
        let skip_test = k > MAX_CREASE_GROUP;
        for i in 0..k {
            let own = unit[group[i].corner as usize / 3];
            let all = skip_test || own == [0.0; 3];
            let mut sum = [0.0f32; 3];
            for p in group.iter() {
                let t = p.corner as usize / 3;
                if all || dot(own, unit[t]) >= threshold {
                    for (s, f) in sum.iter_mut().zip(face[t]) {
                        *s += f;
                    }
                }
            }
            group[i].normal = normalized(sum).unwrap_or([0.0, 0.0, 1.0]);
        }
        // Corners with the same normal, uv and colour share a vertex.
        let data = |p: &Corner| &vertices[indices[p.corner as usize] as usize];
        if k <= LINEAR_SEARCH_MAX {
            for i in 0..k {
                let mut first = base + i;
                for e in 0..i {
                    if group[e].first_equal as usize == base + e
                        && group[e].normal == group[i].normal
                        && same_data(data(&group[e]), data(&group[i]))
                    {
                        first = base + e;
                        break;
                    }
                }
                group[i].first_equal = first as u32;
            }
        } else {
            let mut seen: HashMap<Key, u32> = HashMap::with_capacity(k);
            for (i, p) in group.iter_mut().enumerate() {
                let key = Key::of(data(p), p.normal);
                p.first_equal = *seen.entry(key).or_insert((base + i) as u32);
            }
        }
    };
    let mut tasks: Vec<(usize, &mut [Corner])> = Vec::with_capacity(n / GROUPS_PER_TASK + 1);
    let mut rest = places.as_mut_slice();
    for first in (0..n).step_by(GROUPS_PER_TASK) {
        let last = (first + GROUPS_PER_TASK).min(n);
        let (head, tail) = rest.split_at_mut((start[last] - start[first]) as usize);
        tasks.push((first, head));
        rest = tail;
    }
    for_each_mut(&mut tasks, parallel, |_, (first, slice)| {
        let last = (*first + GROUPS_PER_TASK).min(n);
        let mut rest = &mut **slice;
        for g in *first..last {
            let (group, tail) = rest.split_at_mut((start[g + 1] - start[g]) as usize);
            rest = tail;
            if !group.is_empty() {
                process(start[g] as usize, group);
            }
        }
    });
    drop(tasks);

    // Output vertices are numbered by the order of their first corner.
    let mut number: Vec<u32> = par_map(corners, parallel, |j| {
        u32::from(places[j].first_equal as usize == j)
    });
    inclusive_scan(&mut number, parallel);
    let out_len = number[corners - 1] as usize;
    let out = par_map(out_len, parallel, |o| {
        let j = number.partition_point(|&x| x as usize <= o);
        let p = &places[j];
        Vertex {
            normal: p.normal,
            ..vertices[indices[p.corner as usize] as usize]
        }
    });
    let new_index: Vec<AtomicU32> = par_map(corners, parallel, |_| AtomicU32::new(0));
    for_each_index(corners, parallel, |j| {
        let p = &places[j];
        new_index[p.corner as usize].store(number[p.first_equal as usize] - 1, Relaxed);
    });
    *indices = par_map(corners, parallel, |c| new_index[c].load(Relaxed));
    *vertices = out;
}

#[derive(PartialEq, Eq, Hash)]
struct Key([u32; 5], [u8; 4]);

impl Key {
    fn of(v: &Vertex, normal: Vec3) -> Self {
        let b = |f: f32| if f == 0.0 { 0 } else { f.to_bits() };
        Key(
            [
                b(normal[0]),
                b(normal[1]),
                b(normal[2]),
                b(v.uv[0]),
                b(v.uv[1]),
            ],
            v.color,
        )
    }
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The vector scaled to length 1; `None` for a zero or non-finite one.
fn normalized(v: Vec3) -> Option<Vec3> {
    let len = dot(v, v).sqrt();
    (len > 1e-30 && len.is_finite()).then(|| [v[0] / len, v[1] / len, v[2] / len])
}

/// The bit pattern of a position, with -0 equal to +0.
fn position_key(p: Vec3) -> [u32; 3] {
    p.map(|f| if f == 0.0 { 0 } else { f.to_bits() })
}

fn position_hash(key: [u32; 3]) -> u64 {
    let mut h = (u64::from(key[0]) << 32 | u64::from(key[1])).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h = (h.rotate_left(29) ^ u64::from(key[2])).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^ (h >> 31)
}

/// For every vertex, the lowest index of a vertex at the same position.
///
/// A shared open-addressing table: every vertex claims a slot or lowers the vertex stored in the
/// slot of its position, then looks its position up again, so the answer does not depend on the
/// order the threads ran in. `soup` says the mesh has about one vertex per triangle corner (most
/// positions repeat), which allows a small table; a table that proves too small is replaced by
/// one four times bigger.
fn weld(vertices: &[Vertex], parallel: bool, soup: bool) -> Vec<u32> {
    let n = vertices.len();
    let mut size = (if soup { n / 2 } else { n * 2 })
        .next_power_of_two()
        .max(16);
    loop {
        if let Some(rep) = weld_with(vertices, parallel, size) {
            return rep;
        }
        size *= 4;
    }
}

/// Longest run of occupied slots tolerated before the table counts as too small.
const MAX_PROBES: usize = 64;

/// One attempt of [`weld`] with a table of `size` slots (a power of two); `None` when it was too
/// small. An entry holds the high half of the hash (to skip other positions without reading
/// them) and the vertex number plus one.
fn weld_with(vertices: &[Vertex], parallel: bool, size: usize) -> Option<Vec<u32>> {
    let n = vertices.len();
    let mask = size - 1;
    let limit = MAX_PROBES.min(size);
    let table: Vec<AtomicU64> = par_map(size, parallel, |_| AtomicU64::new(0));
    let full = AtomicBool::new(false);
    let key_of = |v: usize| position_key(vertices[v].position);
    let entry = |v: usize, h: u64| (h & !0xFFFF_FFFF) | (v as u64 + 1);
    let tag = |h: u64| h >> 32;
    let vertex_of = |e: u64| (e & 0xFFFF_FFFF) as usize - 1;

    for_each_index(n, parallel, |v| {
        let key = key_of(v);
        let h = position_hash(key);
        let mut slot = h as usize & mask;
        for _ in 0..limit {
            let mut e = table[slot].load(Relaxed);
            if e == 0 {
                match table[slot].compare_exchange(0, entry(v, h), Relaxed, Relaxed) {
                    Ok(_) => return,
                    Err(now) => e = now,
                }
            }
            if tag(e) == tag(h) && key_of(vertex_of(e)) == key {
                table[slot].fetch_min(entry(v, h), Relaxed);
                return;
            }
            slot = (slot + 1) & mask;
        }
        full.store(true, Relaxed);
    });
    if full.load(Relaxed) {
        return None;
    }
    Some(par_map(n, parallel, |v| {
        let key = key_of(v);
        let h = position_hash(key);
        let mut slot = h as usize & mask;
        loop {
            let e = table[slot].load(Relaxed);
            if tag(e) == tag(h) && key_of(vertex_of(e)) == key {
                return vertex_of(e) as u32;
            }
            slot = (slot + 1) & mask;
        }
    }))
}

#[cfg(test)]
mod tests;
