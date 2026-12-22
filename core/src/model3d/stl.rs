//! STL: binary and ASCII. Facet normals in the file are ignored (writers get them wrong); the
//! normals are generated from the triangles. STL is Z-up.

use super::error::ModelError;
use super::format::ModelFormat;
use super::mesh::MeshBuild;
use super::normals;
use super::scan::{Tokens, line_of, parse_f32};
use super::scene::{Scene, UpAxis, Vertex};

const HEADER_BYTES: usize = 80;
const COUNT_END: usize = 84;
const TRIANGLE_BYTES: usize = 50;

/// True when the size of the file is exactly that of a binary STL with the triangle count it states.
pub(super) fn is_exact_binary(bytes: &[u8]) -> bool {
    binary_triangle_count(bytes).is_some_and(|n| bytes.len() as u64 == COUNT_END as u64 + 50 * n)
}

fn binary_triangle_count(bytes: &[u8]) -> Option<u64> {
    let count: [u8; 4] = bytes.get(HEADER_BYTES..COUNT_END)?.try_into().ok()?;
    Some(u64::from(u32::from_le_bytes(count)))
}

/// Binary unless the text starts with `solid`; a binary file may carry padding after its triangles.
/// A `solid` file with no `facet` near its start whose triangle count fits in its size (header
/// text in a binary file, plus trailing bytes) is binary too.
fn is_binary(bytes: &[u8]) -> bool {
    if is_exact_binary(bytes) {
        return true;
    }
    if bytes.len() < COUNT_END {
        return false;
    }
    if !bytes.trim_ascii_start().starts_with(b"solid") {
        return true;
    }
    let fits = binary_triangle_count(bytes)
        .is_some_and(|n| COUNT_END as u64 + 50 * n <= bytes.len() as u64);
    fits && !has_facet_keyword(&bytes[..bytes.len().min(FACET_SEARCH_BYTES)])
}

/// How far into a file the word `facet` is looked for: an ASCII STL has one right after its name.
const FACET_SEARCH_BYTES: usize = 4096;

fn has_facet_keyword(bytes: &[u8]) -> bool {
    bytes.windows(5).any(|w| w.eq_ignore_ascii_case(b"facet"))
}

pub(super) fn load(bytes: &[u8]) -> Result<Scene, ModelError> {
    let (vertices, indices) = if is_binary(bytes) {
        binary_mesh(bytes)?
    } else {
        let corners = ascii_vertices(bytes)?;
        normals::weld_soup(corners.len(), |i| corners[i].position)
    };
    let mut build = MeshBuild::new(ModelFormat::Stl, UpAxis::Z);
    build.vertices = vertices;
    build.indices = indices;
    build.unique_positions = true;
    build.finish()
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The triangles of the file with equal positions welded; the skipped normal (12 bytes) leads
/// each 50-byte record.
fn binary_mesh(bytes: &[u8]) -> Result<(Vec<Vertex>, Vec<u32>), ModelError> {
    let count = binary_triangle_count(bytes).unwrap_or(0) as usize;
    let end = count
        .checked_mul(TRIANGLE_BYTES)
        .and_then(|n| n.checked_add(COUNT_END))
        .filter(|&end| end <= bytes.len())
        .ok_or_else(|| {
            ModelError::Malformed(format!(
                "binary STL states {count} triangles but the file is {} bytes",
                bytes.len()
            ))
        })?;
    let records = &bytes[COUNT_END..end];
    Ok(normals::weld_soup(count * 3, |i| {
        let record = &records[i / 3 * TRIANGLE_BYTES..];
        let at = 12 + 12 * (i % 3);
        [
            f32_at(record, at),
            f32_at(record, at + 4),
            f32_at(record, at + 8),
        ]
    }))
}

/// Every `vertex x y z` in the file, whatever else is around it; several solids are joined.
fn ascii_vertices(bytes: &[u8]) -> Result<Vec<Vertex>, ModelError> {
    let mut vertices = Vec::with_capacity(bytes.len() / 84);
    let mut tokens = Tokens::new(bytes);
    while let Some(token) = tokens.next() {
        if !token.eq_ignore_ascii_case(b"vertex") {
            continue;
        }
        let mut position = [0.0f32; 3];
        for c in &mut position {
            let at = tokens.position();
            *c = tokens.next().and_then(parse_f32).ok_or_else(|| {
                ModelError::Malformed(format!(
                    "bad vertex coordinate on line {}",
                    line_of(bytes, at)
                ))
            })?;
        }
        vertices.push(Vertex {
            position,
            ..Vertex::default()
        });
    }
    if vertices.len() % 3 != 0 {
        return Err(ModelError::Malformed(format!(
            "{} vertices do not make whole triangles",
            vertices.len()
        )));
    }
    Ok(vertices)
}

#[cfg(test)]
mod tests;
