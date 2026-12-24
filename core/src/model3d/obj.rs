//! Wavefront OBJ with MTL materials.
//!
//! The file is cut into chunks at line boundaries; each chunk is parsed to arrays of its own
//! (in parallel above [`PARALLEL_MIN_BYTES`]), then the chunks are merged in file order, so the
//! result never depends on the number of chunks. Relative (negative) indices are resolved while
//! parsing against the chunk's own counts and fixed up with the prefix counts of the chunks before.
//!
//! - Positions without texture coordinates or normals become the vertices directly; otherwise
//!   each distinct `(v, vt, vn)` triple is one vertex.
//! - Normals come from the file only when every face corner has one; if even one corner lacks it
//!   they are all generated (crease angle), and `vn` is ignored so welding is not blocked.
//! - `usemtl` starts a new part; adjacent runs of one material are one part.
//! - `l` elements are skipped and counted in a [`Warning::Skipped`]. A file with no faces is a cloud of
//!   its vertices (with the `vn` of each one when there is one per vertex); in a file with faces the
//!   vertices that `p` elements name are points.

mod mtl;
mod parse;

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::path::Path;

use rayon::prelude::*;

use super::Point;
use super::error::ModelError;
use super::format::ModelFormat;
use super::mesh::{MeshBuild, PARALLEL_MIN_TRIANGLES, par_map};
use super::points::{MAX_POINTS, PointsBuild};
use super::scan::line_of;
use super::scene::{Part, Scene, UpAxis, Vertex, Warning};
use mtl::Libraries;
use parse::{Chunk, REL_BASE, WHITE, parse_chunk};

/// Files smaller than this are parsed on one thread.
const PARALLEL_MIN_BYTES: usize = 4 << 20;
/// Chunks are never smaller than this (outside tests).
const MIN_CHUNK_BYTES: usize = 512 << 10;
const NONE: u32 = u32::MAX;

pub(super) fn load(bytes: &[u8], base_dir: Option<&Path>) -> Result<Scene, ModelError> {
    let threads = rayon::current_num_threads().max(1);
    let chunk_bytes = (bytes.len() / (threads * 4)).max(MIN_CHUNK_BYTES);
    load_chunked(bytes, base_dir, PARALLEL_MIN_BYTES, chunk_bytes)
}

/// A hasher for small integer keys: one multiply per word.
#[derive(Default)]
struct FxHasher(u64);

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }
    fn write_u32(&mut self, x: u32) {
        self.write_u64(u64::from(x));
    }
    fn write_u64(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    fn write_usize(&mut self, x: usize) {
        self.write_u64(x as u64);
    }
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

/// Line-aligned `(start, end)` ranges of about `chunk_bytes`; one range below `min_parallel`.
/// A newline that continues the line (a backslash before it) is never a boundary.
fn plan(data: &[u8], min_parallel: usize, chunk_bytes: usize) -> Vec<(usize, usize)> {
    if data.len() < min_parallel || data.len() <= chunk_bytes {
        return vec![(0, data.len())];
    }
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < data.len() {
        let mut end = (start + chunk_bytes.max(1)).min(data.len());
        while end < data.len() {
            let Some(r) = data[end..].iter().position(|&b| b == b'\n') else {
                end = data.len();
                break;
            };
            end += r + 1;
            let mut k = end - 1;
            while k > start && matches!(data[k - 1], b'\r' | b' ' | b'\t') {
                k -= 1;
            }
            if !(k > start && data[k - 1] == b'\\') {
                break;
            }
        }
        ranges.push((start, end));
        start = end;
    }
    ranges
}

fn load_chunked(
    bytes: &[u8],
    base_dir: Option<&Path>,
    min_parallel: usize,
    chunk_bytes: usize,
) -> Result<Scene, ModelError> {
    let data = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let ranges = plan(data, min_parallel, chunk_bytes);
    let results: Vec<_> = if ranges.len() == 1 {
        vec![parse_chunk(data)]
    } else {
        ranges
            .par_iter()
            .map(|&(a, b)| parse_chunk(&data[a..b]))
            .collect()
    };
    let mut chunks = Vec::with_capacity(results.len());
    for (result, &(start, _)) in results.into_iter().zip(&ranges) {
        match result {
            Ok(c) => chunks.push(c),
            Err((offset, what)) => {
                return Err(ModelError::Malformed(format!(
                    "{what} at line {}",
                    line_of(data, start + offset)
                )));
            }
        }
    }
    build(chunks, base_dir)
}

/// Where each chunk's vertices, texture coordinates and normals start in the merged arrays.
struct Prefix {
    v: i64,
    t: i64,
    n: i64,
}

/// Global 0-based index of a stored corner index; `None` when it points outside `0..total`.
fn resolve(s: i32, prefix: i64, total: usize) -> Option<u32> {
    let g = if s > 0 {
        i64::from(s) - 1
    } else {
        prefix + i64::from(s) + REL_BASE
    };
    (g >= 0 && (g as usize) < total).then_some(g as u32)
}

const OUT_OF_RANGE: &str =
    "a face points to a vertex, texture coordinate or normal that does not exist";

fn build(chunks: Vec<Chunk>, base_dir: Option<&Path>) -> Result<Scene, ModelError> {
    let total_v: usize = chunks.iter().map(|c| c.pos.len()).sum();
    let total_t: usize = chunks.iter().map(|c| c.uvs.len()).sum();
    let total_n: usize = chunks.iter().map(|c| c.normals.len()).sum();
    let total_corners: usize = chunks.iter().map(|c| c.corners.len()).sum();
    let with_normal: usize = chunks.iter().map(|c| c.corners_with_normal).sum();
    // File normals are used only when every corner has one.
    let use_normals = total_corners > 0 && with_normal == total_corners;
    let use_uvs = total_t > 0;

    let mut prefixes = Vec::with_capacity(chunks.len());
    let (mut pv, mut pt, mut pn) = (0i64, 0i64, 0i64);
    for c in &chunks {
        prefixes.push(Prefix {
            v: pv,
            t: pt,
            n: pn,
        });
        pv += c.pos.len() as i64;
        pt += c.uvs.len() as i64;
        pn += c.normals.len() as i64;
    }

    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(total_v);
    let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(total_t);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(total_n);
    let any_color = chunks.iter().any(|c| !c.colors.is_empty());
    let mut colors: Vec<[u8; 4]> = Vec::with_capacity(if any_color { total_v } else { 0 });
    for c in &chunks {
        positions.extend_from_slice(&c.pos);
        uvs.extend_from_slice(&c.uvs);
        normals.extend_from_slice(&c.normals);
        if any_color {
            colors.extend_from_slice(&c.colors);
            colors.resize(positions.len(), WHITE);
        }
    }

    let mut mesh = MeshBuild::new(ModelFormat::Obj, UpAxis::Y);
    mesh.vertex_colors = any_color;
    let parallel = total_corners / 3 >= PARALLEL_MIN_TRIANGLES;
    let ids = point_ids(&chunks, &prefixes, total_v, total_corners)?;
    if !ids.is_empty() {
        // The normals of a cloud come one per vertex; in a file with faces they belong to corners.
        let per_vertex_normals = total_corners == 0 && total_n == total_v;
        mesh.points = PointsBuild {
            points: ids
                .par_iter()
                .map(|&g| {
                    let g = g as usize;
                    let normal = per_vertex_normals.then(|| normals[g]);
                    Point::new(
                        positions[g],
                        if any_color { colors[g] } else { WHITE },
                        normal,
                    )
                })
                .collect(),
            colors: any_color,
        };
    }
    if total_corners == 0 {
        return finish_with_warnings(mesh, &chunks);
    }

    // Resolve every corner to global indices.
    let mut corner_slices: Vec<(&Chunk, &Prefix, usize)> = Vec::new();
    let mut offset = 0;
    for (c, p) in chunks.iter().zip(&prefixes) {
        corner_slices.push((c, p, offset));
        offset += c.corners.len();
    }
    if !use_uvs && !use_normals {
        // Fast path: positions are the vertices.
        let mut indices = vec![0u32; total_corners];
        let mut jobs = Vec::new();
        let mut rest = indices.as_mut_slice();
        for &(c, p, _) in &corner_slices {
            let (a, b) = rest.split_at_mut(c.corners.len());
            jobs.push((c, p, a));
            rest = b;
        }
        jobs.into_par_iter()
            .map(|(c, p, out)| {
                for (o, corner) in out.iter_mut().zip(&c.corners) {
                    *o = resolve(corner[0], p.v, total_v).ok_or(OUT_OF_RANGE)?;
                }
                Ok(())
            })
            .collect::<Result<(), &str>>()
            .map_err(|m| ModelError::Malformed(m.into()))?;
        mesh.vertices = par_map(total_v, parallel, |i| Vertex {
            position: positions[i],
            color: if any_color { colors[i] } else { WHITE },
            ..Vertex::default()
        });
        mesh.indices = indices;
    } else {
        let mut keys = vec![[0u32; 3]; total_corners];
        let mut jobs = Vec::new();
        let mut rest = keys.as_mut_slice();
        for &(c, p, _) in &corner_slices {
            let (a, b) = rest.split_at_mut(c.corners.len());
            jobs.push((c, p, a));
            rest = b;
        }
        jobs.into_par_iter()
            .map(|(c, p, out)| {
                for (o, corner) in out.iter_mut().zip(&c.corners) {
                    let v = resolve(corner[0], p.v, total_v).ok_or(OUT_OF_RANGE)?;
                    let t = if use_uvs && corner[1] != 0 {
                        resolve(corner[1], p.t, total_t).ok_or(OUT_OF_RANGE)?
                    } else {
                        NONE
                    };
                    let n = if use_normals {
                        resolve(corner[2], p.n, total_n).ok_or(OUT_OF_RANGE)?
                    } else {
                        NONE
                    };
                    *o = [v, t, n];
                }
                Ok(())
            })
            .collect::<Result<(), &str>>()
            .map_err(|m| ModelError::Malformed(m.into()))?;

        let mut map: FxMap<[u32; 3], u32> = FxMap::default();
        map.reserve(total_v.max(total_corners / 4));
        let mut vertices: Vec<Vertex> = Vec::with_capacity(total_v.max(total_corners / 4));
        let mut indices = Vec::with_capacity(total_corners);
        for key in &keys {
            let id = *map.entry(*key).or_insert_with(|| {
                let [v, t, n] = *key;
                let mut vertex = Vertex {
                    position: positions[v as usize],
                    ..Vertex::default()
                };
                if any_color {
                    vertex.color = colors[v as usize];
                }
                if t != NONE {
                    vertex.uv = uvs[t as usize];
                }
                if n != NONE {
                    let [x, y, z] = normals[n as usize];
                    let len = (x * x + y * y + z * z).sqrt();
                    vertex.normal = if len > 1e-20 {
                        [x / len, y / len, z / len]
                    } else {
                        [x, y, z]
                    };
                }
                vertices.push(vertex);
                (vertices.len() - 1) as u32
            });
            indices.push(id);
        }
        mesh.vertices = vertices;
        mesh.indices = indices;
        mesh.has_normals = use_normals;
    }

    // Materials and parts.
    let libraries: Vec<Vec<u8>> = chunks
        .iter()
        .flat_map(|c| c.libraries.iter().cloned())
        .collect();
    let lib = if libraries.is_empty() {
        Libraries::default()
    } else {
        Libraries::load(&libraries, base_dir.unwrap_or(Path::new("")))
    };
    let mut events: Vec<(usize, &[u8])> = Vec::new();
    for &(c, _, offset) in &corner_slices {
        for (at, name) in &c.materials {
            events.push((offset + at, name));
        }
    }
    let lookup = |name: &[u8]| {
        lib.by_name
            .get(String::from_utf8_lossy(name).as_ref())
            .copied()
    };
    let mut parts: Vec<Part> = Vec::new();
    let mut push = |first: usize, end: usize, material: Option<u32>| {
        if end > first {
            if let Some(last) = parts.last_mut()
                && last.material == material
            {
                last.index_count += (end - first) as u32;
                return;
            }
            parts.push(Part {
                first_index: first as u32,
                index_count: (end - first) as u32,
                material,
            });
        }
    };
    let mut at = 0;
    let mut material = None;
    for &(offset, name) in &events {
        push(at, offset, material);
        at = offset;
        material = lookup(name);
    }
    push(at, total_corners, material);
    // One part with no material is what an empty list means.
    if parts.len() == 1 && parts[0].material.is_none() {
        parts.clear();
    }
    mesh.parts = parts;
    mesh.materials = lib.materials;
    mesh.textures = lib.textures;
    mesh.warnings = lib.warnings;

    finish_with_warnings(mesh, &chunks)
}

/// The vertices that are points: all of them in a file with no faces, else the ones `p` names.
fn point_ids(
    chunks: &[Chunk],
    prefixes: &[Prefix],
    total_v: usize,
    total_corners: usize,
) -> Result<Vec<u32>, ModelError> {
    let too_many = || ModelError::Malformed(format!("more than {MAX_POINTS} points"));
    if total_corners == 0 {
        if total_v > MAX_POINTS {
            return Err(too_many());
        }
        return Ok((0..total_v as u32).collect());
    }
    let named: usize = chunks.iter().map(|c| c.point_refs.len()).sum();
    if named > MAX_POINTS {
        return Err(too_many());
    }
    let mut ids = Vec::with_capacity(named);
    for (c, p) in chunks.iter().zip(prefixes) {
        for &s in &c.point_refs {
            ids.push(
                resolve(s, p.v, total_v)
                    .ok_or_else(|| ModelError::Malformed(OUT_OF_RANGE.into()))?,
            );
        }
    }
    Ok(ids)
}

fn finish_with_warnings(mut mesh: MeshBuild, chunks: &[Chunk]) -> Result<Scene, ModelError> {
    let skipped: usize = chunks.iter().map(|c| c.skipped).sum();
    if skipped > 0 {
        mesh.warnings.push(Warning::Skipped {
            what: "lines".into(),
            count: skipped,
        });
    }
    let degenerate: usize = chunks.iter().map(|c| c.degenerate).sum();
    if degenerate > 0 {
        mesh.warnings.push(Warning::Skipped {
            what: "faces with fewer than three vertices".into(),
            count: degenerate,
        });
    }
    mesh.finish()
}

#[cfg(test)]
mod tests;
