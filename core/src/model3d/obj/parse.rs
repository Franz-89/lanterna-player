//! The byte-level parser of one chunk of an OBJ file: whole lines, no allocation per line.

use crate::model3d::scan::{Cursor, is_space};

/// A corner index as stored by [`Chunk`]: 0 absent, positive the 1-based index as written,
/// negative `L - REL_BASE` where `L` is a 0-based index relative to the start of the chunk
/// (it may be negative: a relative index can reach back into earlier chunks).
pub(super) const REL_BASE: i64 = 1 << 30;

pub(super) const WHITE: [u8; 4] = [255; 4];

/// Why a chunk could not be parsed: the byte offset of the line (from the start of the chunk) and
/// what was wrong.
pub(super) type ParseError = (usize, &'static str);

/// Everything one chunk of lines holds, in file order.
#[derive(Default)]
pub(super) struct Chunk {
    pub pos: Vec<[f32; 3]>,
    /// Colours of the first `colors.len()` vertices of the chunk; the others are white.
    pub colors: Vec<[u8; 4]>,
    pub uvs: Vec<[f32; 2]>,
    pub normals: Vec<[f32; 3]>,
    /// Triangle corners as `[v, vt, vn]`, three per triangle.
    pub corners: Vec<[i32; 3]>,
    pub corners_with_normal: usize,
    /// `(corner offset in the chunk, material name)` for each `usemtl` that changes the material.
    pub materials: Vec<(usize, Vec<u8>)>,
    pub libraries: Vec<Vec<u8>>,
    /// Vertices named by `p` elements, in the encoding of [`Chunk::corners`].
    pub point_refs: Vec<i32>,
    /// `l` elements.
    pub skipped: usize,
    /// Faces with fewer than three vertices.
    pub degenerate: usize,
}

/// Offset just past the line that starts at `pos`, and the line itself (without the newline).
fn line_at(data: &[u8], pos: usize) -> (usize, &[u8]) {
    let rel = data[pos..].iter().position(|&b| b == b'\n');
    match rel {
        Some(r) => (pos + r + 1, &data[pos..pos + r]),
        None => (data.len(), &data[pos..]),
    }
}

/// True when the line ends with a backslash (before optional whitespace).
fn continues(line: &[u8]) -> bool {
    let mut end = line.len();
    while end > 0 && is_space(line[end - 1]) {
        end -= 1;
    }
    end > 0 && line[end - 1] == b'\\'
}

/// Parses a chunk that starts and ends on a line boundary (never inside a continued line).
pub(super) fn parse_chunk(data: &[u8]) -> Result<Chunk, ParseError> {
    let mut c = Chunk::default();
    c.pos.reserve(data.len() / 40);
    c.corners.reserve(data.len() / 12);
    let mut face: Vec<[i32; 3]> = Vec::with_capacity(16);
    let mut joined: Vec<u8> = Vec::new();
    let mut current_material: Vec<u8> = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        let line_start = pos;
        let (next, mut line) = line_at(data, pos);
        pos = next;
        if continues(line) {
            joined.clear();
            loop {
                let mut end = line.len();
                while end > 0 && is_space(line[end - 1]) {
                    end -= 1;
                }
                joined.extend_from_slice(&line[..end - 1]);
                joined.push(b' ');
                if pos >= data.len() {
                    break;
                }
                let (n, l) = line_at(data, pos);
                pos = n;
                line = l;
                if !continues(line) {
                    joined.extend_from_slice(line);
                    break;
                }
            }
            line = &joined;
            // `line` borrows `joined` only for this iteration.
            parse_line(line, line_start, &mut c, &mut face, &mut current_material)?;
            continue;
        }
        parse_line(line, line_start, &mut c, &mut face, &mut current_material)?;
    }
    Ok(c)
}

fn encode(idx: i32, local_count: usize) -> Option<i32> {
    match idx {
        0 => None,
        i if i > 0 => Some(i),
        i => {
            let l = local_count as i64 + i64::from(i);
            let s = l - REL_BASE;
            (s < 0 && s >= i64::from(i32::MIN)).then_some(s as i32)
        }
    }
}

fn parse_line(
    line: &[u8],
    line_start: usize,
    c: &mut Chunk,
    face: &mut Vec<[i32; 3]>,
    current_material: &mut Vec<u8>,
) -> Result<(), ParseError> {
    let mut cur = Cursor::new(line);
    cur.skip_ws();
    let Some(first) = cur.peek() else {
        return Ok(());
    };
    let second = cur.byte_at(1);
    let sep = |b: Option<u8>| matches!(b, Some(b' ' | b'\t' | b'\r'));
    match first {
        b'v' if sep(second) => {
            cur.advance(1);
            let x = cur.float().ok_or((line_start, "bad vertex position"))?;
            let y = cur.float().ok_or((line_start, "bad vertex position"))?;
            let z = cur.float().ok_or((line_start, "bad vertex position"))?;
            c.pos.push([x, y, z]);
            // Optional `w`, or the colour of the unofficial `v x y z r g b`.
            if let Some(r) = cur.float()
                && let (Some(g), Some(b)) = (cur.float(), cur.float())
            {
                let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                let k = c.pos.len() - 1;
                c.colors.resize(k, WHITE);
                c.colors.push([q(r), q(g), q(b), 255]);
            }
        }
        b'v' if second == Some(b't') && sep(cur.byte_at(2)) => {
            cur.advance(2);
            let u = cur.float().ok_or((line_start, "bad texture coordinate"))?;
            let v = cur.float().ok_or((line_start, "bad texture coordinate"))?;
            // OBJ puts the origin at the bottom left, the scene at the top left.
            c.uvs.push([u, 1.0 - v]);
        }
        b'v' if second == Some(b'n') && sep(cur.byte_at(2)) => {
            cur.advance(2);
            let x = cur.float().ok_or((line_start, "bad normal"))?;
            let y = cur.float().ok_or((line_start, "bad normal"))?;
            let z = cur.float().ok_or((line_start, "bad normal"))?;
            c.normals.push([x, y, z]);
        }
        b'f' if sep(second) => {
            cur.advance(1);
            face.clear();
            while !cur.at_end() {
                let bad = (line_start, "bad face index");
                let v = cur.int_here().ok_or(bad)?;
                let v = encode(v, c.pos.len()).ok_or(bad)?;
                let (mut t, mut n) = (0, 0);
                if cur.eat(b'/') {
                    if cur.peek() != Some(b'/') {
                        let i = cur.int_here().ok_or(bad)?;
                        t = encode(i, c.uvs.len()).ok_or(bad)?;
                    }
                    if cur.eat(b'/') {
                        let i = cur.int_here().ok_or(bad)?;
                        n = encode(i, c.normals.len()).ok_or(bad)?;
                    }
                }
                if !cur.at_boundary() {
                    return Err(bad);
                }
                face.push([v, t, n]);
            }
            if face.len() < 3 {
                c.degenerate += 1;
            } else {
                for i in 1..face.len() - 1 {
                    for corner in [face[0], face[i], face[i + 1]] {
                        c.corners_with_normal += usize::from(corner[2] != 0);
                        c.corners.push(corner);
                    }
                }
            }
        }
        b'u' if cur.remaining().starts_with(b"usemtl") && sep(cur.byte_at(6)) => {
            cur.advance(6);
            let name = cur.rest();
            if c.materials.is_empty() || name != current_material.as_slice() {
                current_material.clear();
                current_material.extend_from_slice(name);
                c.materials.push((c.corners.len(), name.to_vec()));
            }
        }
        b'm' if cur.remaining().starts_with(b"mtllib") && sep(cur.byte_at(6)) => {
            cur.advance(6);
            c.libraries.push(cur.rest().to_vec());
        }
        b'p' if sep(second) => {
            cur.advance(1);
            while !cur.at_end() {
                let bad = (line_start, "bad point index");
                let i = cur.int_here().ok_or(bad)?;
                c.point_refs.push(encode(i, c.pos.len()).ok_or(bad)?);
                if !cur.at_boundary() {
                    return Err(bad);
                }
            }
        }
        b'l' if sep(second) => c.skipped += 1,
        _ => {}
    }
    Ok(())
}
