//! A mesh prim as a shape: points, face counts and indices, the normals, texture coordinates and
//! colours it carries (each with its interpolation and optional indices), faces triangulated as
//! fans, corners welded by the values they use. The arrays are read straight out of the layer
//! values into the vertex buffer, in parallel for big meshes.

use rayon::prelude::*;

use super::layer::Value;
use super::skin::Skinned;
use super::stage::Stage;
use crate::model3d::color::linear_to_srgb_u8;
use crate::model3d::error::ModelError;
use crate::model3d::mesh::{MAX_INDICES, MAX_VERTICES, PARALLEL_MIN_TRIANGLES};
use crate::model3d::normals::weld_keys;
use crate::model3d::place::{Run, Shape};
use crate::model3d::scene::Vertex;

/// Everything the builder needs to know about a mesh besides its own values.
pub(super) struct MeshJob {
    pub prim: u32,
    /// The primvar the material reads texture coordinates from.
    pub uv: String,
    /// Prims of the geometry subsets that bind their own material, in the order of the slots
    /// after the first.
    pub subsets: Vec<u32>,
    /// Use `displayColor` as vertex colours (the mesh has no material).
    pub display_color: bool,
}

pub(super) struct Built {
    pub shape: Shape,
    pub degenerate: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Interp {
    Constant,
    Uniform,
    Vertex,
    FaceVarying,
}

/// A per point, per face or per corner array of a mesh.
pub(super) struct Primvar {
    values: Vec<f32>,
    interp: Interp,
    indices: Option<Vec<i32>>,
}

struct Counts {
    points: usize,
    faces: usize,
    corners: usize,
}

impl Primvar {
    /// The index of the value a corner uses.
    #[inline]
    fn at(&self, corner: usize, point: usize, face: usize) -> usize {
        let element = match self.interp {
            Interp::Constant => 0,
            Interp::Uniform => face,
            Interp::Vertex => point,
            Interp::FaceVarying => corner,
        };
        match &self.indices {
            Some(i) => i[element] as usize,
            None => element,
        }
    }

    fn get3(&self, i: usize) -> [f32; 3] {
        [
            self.values[i * 3],
            self.values[i * 3 + 1],
            self.values[i * 3 + 2],
        ]
    }

    /// True when equal values at different corners should still weld (values, not indices, tell).
    fn by_value(&self) -> bool {
        self.interp == Interp::FaceVarying && self.indices.is_none()
    }
}

fn interp_of(name: &str) -> Option<Interp> {
    Some(match name {
        "constant" => Interp::Constant,
        "uniform" => Interp::Uniform,
        "vertex" | "varying" => Interp::Vertex,
        "faceVarying" => Interp::FaceVarying,
        _ => return None,
    })
}

/// A constant `displayColor` of the nearest ancestor that has one: it reaches every mesh below.
fn inherited_color(stage: &Stage, prim: u32) -> Option<Primvar> {
    let one = Counts {
        points: 0,
        faces: 0,
        corners: 0,
    };
    let mut at = stage.prims[prim as usize].parent;
    let mut steps = 0;
    while at != 0 && at != crate::model3d::usd::layer::NONE && steps < 256 {
        if let Some(p) = primvar(stage, at, "primvars:displayColor", 3, &one)
            && p.interp == Interp::Constant
        {
            return Some(p);
        }
        at = stage.prims[at as usize].parent;
        steps += 1;
    }
    None
}

fn floats(stage: &Stage, prim: u32, name: &str, dim: u8) -> Option<(Vec<f32>, Option<String>)> {
    let a = stage.attr(prim, name)?;
    // Several values for each element (`elementSize`) are not something a mesh can use.
    if matches!(stage.meta(&a, "elementSize"), Some(Value::Int(n)) if n != 1) {
        return None;
    }
    let interp = match stage.meta(&a, "interpolation") {
        Some(Value::S(s)) => Some(s),
        _ => None,
    };
    match a.value {
        Value::Fs(d, v) if d == dim => Some((v, interp)),
        _ => None,
    }
}

/// A primvar (or an attribute used like one) checked against the mesh's counts. The interpolation
/// the file names wins when the numbers fit; otherwise it is told from the number of values.
fn primvar(stage: &Stage, prim: u32, name: &str, dim: u8, c: &Counts) -> Option<Primvar> {
    let (values, interp) = floats(stage, prim, name, dim)?;
    let indices = match stage.attr(prim, &format!("{name}:indices")) {
        Some(a) => match a.value {
            Value::Is(i) => Some(i),
            _ => None,
        },
        None => None,
    };
    let dim = usize::from(dim);
    let n = values.len() / dim;
    let elements = indices.as_ref().map_or(n, Vec::len);
    if indices
        .as_ref()
        .is_some_and(|i| i.iter().any(|&x| x < 0 || x as usize >= n))
    {
        return None;
    }
    let expect = |i: Interp| match i {
        Interp::Constant => 1,
        Interp::Uniform => c.faces,
        Interp::Vertex => c.points,
        Interp::FaceVarying => c.corners,
    };
    let named = interp
        .as_deref()
        .and_then(interp_of)
        .filter(|&i| expect(i) <= elements);
    let interp = named.or_else(|| {
        [
            Interp::Vertex,
            Interp::FaceVarying,
            Interp::Uniform,
            Interp::Constant,
        ]
        .into_iter()
        .find(|&i| expect(i) == elements)
    })?;
    if n == 0 || (interp == Interp::Constant && elements == 0) {
        return None;
    }
    Some(Primvar {
        values,
        interp,
        indices,
    })
}

fn bits3(p: &Primvar, i: usize) -> [u32; 3] {
    let v = p.get3(i);
    [v[0].to_bits(), v[1].to_bits(), v[2].to_bits()]
}

pub(super) fn build(
    stage: &Stage,
    job: &MeshJob,
    skinned: Option<Skinned>,
) -> Result<Option<Built>, ModelError> {
    let prim = job.prim;
    let take_points = || match stage.attr(prim, "points") {
        Some(a) => match a.value {
            Value::Fs(3, v) => Some(v),
            _ => None,
        },
        None => None,
    };
    let (points, frames) = match skinned {
        Some(s) => (s.points, Some(s.normal_frames)),
        None => match take_points() {
            Some(p) => (p, None),
            None => return Ok(None),
        },
    };
    let (Some(Value::Is(counts)), Some(Value::Is(fvi))) = (
        stage.attr(prim, "faceVertexCounts").map(|a| a.value),
        stage.attr(prim, "faceVertexIndices").map(|a| a.value),
    ) else {
        return Ok(None);
    };
    let npoints = points.len() / 3;
    if npoints > MAX_VERTICES || fvi.len() > MAX_INDICES {
        return Err(ModelError::malformed("the model has too many vertices"));
    }
    let c = Counts {
        points: npoints,
        faces: counts.len(),
        corners: fvi.len(),
    };
    let flip = matches!(
        stage.attr(prim, "orientation").map(|a| a.value),
        Some(Value::S(ref s)) if s == "leftHanded"
    );
    // A mesh that subdivides (the default of the schema) is shown as its cage, with generated
    // normals: the limit surface has none the file could carry.
    let subdivided = match stage.attr(prim, "subdivisionScheme") {
        Some(a) => !matches!(&a.value, Value::S(s) if s == "none"),
        None => true,
    };
    let normals = if subdivided {
        None
    } else {
        primvar(stage, prim, "primvars:normals", 3, &c)
            .or_else(|| primvar(stage, prim, "normals", 3, &c))
    };
    let uv = primvar(stage, prim, &format!("primvars:{}", job.uv), 2, &c)
        .or_else(|| primvar(stage, prim, "primvars:st", 2, &c));
    let color = job
        .display_color
        .then(|| {
            primvar(stage, prim, "primvars:displayColor", 3, &c)
                .or_else(|| inherited_color(stage, prim))
        })
        .flatten();

    // Faces that draw: in range, three corners or more, not a hole.
    let mut holes: Vec<i32> = match stage.attr(prim, "holeIndices").map(|a| a.value) {
        Some(Value::Is(h)) => h,
        _ => Vec::new(),
    };
    holes.sort_unstable();
    let in_range = !fvi.par_iter().any(|&i| i < 0 || i as usize >= npoints);
    let slots = slot_faces(stage, job, counts.len());
    let nslots = job.subsets.len() + 1;
    let mut start = Vec::with_capacity(counts.len());
    let mut at = 0usize;
    for &n in &counts {
        start.push(at as u32);
        at = at.saturating_add(n.max(0) as usize);
    }
    let needs_face = [&normals, &uv, &color]
        .iter()
        .any(|p| p.as_ref().is_some_and(|p| p.interp == Interp::Uniform));
    let mut degenerate = 0usize;
    // The faces that draw, counted for each slot before anything is made: no face is looked at
    // more than twice, and a mesh with too many triangles is refused with nothing allocated.
    let draws = |f: usize| -> Option<usize> {
        let n = counts[f].max(0) as usize;
        let base = start[f] as usize;
        if n < 3 || holes.binary_search(&(f as i32)).is_ok() || base + n > fvi.len() {
            return None;
        }
        if !in_range
            && fvi[base..base + n]
                .iter()
                .any(|&i| i < 0 || i as usize >= npoints)
        {
            return None;
        }
        Some(n)
    };
    let mut tris = vec![0usize; nslots];
    let mut keep = vec![false; counts.len()];
    for f in 0..counts.len() {
        match draws(f) {
            Some(n) => {
                keep[f] = true;
                tris[slots.as_ref().map_or(0, |s| s[f] as usize)] += n - 2;
            }
            None => {
                let fits = start[f] as usize + counts[f].max(0) as usize <= fvi.len();
                let hole = holes.binary_search(&(f as i32)).is_ok();
                degenerate += usize::from(counts[f] < 3 || (fits && !hole));
            }
        }
    }
    let total: usize = tris.iter().sum();
    if total.saturating_mul(3) > MAX_INDICES {
        return Err(ModelError::malformed("the model has too many vertices"));
    }
    let mut cursor = vec![0usize; nslots];
    let mut runs: Vec<Run> = Vec::new();
    let mut at_slot = 0usize;
    for (slot, &t) in tris.iter().enumerate() {
        cursor[slot] = at_slot;
        if t > 0 {
            runs.push(Run {
                slot: slot as u32,
                first: (at_slot * 3) as u32,
                count: (t * 3) as u32,
            });
        }
        at_slot += t;
    }
    let mut order = vec![0u32; total * 3];
    let mut face_of: Vec<u32> = if needs_face {
        vec![0; total]
    } else {
        Vec::new()
    };
    for f in 0..counts.len() {
        if !keep[f] {
            continue;
        }
        let n = counts[f] as usize;
        let base = start[f] as usize;
        let slot = slots.as_ref().map_or(0, |s| s[f] as usize);
        for i in 1..n - 1 {
            let (a, b, d) = (base, base + i, base + i + 1);
            let t = cursor[slot];
            cursor[slot] += 1;
            order[t * 3..t * 3 + 3]
                .copy_from_slice(&if flip { [a, d, b] } else { [a, b, d] }.map(|v| v as u32));
            if needs_face {
                face_of[t] = f as u32;
            }
        }
    }
    if order.is_empty() {
        return Ok(None);
    }

    let n = order.len();
    let point_of = |corner: usize| fvi[corner] as usize;
    let face_at = |i: usize| {
        if needs_face {
            face_of[i / 3] as usize
        } else {
            0
        }
    };
    let nrm_key = |i: usize| -> [u32; 3] {
        let Some(p) = &normals else { return [0; 3] };
        let corner = order[i] as usize;
        let idx = p.at(corner, point_of(corner), face_at(i));
        if p.by_value() {
            bits3(p, idx)
        } else {
            [idx as u32, 0, 0]
        }
    };
    let uv_key = |i: usize| -> [u32; 2] {
        let Some(p) = &uv else { return [0; 2] };
        let corner = order[i] as usize;
        let idx = p.at(corner, point_of(corner), face_at(i));
        if p.by_value() {
            [p.values[idx * 2].to_bits(), p.values[idx * 2 + 1].to_bits()]
        } else {
            [idx as u32, 0]
        }
    };
    let rep = weld_keys::<7, _>(n, |i| {
        let corner = order[i] as usize;
        let (a, b) = (nrm_key(i), uv_key(i));
        let col = color
            .as_ref()
            .map_or(0, |p| p.at(corner, point_of(corner), face_at(i)) as u32);
        [fvi[corner] as u32, a[0], a[1], a[2], b[0], b[1], col]
    });
    let mut indices = vec![0u32; n];
    let mut firsts: Vec<u32> = Vec::new();
    for i in 0..n {
        indices[i] = if rep[i] as usize == i {
            firsts.push(i as u32);
            firsts.len() as u32 - 1
        } else {
            indices[rep[i] as usize]
        };
    }
    drop(rep);
    let vertex = |&i: &u32| -> Vertex {
        let i = i as usize;
        let corner = order[i] as usize;
        let (point, face) = (point_of(corner), face_at(i));
        let mut v = Vertex {
            position: [
                points[point * 3],
                points[point * 3 + 1],
                points[point * 3 + 2],
            ],
            ..Vertex::default()
        };
        if let Some(p) = &normals {
            v.normal = p.get3(p.at(corner, point, face));
            if let Some(f) = &frames {
                let (n, m) = (v.normal, &f[point * 9..point * 9 + 9]);
                let t: [f32; 3] =
                    std::array::from_fn(|c| n[0] * m[c] + n[1] * m[3 + c] + n[2] * m[6 + c]);
                let len = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
                if len > 0.0 {
                    v.normal = t.map(|x| x / len);
                }
            }
        }
        if let Some(p) = &uv {
            let k = p.at(corner, point, face);
            v.uv = [p.values[k * 2], 1.0 - p.values[k * 2 + 1]];
        }
        if let Some(p) = &color {
            let c = p.get3(p.at(corner, point, face));
            v.color = [
                linear_to_srgb_u8(c[0]),
                linear_to_srgb_u8(c[1]),
                linear_to_srgb_u8(c[2]),
                255,
            ];
        }
        v
    };
    let vertices: Vec<Vertex> = if firsts.len() > PARALLEL_MIN_TRIANGLES {
        firsts.par_iter().map(vertex).collect()
    } else {
        firsts.iter().map(vertex).collect()
    };
    Ok(Some(Built {
        shape: Shape {
            vertices,
            indices,
            runs,
            normals: normals.is_some(),
            colors: color.is_some(),
        },
        degenerate,
    }))
}

/// For each face, which slot it draws with: 0 unless a subset names it. `None` without subsets.
fn slot_faces(stage: &Stage, job: &MeshJob, faces: usize) -> Option<Vec<u8>> {
    if job.subsets.is_empty() {
        return None;
    }
    let mut out = vec![0u8; faces];
    for (k, &s) in job.subsets.iter().enumerate().take(250) {
        if let Some(Value::Is(list)) = stage.attr(s, "indices").map(|a| a.value) {
            for f in list {
                if let Some(slot) = out.get_mut(f as usize) {
                    *slot = k as u8 + 1;
                }
            }
        }
    }
    Some(out)
}
