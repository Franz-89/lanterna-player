//! Normals for meshes that have none: smooth on curved surfaces, sharp across creases.
//!
//! Every pass is data-parallel for large meshes and the result never depends on the number of
//! threads: groups and their corners are always visited in index order.

use std::collections::HashMap;
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use rayon::prelude::*;

use super::mesh::{PARALLEL_MIN_TRIANGLES, for_each_index, inclusive_scan, par_map};
use super::scene::Vertex;

/// Faces that meet at an angle above this keep a sharp edge.
pub(crate) const DEFAULT_CREASE_DEG: f32 = 40.0;

/// Groups with more corners than this skip the crease test (all faces average, one sum for the
/// whole group): the test is quadratic in the group size, and such a point is a degenerate fan or
/// the apex of a huge cone, shaded smooth.
const MAX_CREASE_GROUP: usize = 256;
/// Groups of up to this size look for an equal vertex in a list; bigger ones use a map.
const LINEAR_SEARCH_MAX: usize = 16;
/// Welded positions handled by one parallel task.
const GROUPS_PER_TASK: usize = 2048;
/// Corners deduplicated together by [`weld_soup`]: the local table stays in the cache.
const SOUP_CHUNK: usize = 1 << 14;
/// Longest probe sequence of the chunk table of [`weld_soup`] before it gives up on hashing.
const CHUNK_PROBES: usize = 256;

/// How many times the sort replaced the hash table (tests only).
#[cfg(test)]
pub(crate) static SORT_FALLBACKS: AtomicUsize = AtomicUsize::new(0);

type Vec3 = [f32; 3];

/// What one task of [`generate`] produced for its range of welded positions.
struct TaskOut {
    /// One entry per output vertex of the task: the vertex that supplies uv and colour, and the
    /// normal.
    made: Vec<(u32, Vec3)>,
    /// For every corner of the task, in slot order, the task-local number of its output vertex.
    class: Vec<u32>,
}

/// Fills the normals of `vertices` from the triangles in `indices`.
///
/// Vertices at the same position are welded for the computation. A corner takes the average of
/// the adjacent face normals (weighted by area) that lie within `crease_deg` of its own face;
/// corners with the same result, uv and colour share one output vertex, so a cube comes out with
/// 24 vertices and a sphere keeps one per position. The index buffer keeps its length and the order
/// of its corners (parts stay valid); unused vertices are dropped. Output vertices are ordered by
/// the lowest vertex index of their position.
pub(crate) fn generate(vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>, crease_deg: f32) {
    generate_with(vertices, indices, crease_deg, false);
}

/// [`generate`] for a mesh whose vertices all have different positions (a welded soup): the weld
/// step is skipped.
pub(crate) fn generate_unique(vertices: &mut Vec<Vertex>, indices: &mut Vec<u32>, crease_deg: f32) {
    generate_with(vertices, indices, crease_deg, true);
}

fn generate_with(
    vertices: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    crease_deg: f32,
    unique: bool,
) {
    let tris = indices.len() / 3;
    indices.truncate(tris * 3);
    if tris == 0 {
        vertices.clear();
        return;
    }
    let parallel = tris > PARALLEL_MIN_TRIANGLES;
    let corners = tris * 3;
    let n = vertices.len();
    let rep = (!unique).then(|| weld(vertices, parallel, vertices.len() >= indices.len()));
    let group = |v: u32| rep.as_ref().map_or(v, |rep| rep[v as usize]);
    // Every vertex has its own position: a group is one vertex, with one uv and colour.
    let identity = rep
        .as_ref()
        .is_none_or(|rep| (0..n).into_par_iter().all(|v| rep[v] as usize == v));

    let faces: Vec<Vec3> = par_map(tris, parallel, |t| {
        let pos = |i: u32| vertices[i as usize].position;
        let (a, b, c) = (
            pos(indices[3 * t]),
            pos(indices[3 * t + 1]),
            pos(indices[3 * t + 2]),
        );
        let area = cross(sub(b, a), sub(c, a));
        // A NaN or infinite vertex gives no face normal; it must not poison its neighbours.
        if area.iter().all(|x| x.is_finite()) {
            area
        } else {
            [0.0; 3]
        }
    });

    // The corners of each welded position, side by side: `start[g]..start[g + 1]`.
    let cursor: Vec<AtomicU32> = par_map(n, parallel, |_| AtomicU32::new(0));
    for_each_index(corners, parallel, |c| {
        cursor[group(indices[c]) as usize].fetch_add(1, Relaxed);
    });
    let mut start: Vec<u32> = par_map(n + 1, parallel, |g| {
        if g == 0 {
            0
        } else {
            cursor[g - 1].load(Relaxed)
        }
    });
    inclusive_scan(&mut start, parallel);
    for_each_index(n, parallel, |g| cursor[g].store(start[g], Relaxed));
    let slots: Vec<AtomicU32> = par_map(corners, parallel, |_| AtomicU32::new(0));
    for_each_index(corners, parallel, |c| {
        let g = group(indices[c]) as usize;
        let slot = cursor[g].fetch_add(1, Relaxed);
        slots[slot as usize].store(c as u32, Relaxed);
    });
    drop(cursor);

    let threshold = crease_deg.to_radians().cos() - 1e-5;
    let same_data = |a: u32, b: u32| {
        let (a, b) = (&vertices[a as usize], &vertices[b as usize]);
        a.uv == b.uv && a.color == b.color
    };
    let tasks = n.div_ceil(GROUPS_PER_TASK);
    let mut done: Vec<TaskOut> = par_map(tasks, parallel, |task| {
        let first = task * GROUPS_PER_TASK;
        let last = (first + GROUPS_PER_TASK).min(n);
        let slot0 = start[first] as usize;
        let mut out = TaskOut {
            made: Vec::new(),
            class: Vec::with_capacity(start[last] as usize - slot0),
        };
        let mut corner: Vec<u32> = Vec::new();
        let mut near: Vec<(Vec3, Vec3)> = Vec::new();
        let mut normal: Vec<Vec3> = Vec::new();
        let mut leaders: Vec<usize> = Vec::new();
        for g in first..last {
            let (a, b) = (start[g] as usize, start[g + 1] as usize);
            let k = b - a;
            if k == 0 {
                continue;
            }
            // Corners in index order, whatever order the threads stored them in.
            corner.clear();
            corner.extend(slots[a..b].iter().map(|s| s.load(Relaxed)));
            if k > 1 {
                corner.sort_unstable();
                for (s, &c) in slots[a..b].iter().zip(&corner) {
                    s.store(c, Relaxed);
                }
            }
            normal.clear();
            if k > MAX_CREASE_GROUP {
                // A degenerate fan: every corner averages every face, so the sum is made once.
                let mut sum = [0.0f64; 3];
                for &c in &corner {
                    for (s, a) in sum.iter_mut().zip(faces[c as usize / 3]) {
                        *s += f64::from(a);
                    }
                }
                let n = normalized_f64(sum).unwrap_or([0.0, 0.0, 1.0]);
                normal.resize(k, n);
            } else {
                near.clear();
                near.extend(corner.iter().map(|&c| {
                    let area = faces[c as usize / 3];
                    (area, normalized(area).unwrap_or([0.0; 3]))
                }));
                for &(_, own) in &near {
                    let all = own == [0.0; 3];
                    let mut sum = [0.0f32; 3];
                    for &(area, unit) in &near {
                        if all || dot(own, unit) >= threshold {
                            for (s, a) in sum.iter_mut().zip(area) {
                                *s += a;
                            }
                        }
                    }
                    normal.push(normalized(sum).unwrap_or([0.0, 0.0, 1.0]));
                }
            }
            // Corners with the same normal, uv and colour share a vertex.
            let vertex_of = |i: usize| {
                if identity {
                    g as u32
                } else {
                    indices[corner[i] as usize]
                }
            };
            let class0 = out.made.len() as u32;
            if k <= LINEAR_SEARCH_MAX {
                leaders.clear();
                for i in 0..k {
                    let found = leaders.iter().position(|&e| {
                        normal[e] == normal[i]
                            && (identity || same_data(vertex_of(e), vertex_of(i)))
                    });
                    let class = found.unwrap_or_else(|| {
                        leaders.push(i);
                        out.made.push((vertex_of(i), normal[i]));
                        leaders.len() - 1
                    });
                    out.class.push(class0 + class as u32);
                }
            } else {
                let mut seen: HashMap<Key, u32> = HashMap::with_capacity(k.min(4096));
                for i in 0..k {
                    let key = Key::of(&vertices[vertex_of(i) as usize], normal[i]);
                    let class = *seen.entry(key).or_insert_with(|| {
                        out.made.push((vertex_of(i), normal[i]));
                        out.made.len() as u32 - 1
                    });
                    out.class.push(class);
                }
            }
        }
        out
    });

    drop(faces);
    // Output vertices follow the order of their group; every task numbers its own from zero.
    let mut first_of = Vec::with_capacity(tasks + 1);
    let mut total = 0usize;
    for d in &done {
        first_of.push(total);
        total += d.made.len();
    }
    first_of.push(total);
    let out = par_map(total, parallel, |o| {
        let t = first_of.partition_point(|&x| x <= o) - 1;
        let (source, normal) = done[t].made[o - first_of[t]];
        Vertex {
            normal,
            ..vertices[source as usize]
        }
    });
    for d in &mut done {
        d.made = Vec::new();
    }
    let new_indices = par_map(corners, parallel, |c| {
        let g = group(indices[c]) as usize;
        let (a, b) = (start[g] as usize, start[g + 1] as usize);
        let place = slots[a..b].partition_point(|s| (s.load(Relaxed) as usize) < c);
        let task = g / GROUPS_PER_TASK;
        let first = start[task * GROUPS_PER_TASK] as usize;
        done[task].class[a - first + place] + first_of[task] as u32
    });
    *indices = new_indices;
    *vertices = out;
}

/// Triangle soup (three positions per triangle, in order) to an indexed mesh: one vertex per
/// distinct position, numbered in order of first appearance, and the index buffer that rebuilds
/// the soup. `position(i)` is corner `i`.
///
/// The corners are deduplicated in small chunks that fit the cache; only what is left of every
/// chunk meets the others in one shared table, so the work in the big table is a fraction of
/// the corners.
pub(crate) fn weld_soup<F>(count: usize, position: F) -> (Vec<Vertex>, Vec<u32>)
where
    F: Fn(usize) -> Vec3 + Sync + Send,
{
    let parallel = count > PARALLEL_MIN_TRIANGLES;
    let mut indices = vec![0u32; count];
    let dedupe = |chunk: usize, ids: &mut [u32]| -> Vec<Vec3> {
        let first = chunk * SOUP_CHUNK;
        let size = (ids.len() * 2).next_power_of_two().max(16);
        let mask = size - 1;
        let mut table = vec![0u32; size];
        let mut found: Vec<Vec3> = Vec::with_capacity(ids.len() / 4);
        for (i, id) in ids.iter_mut().enumerate() {
            let p = position(first + i);
            let key = position_key(p);
            let mut slot = position_hash(key) as usize & mask;
            let mut probes = 0;
            loop {
                let e = table[slot] as usize;
                if e == 0 {
                    found.push(p);
                    table[slot] = found.len() as u32;
                    *id = found.len() as u32 - 1;
                    break;
                }
                if position_key(found[e - 1]) == key {
                    *id = e as u32 - 1;
                    break;
                }
                probes += 1;
                if probes > CHUNK_PROBES {
                    // Keys crafted to share a slot: take the sort, whose cost cannot be steered.
                    return dedupe_sorted(ids, |i| position(first + i));
                }
                slot = (slot + 1) & mask;
            }
        }
        found
    };
    let chunks: Vec<Vec<Vec3>> = if parallel {
        indices
            .par_chunks_mut(SOUP_CHUNK)
            .enumerate()
            .map(|(k, ids)| dedupe(k, ids))
            .collect()
    } else {
        indices
            .chunks_mut(SOUP_CHUNK)
            .enumerate()
            .map(|(k, ids)| dedupe(k, ids))
            .collect()
    };
    let mut chunk_first = Vec::with_capacity(chunks.len());
    let mut total = 0usize;
    for c in &chunks {
        chunk_first.push(total);
        total += c.len();
    }
    let entries: Vec<Vec3> = chunks.concat();
    drop(chunks);

    let rep = weld_by(total, parallel, total + total / 2, &|e| {
        position_key(entries[e])
    });
    let mut number: Vec<u32> = par_map(total, parallel, |e| u32::from(rep[e] as usize == e));
    inclusive_scan(&mut number, parallel);
    let new_id: Vec<u32> = par_map(total, parallel, |e| number[rep[e] as usize] - 1);
    let vertices: Vec<Vertex> = (0..total)
        .into_par_iter()
        .filter(|&e| rep[e] as usize == e)
        .map(|e| Vertex {
            position: entries[e],
            ..Vertex::default()
        })
        .collect();
    let remap = |chunk: usize, ids: &mut [u32]| {
        let base = chunk_first[chunk];
        for id in ids {
            *id = new_id[base + *id as usize];
        }
    };
    if parallel {
        indices
            .par_chunks_mut(SOUP_CHUNK)
            .enumerate()
            .for_each(|(k, ids)| remap(k, ids));
    } else {
        indices
            .chunks_mut(SOUP_CHUNK)
            .enumerate()
            .for_each(|(k, ids)| remap(k, ids));
    }
    (vertices, indices)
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

/// The vector scaled to length 1; `None` for a zero or non-finite one. It is scaled by its largest
/// component first, so lengths that would overflow or underflow when squared still work.
fn normalized(v: Vec3) -> Option<Vec3> {
    if !v.iter().all(|x| x.is_finite()) {
        return None;
    }
    let m = v[0].abs().max(v[1].abs()).max(v[2].abs());
    if m <= 1e-37 {
        return None;
    }
    let s = [v[0] / m, v[1] / m, v[2] / m];
    let len = dot(s, s).sqrt();
    Some([s[0] / len, s[1] / len, s[2] / len])
}

/// [`normalized`] for a sum accumulated in `f64`.
fn normalized_f64(v: [f64; 3]) -> Option<Vec3> {
    if !v.iter().all(|x| x.is_finite()) {
        return None;
    }
    let m = v[0].abs().max(v[1].abs()).max(v[2].abs());
    if m <= 1e-37 {
        return None;
    }
    let s = [v[0] / m, v[1] / m, v[2] / m];
    let len = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
    Some([
        (s[0] / len) as f32,
        (s[1] / len) as f32,
        (s[2] / len) as f32,
    ])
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

/// The hash of a key of `N` words (the position hash for three).
fn key_hash<const N: usize>(key: [u32; N]) -> u64 {
    if N == 3 {
        return position_hash([key[0], key[1], key[2]]);
    }
    let mut h = 0x9E37_79B9_7F4A_7C15u64;
    for &k in &key {
        h = (h.rotate_left(29) ^ u64::from(k)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    }
    h ^ (h >> 31)
}

/// For each of `n` items, the lowest index of an item with the same key of `N` words: the weld of
/// a loader that knows which attribute values each corner uses (equal indices, equal vertex).
pub(crate) fn weld_keys<const N: usize, K>(n: usize, key_of: K) -> Vec<u32>
where
    K: Fn(usize) -> [u32; N] + Sync,
{
    let parallel = n > PARALLEL_MIN_TRIANGLES * 3;
    // A mesh from a modelling program shares most of its corners with a neighbour.
    weld_by(n, parallel, n / 2, &key_of)
}

/// True when positions repeat among the first vertices (a soup shares every position between
/// several triangles that sit next to each other).
fn repeats_early(vertices: &[Vertex]) -> bool {
    const SAMPLE: usize = 4096;
    let sample = &vertices[..vertices.len().min(SAMPLE)];
    let mut table = vec![[u32::MAX; 3]; 2 * SAMPLE];
    let mut distinct = 0usize;
    for v in sample {
        let key = position_key(v.position);
        let mut slot = position_hash(key) as usize & (table.len() - 1);
        while table[slot] != [u32::MAX; 3] && table[slot] != key {
            slot = (slot + 1) & (table.len() - 1);
        }
        if table[slot] != key {
            table[slot] = key;
            distinct += 1;
        }
    }
    distinct * 4 <= sample.len() * 3
}

/// For every vertex, the lowest index of a vertex at the same position.
///
/// `soup` says the mesh has about one vertex per triangle corner (most positions repeat), which
/// allows a small table.
fn weld(vertices: &[Vertex], parallel: bool, soup: bool) -> Vec<u32> {
    let n = vertices.len();
    // A mesh whose first vertices are all different is no soup, whatever its vertex count says: a
    // small table would only fail and be thrown away.
    let slots = if soup && repeats_early(vertices) {
        n / 2
    } else {
        n * 2
    };
    weld_by(n, parallel, slots, &|v| position_key(vertices[v].position))
}

/// For each of `n` items, the lowest index of an item with the same `key_of`.
///
/// A shared open-addressing table: every item claims a slot or lowers the item stored in the slot
/// of its key, then looks its key up again, so the answer does not depend on the order the threads
/// ran in. `slots` is the size to start with; a table that proves too small is replaced by one
/// four times bigger, up to twice the item count. Past that (keys that crowd into the same slots on
/// purpose) the items are sorted instead, which costs the same for any input and gives the same
/// answer.
fn weld_by<const N: usize, K>(n: usize, parallel: bool, slots: usize, key_of: &K) -> Vec<u32>
where
    K: Fn(usize) -> [u32; N] + Sync,
{
    let cap = n.saturating_mul(2).next_power_of_two().max(16);
    let mut size = slots.next_power_of_two().max(16);
    while size <= cap {
        if let Some(rep) = weld_with(n, parallel, size, key_of) {
            return rep;
        }
        size *= 4;
    }
    weld_sorted(n, parallel, key_of)
}

/// [`weld_by`] by sorting the items by key and index: the first of every run of equal keys is the
/// lowest index.
fn weld_sorted<const N: usize, K>(n: usize, parallel: bool, key_of: &K) -> Vec<u32>
where
    K: Fn(usize) -> [u32; N] + Sync,
{
    #[cfg(test)]
    SORT_FALLBACKS.fetch_add(1, Relaxed);
    let mut order: Vec<([u32; N], u32)> = par_map(n, parallel, |i| (key_of(i), i as u32));
    if parallel {
        order.par_sort_unstable();
    } else {
        order.sort_unstable();
    }
    let mut rep = vec![0u32; n];
    let mut leader = 0u32;
    for (j, &(key, i)) in order.iter().enumerate() {
        if j == 0 || order[j - 1].0 != key {
            leader = i;
        }
        rep[i as usize] = leader;
    }
    rep
}

/// [`weld_sorted`] for the corners of one chunk of a soup: the ids (numbered in order of first
/// appearance) are written to `ids` and the distinct positions returned.
fn dedupe_sorted<P>(ids: &mut [u32], position: P) -> Vec<Vec3>
where
    P: Fn(usize) -> Vec3,
{
    let points: Vec<Vec3> = (0..ids.len()).map(&position).collect();
    let rep = weld_sorted(points.len(), false, &|i| position_key(points[i]));
    let mut found: Vec<Vec3> = Vec::new();
    for i in 0..ids.len() {
        // The lowest index of a position is never above its own, so it is numbered already.
        ids[i] = if rep[i] as usize == i {
            found.push(points[i]);
            found.len() as u32 - 1
        } else {
            ids[rep[i] as usize]
        };
    }
    found
}

/// Longest run of occupied slots tolerated before the table counts as too small.
const MAX_PROBES: usize = 64;

/// One attempt of [`weld_by`] with a table of `size` slots (a power of two); `None` when it was
/// too small. An entry holds the high half of the hash (to skip other keys without reading them)
/// and the item number plus one.
fn weld_with<const N: usize, K>(
    n: usize,
    parallel: bool,
    size: usize,
    key_of: &K,
) -> Option<Vec<u32>>
where
    K: Fn(usize) -> [u32; N] + Sync,
{
    let mask = size - 1;
    let limit = MAX_PROBES.min(size);
    let table: Vec<AtomicU64> = par_map(size, parallel, |_| AtomicU64::new(0));
    let full = AtomicBool::new(false);
    let entry = |v: usize, h: u64| (h & !0xFFFF_FFFF) | (v as u64 + 1);
    let tag = |h: u64| h >> 32;
    let vertex_of = |e: u64| (e & 0xFFFF_FFFF) as usize - 1;

    for_each_index(n, parallel, |v| {
        let key = key_of(v);
        let h = key_hash(key);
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
        let h = key_hash(key);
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
