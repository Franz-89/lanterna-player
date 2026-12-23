//! PLY: ASCII, binary little endian and binary big endian. Any elements and properties are
//! accepted; the ones the viewer does not use are skipped. PLY is Y-up here.

use rayon::prelude::*;

use super::Point;
use super::error::ModelError;
use super::format::ModelFormat;
use super::mesh::{MeshBuild, PARALLEL_MIN_TRIANGLES, par_map};
use super::points::{MAX_POINTS, PointsBuild};
use super::scan::{Tokens, line_of, parse_f32, parse_f64, parse_i64};
use super::scene::{Scene, UpAxis, Vertex, Warning};

mod rows;
use rows::{Points, Vertices, read_rows};

/// Elements per task when an element is decoded in parallel.
const CHUNK: usize = 16_384;
/// The header of a real file is a few hundred bytes; this is far more than any needs.
const MAX_HEADER_BYTES: usize = 1 << 20;
const MAX_ELEMENTS: usize = 64;
const MAX_PROPERTIES: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ty {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Ty {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "char" | "int8" => Self::I8,
            "uchar" | "uint8" => Self::U8,
            "short" | "int16" => Self::I16,
            "ushort" | "uint16" => Self::U16,
            "int" | "int32" => Self::I32,
            "uint" | "uint32" => Self::U32,
            "float" | "float32" => Self::F32,
            "double" | "float64" => Self::F64,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Ascii,
    Little,
    Big,
}

struct Prop {
    name: String,
    ty: Ty,
    /// The type of the count when the property is a list.
    list: Option<Ty>,
}

struct Element {
    name: String,
    count: usize,
    props: Vec<Prop>,
}

impl Element {
    /// Bytes of one binary instance when it has no list property.
    fn stride(&self) -> Option<usize> {
        self.props
            .iter()
            .try_fold(0usize, |sum, p| p.list.is_none().then(|| sum + p.ty.size()))
    }
}

struct Header {
    encoding: Encoding,
    elements: Vec<Element>,
    /// Offset of the first byte after `end_header`.
    body: usize,
}

fn malformed(text: impl Into<String>) -> ModelError {
    ModelError::Malformed(format!("PLY: {}", text.into()))
}

fn parse_header(bytes: &[u8]) -> Result<Header, ModelError> {
    let mut encoding = None;
    let mut elements: Vec<Element> = Vec::new();
    let mut pos = 0;
    let mut first = true;
    loop {
        if pos >= bytes.len() {
            return Err(malformed("the header has no end_header line"));
        }
        if pos > MAX_HEADER_BYTES {
            return Err(malformed("the header is far too long"));
        }
        let end = bytes[pos..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(bytes.len(), |i| pos + i);
        let line = String::from_utf8_lossy(&bytes[pos..end]);
        // Only an error needs the number, and finding it reads the file up to the line.
        let line_start = pos;
        let line_number = || line_of(bytes, line_start);
        pos = (end + 1).min(bytes.len());
        let mut words = line.split_whitespace();
        let Some(keyword) = words.next() else {
            continue;
        };
        let words: Vec<&str> = words.collect();
        if first {
            first = false;
            if keyword != "ply" {
                return Err(malformed("the file does not start with ply"));
            }
            continue;
        }
        match (keyword, words.as_slice()) {
            ("end_header", _) => break,
            ("comment" | "obj_info", _) => {}
            ("format", [kind, ..]) => {
                encoding = Some(match *kind {
                    "ascii" => Encoding::Ascii,
                    "binary_little_endian" => Encoding::Little,
                    "binary_big_endian" => Encoding::Big,
                    other => return Err(malformed(format!("unknown format {other}"))),
                });
            }
            ("element", [name, count]) => {
                if elements.len() >= MAX_ELEMENTS {
                    return Err(malformed("the header has too many elements"));
                }
                elements.push(Element {
                    name: (*name).to_string(),
                    count: count.parse().map_err(|_| {
                        malformed(format!("bad element count on line {}", line_number()))
                    })?,
                    props: Vec::new(),
                });
            }
            ("property", words) => {
                let element = elements.last_mut().ok_or_else(|| {
                    malformed(format!(
                        "property before any element on line {}",
                        line_number()
                    ))
                })?;
                let bad = || malformed(format!("bad property on line {}", line_number()));
                let prop = match words {
                    ["list", count, item, name] => Prop {
                        name: (*name).to_string(),
                        ty: Ty::parse(item).ok_or_else(bad)?,
                        list: Some(Ty::parse(count).ok_or_else(bad)?),
                    },
                    [ty, name] => Prop {
                        name: (*name).to_string(),
                        ty: Ty::parse(ty).ok_or_else(bad)?,
                        list: None,
                    },
                    _ => return Err(bad()),
                };
                if element.props.len() >= MAX_PROPERTIES {
                    return Err(malformed("an element has too many properties"));
                }
                element.props.push(prop);
            }
            _ => return Err(malformed(format!("unknown header line {}", line_number()))),
        }
    }
    Ok(Header {
        encoding: encoding.ok_or_else(|| malformed("the header has no format line"))?,
        elements,
        body: pos,
    })
}

/// A stream of numbers of one element instance.
trait Source {
    fn scalar(&mut self, ty: Ty) -> Option<f64>;
    fn skip(&mut self, ty: Ty, n: usize) -> Option<()>;
}

/// The tokens of one line.
struct AsciiLine<'a>(Tokens<'a>);

impl Source for AsciiLine<'_> {
    fn scalar(&mut self, ty: Ty) -> Option<f64> {
        let token = self.0.next()?;
        match ty {
            Ty::F32 => parse_f32(token).map(f64::from),
            Ty::F64 => parse_f64(token),
            _ => parse_i64(token)
                .map(|v| v as f64)
                .or_else(|| parse_f64(token)),
        }
    }

    fn skip(&mut self, _ty: Ty, n: usize) -> Option<()> {
        (0..n).try_for_each(|_| self.0.next().map(drop))
    }
}

struct Binary<'a> {
    data: &'a [u8],
    pos: usize,
    big: bool,
}

impl Source for Binary<'_> {
    fn scalar(&mut self, ty: Ty) -> Option<f64> {
        let raw = self.data.get(self.pos..self.pos + ty.size())?;
        self.pos += ty.size();
        macro_rules! num {
            ($t:ty) => {{
                let a = raw.try_into().ok()?;
                if self.big {
                    <$t>::from_be_bytes(a)
                } else {
                    <$t>::from_le_bytes(a)
                }
            }};
        }
        Some(match ty {
            Ty::I8 => f64::from(raw[0] as i8),
            Ty::U8 => f64::from(raw[0]),
            Ty::I16 => f64::from(num!(i16)),
            Ty::U16 => f64::from(num!(u16)),
            Ty::I32 => f64::from(num!(i32)),
            Ty::U32 => f64::from(num!(u32)),
            Ty::F32 => f64::from(num!(f32)),
            Ty::F64 => num!(f64),
        })
    }

    fn skip(&mut self, ty: Ty, n: usize) -> Option<()> {
        let end = self.pos.checked_add(n.checked_mul(ty.size())?)?;
        (end <= self.data.len()).then(|| self.pos = end)
    }
}

#[derive(Clone, Copy)]
enum Slot {
    Ignore,
    Position(usize),
    Normal(usize),
    Color(usize),
    Uv(usize),
    /// A Gaussian splat's colour (`f_dc_0..2`) and opacity (the logit).
    Dc(usize),
    Opacity,
}

struct VertexPlan {
    slots: Vec<Slot>,
    has_normals: bool,
    has_colors: bool,
    /// The vertex has a `t` / `v` coordinate. PLY puts the texture origin at the bottom left, the
    /// scene at the top left, so it is flipped (as OBJ's is).
    has_v: bool,
    /// The vertex is a Gaussian splat: `f_dc_*` and `opacity` give the colour and whether to keep it.
    splat: bool,
}

/// What a vertex carries that [`Vertex`] has no room for.
#[derive(Default)]
struct Extra {
    dc: [f32; 3],
    opacity: f32,
}

fn vertex_plan(element: &Element, cloud: bool) -> Result<VertexPlan, ModelError> {
    let mut seen = [false; 3 + 3];
    let slots: Vec<Slot> = element
        .props
        .iter()
        .map(|p| {
            if p.list.is_some() {
                return Slot::Ignore;
            }
            let slot = match p.name.as_str() {
                "x" => Slot::Position(0),
                "y" => Slot::Position(1),
                "z" => Slot::Position(2),
                "nx" => Slot::Normal(0),
                "ny" => Slot::Normal(1),
                "nz" => Slot::Normal(2),
                "red" | "r" | "diffuse_red" => Slot::Color(0),
                "green" | "g" | "diffuse_green" => Slot::Color(1),
                "blue" | "b" | "diffuse_blue" => Slot::Color(2),
                "alpha" | "a" | "diffuse_alpha" => Slot::Color(3),
                "f_dc_0" => Slot::Dc(0),
                "f_dc_1" => Slot::Dc(1),
                "f_dc_2" => Slot::Dc(2),
                "opacity" => Slot::Opacity,
                "s" | "u" | "texture_u" | "texture_s" => Slot::Uv(0),
                "t" | "v" | "texture_v" | "texture_t" => Slot::Uv(1),
                _ => Slot::Ignore,
            };
            match slot {
                Slot::Position(i) => seen[i] = true,
                Slot::Normal(i) => seen[3 + i] = true,
                _ => {}
            }
            slot
        })
        .collect();
    if !seen[..3].iter().all(|&s| s) {
        return Err(malformed("the vertex element has no x, y and z"));
    }
    let has_v = slots.iter().any(|s| matches!(s, Slot::Uv(1)));
    // Only a file with no faces is read as splats: a mesh keeps its own colours.
    let splat = cloud
        && (0..3).all(|k| slots.iter().any(|s| matches!(s, Slot::Dc(i) if *i == k)))
        && slots.iter().any(|s| matches!(s, Slot::Opacity));
    let has_colors = splat || slots.iter().any(|s| matches!(s, Slot::Color(_)));
    Ok(VertexPlan {
        slots,
        has_normals: !splat && seen[3..].iter().all(|&s| s),
        has_colors,
        has_v,
        splat,
    })
}

/// A colour component as a byte: bytes as they are, floats are 0..1, 16-bit values are scaled.
fn color_byte(ty: Ty, v: f64) -> u8 {
    let scaled = match ty {
        _ if ty.is_float() => v * 255.0,
        Ty::U16 | Ty::I16 => v / 257.0,
        _ => v,
    };
    scaled.round().clamp(0.0, 255.0) as u8
}

fn read_vertex<S: Source>(
    s: &mut S,
    element: &Element,
    plan: &VertexPlan,
    extra: &mut Extra,
) -> Option<Vertex> {
    let mut v = Vertex::default();
    for (p, slot) in element.props.iter().zip(&plan.slots) {
        if let Some(count) = p.list {
            let n = s.scalar(count)? as usize;
            s.skip(p.ty, n)?;
            continue;
        }
        let value = s.scalar(p.ty)?;
        match *slot {
            Slot::Ignore => {}
            Slot::Position(i) => v.position[i] = value as f32,
            Slot::Normal(i) => v.normal[i] = value as f32,
            Slot::Color(i) => v.color[i] = color_byte(p.ty, value),
            Slot::Uv(i) => v.uv[i] = value as f32,
            Slot::Dc(i) => extra.dc[i] = value as f32,
            Slot::Opacity => extra.opacity = value as f32,
        }
    }
    if plan.has_v {
        v.uv[1] = 1.0 - v.uv[1];
    }
    Some(v)
}

/// The index of the list property that holds the vertex indices of a face.
fn face_list(element: &Element) -> Option<usize> {
    element.props.iter().position(|p| {
        p.list.is_some() && matches!(p.name.as_str(), "vertex_indices" | "vertex_index")
    })
}

/// The points of the chunks that are finite, in file order.
fn collect_points(mut chunks: Vec<Vec<Point>>) -> Vec<Point> {
    chunks
        .par_iter_mut()
        .for_each(|c| c.retain(|p| p.position.iter().all(|v| v.is_finite())));
    // Where each chunk starts in the result: the copy is one parallel pass over the output.
    let mut starts = Vec::with_capacity(chunks.len());
    let mut total = 0;
    for c in &chunks {
        starts.push(total);
        total += c.len();
    }
    (0..total)
        .into_par_iter()
        .with_min_len(1 << 14)
        .map(|i| {
            let k = starts.partition_point(|&s| s <= i) - 1;
            chunks[k][i - starts[k]]
        })
        .collect()
}

/// The vertex rows, as triangle vertices or as points.
enum Rows {
    Triangles(Vec<Vec<Vertex>>),
    Cloud(Vec<Vec<Point>>),
}

#[derive(Default)]
struct Faces {
    indices: Vec<u32>,
    /// Faces with fewer than three vertices.
    skipped: usize,
}

/// Reads one face and appends it as a triangle fan.
fn read_face<S: Source>(
    s: &mut S,
    element: &Element,
    list: usize,
    scratch: &mut Vec<u32>,
    out: &mut Faces,
) -> Option<()> {
    for (k, p) in element.props.iter().enumerate() {
        match p.list {
            Some(count) => {
                let n = s.scalar(count)? as usize;
                if k != list {
                    s.skip(p.ty, n)?;
                    continue;
                }
                scratch.clear();
                for _ in 0..n {
                    let i = s.scalar(p.ty)?;
                    if !(0.0..=f64::from(u32::MAX)).contains(&i) {
                        return None;
                    }
                    scratch.push(i as u32);
                }
                if scratch.len() < 3 {
                    out.skipped += 1;
                } else {
                    for w in scratch.windows(2).skip(1) {
                        out.indices.extend_from_slice(&[scratch[0], w[0], w[1]]);
                    }
                }
            }
            None => {
                s.skip(p.ty, 1)?;
            }
        }
    }
    Some(())
}

/// The end of the line that starts at `pos` and where the next one starts.
fn line_end(data: &[u8], pos: usize) -> (usize, usize) {
    let end = data[pos..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(data.len(), |i| pos + i);
    (end, (end + 1).min(data.len()))
}

fn is_blank(line: &[u8]) -> bool {
    line.iter().all(|b| b.is_ascii_whitespace())
}

/// Byte range of each of the next `count` non-blank lines from `pos`, and where the next element
/// starts. `count` must not be more than the bytes that remain (see [`fits`]).
fn lines(data: &[u8], mut pos: usize, count: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    // A line is at least a character and a newline, and real ones are longer: start small and grow.
    let mut out = Vec::with_capacity(count.min(data.len().saturating_sub(pos) / 4 + 1));
    while out.len() < count {
        if pos >= data.len() {
            return None;
        }
        let (end, next) = line_end(data, pos);
        if !is_blank(&data[pos..end]) {
            out.push((pos, end));
        }
        pos = next;
    }
    Some((out, pos))
}

/// Where the element that follows `count` non-blank lines starts; nothing is collected.
fn skip_lines(data: &[u8], mut pos: usize, count: usize) -> Option<usize> {
    let mut seen = 0;
    while seen < count {
        if pos >= data.len() {
            return None;
        }
        let (end, next) = line_end(data, pos);
        seen += usize::from(!is_blank(&data[pos..end]));
        pos = next;
    }
    Some(pos)
}

/// The fewest bytes one instance of the element can take in the body.
fn min_instance_bytes(element: &Element, ascii: bool) -> usize {
    if ascii {
        // One token per property, a separator between them; a line is never empty.
        (2 * element.props.len()).saturating_sub(1).max(1)
    } else {
        element
            .props
            .iter()
            .map(|p| p.list.map_or(p.ty.size(), Ty::size))
            .sum()
    }
}

/// True when `count` instances can be in `remaining` bytes. Counts in the header are not trusted:
/// nothing is allocated from one before this holds.
fn fits(element: &Element, ascii: bool, remaining: usize) -> bool {
    let min = min_instance_bytes(element, ascii);
    min == 0 || element.count <= remaining / min
}

pub(super) fn load(bytes: &[u8]) -> Result<Scene, ModelError> {
    let header = parse_header(bytes)?;
    let ascii = header.encoding == Encoding::Ascii;
    let mut bin = Binary {
        data: bytes,
        pos: header.body,
        big: header.encoding == Encoding::Big,
    };
    let mut ascii_pos = header.body;

    let mut vertices: Option<(Rows, bool, bool)> = None;
    // A file with no faces to read is a cloud of points.
    let wants_faces = header
        .elements
        .iter()
        .any(|e| e.name == "face" && e.count > 0 && face_list(e).is_some());
    let mut faces = Faces::default();
    let mut has_faces = false;

    for element in &header.elements {
        let truncated = || malformed(format!("the file ends inside element {}", element.name));
        let is_vertex = element.name == "vertex" && vertices.is_none();
        let face_list = (element.name == "face")
            .then(|| face_list(element))
            .flatten();
        let parallel = element.count > PARALLEL_MIN_TRIANGLES / 4;
        let remaining = bytes
            .len()
            .saturating_sub(if ascii { ascii_pos } else { bin.pos });
        if !fits(element, ascii, remaining) {
            return Err(truncated());
        }

        if !is_vertex && face_list.is_none() {
            // Not used: step over it.
            if ascii {
                ascii_pos = skip_lines(bytes, ascii_pos, element.count).ok_or_else(truncated)?;
            } else if let Some(stride) = element.stride() {
                bin.skip(
                    Ty::U8,
                    element.count.checked_mul(stride).ok_or_else(truncated)?,
                )
                .ok_or_else(truncated)?;
            } else {
                for _ in 0..element.count {
                    for p in &element.props {
                        match p.list {
                            Some(count) => {
                                let n = bin.scalar(count).ok_or_else(truncated)? as usize;
                                bin.skip(p.ty, n).ok_or_else(truncated)?;
                            }
                            None => bin.skip(p.ty, 1).ok_or_else(truncated)?,
                        }
                    }
                }
            }
            continue;
        }

        if is_vertex {
            let plan = vertex_plan(element, !wants_faces)?;
            let rows = if !wants_faces {
                if element.count > MAX_POINTS {
                    return Err(malformed(format!(
                        "the cloud has more than {MAX_POINTS} points"
                    )));
                }
                let row = Points {
                    element,
                    plan: &plan,
                };
                read_rows(
                    &row,
                    element,
                    bytes,
                    &mut bin,
                    &mut ascii_pos,
                    ascii,
                    parallel,
                )
                .map(Rows::Cloud)
            } else {
                let row = Vertices {
                    element,
                    plan: &plan,
                };
                read_rows(
                    &row,
                    element,
                    bytes,
                    &mut bin,
                    &mut ascii_pos,
                    ascii,
                    parallel,
                )
                .map(Rows::Triangles)
            }?;
            vertices = Some((rows, plan.has_normals, plan.has_colors));
        } else if let Some(list) = face_list {
            has_faces = has_faces || element.count > 0;
            // Real faces take a byte or more per index: never reserve past the bytes that remain.
            let remaining = bytes
                .len()
                .saturating_sub(if ascii { ascii_pos } else { bin.pos });
            faces
                .indices
                .reserve(element.count.saturating_mul(3).min(remaining));
            let mut scratch = Vec::new();
            if ascii {
                let (ranges, next) =
                    lines(bytes, ascii_pos, element.count).ok_or_else(truncated)?;
                ascii_pos = next;
                let chunks: Vec<Result<Faces, ModelError>> =
                    par_map(element.count.div_ceil(CHUNK), parallel, |c| {
                        let mut out = Faces::default();
                        let mut scratch = Vec::new();
                        for &(a, b) in &ranges[c * CHUNK..((c + 1) * CHUNK).min(ranges.len())] {
                            let mut s = AsciiLine(Tokens::new(&bytes[a..b]));
                            read_face(&mut s, element, list, &mut scratch, &mut out).ok_or_else(
                                || malformed(format!("bad face on line {}", line_of(bytes, a))),
                            )?;
                        }
                        Ok(out)
                    });
                for chunk in chunks {
                    let chunk = chunk?;
                    faces.indices.extend(chunk.indices);
                    faces.skipped += chunk.skipped;
                }
            } else {
                for _ in 0..element.count {
                    read_face(&mut bin, element, list, &mut scratch, &mut faces)
                        .ok_or_else(truncated)?;
                }
            }
        }
    }

    let (rows, has_normals, has_colors) =
        vertices.ok_or_else(|| malformed("the file has no vertex element"))?;
    let mut build = MeshBuild::new(ModelFormat::Ply, UpAxis::Y);
    match rows {
        Rows::Cloud(chunks) => {
            build.points = PointsBuild {
                points: collect_points(chunks),
                colors: has_colors,
            };
        }
        Rows::Triangles(chunks) => {
            build.vertices = chunks.concat();
            build.indices = faces.indices;
            build.has_normals = has_normals;
            build.vertex_colors = has_colors;
        }
    }
    if faces.skipped > 0 {
        build.warnings.push(Warning::Skipped {
            what: "faces with fewer than three vertices".into(),
            count: faces.skipped,
        });
    }
    build.finish()
}

#[cfg(test)]
mod tests;
