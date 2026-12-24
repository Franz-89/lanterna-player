//! A Blender mesh read from every layout it has been saved in, into plain arrays.
//!
//! Up to 3.5 the points, corners and faces are `MVert`, `MLoop` and `MPoly` structures in custom
//! data layers (or, before 2.8, behind pointers of the mesh itself); 3.6 to 4.x keep them as
//! attributes (`position`, `.corner_vert`, a face offset array); 5.x keeps the attributes in an
//! attribute storage. The field names come from the DNA of the file, so one reader serves all.

use super::super::error::ModelError;
use super::super::mesh::{MAX_INDICES, MAX_VERTICES};
use super::attrs::{self, Attr, Domain, Kind, Layer};
use super::file::{File, Rec};

/// A mesh as the file has it: no triangles yet, no normals.
pub(crate) struct MeshData {
    pub positions: Vec<[f32; 3]>,
    /// The point of each face corner.
    pub corner_vert: Vec<u32>,
    pub face_start: Vec<u32>,
    pub face_len: Vec<u32>,
    /// The material slot of each face (empty: all slot 0).
    pub material: Vec<u16>,
    /// True for a face drawn flat (empty: all smooth).
    pub flat: Vec<bool>,
    /// Edges that split the smoothing, as ordered point pairs, sorted.
    pub sharp_edges: Vec<(u32, u32)>,
    /// Faces meeting at more than this angle (its cosine) are not smoothed together.
    pub smooth_cos: Option<f32>,
    /// A uv pair per corner, origin at the bottom left as Blender has it.
    pub uv: Vec<[f32; 2]>,
    /// A colour per corner.
    pub color: Vec<[u8; 4]>,
}

fn bad(message: &str) -> ModelError {
    ModelError::malformed(message)
}

fn count(mesh: &Rec, name: &str, limit: usize) -> Result<usize, ModelError> {
    let n = mesh.int(name);
    usize::try_from(n)
        .ok()
        .filter(|&n| n <= limit)
        .ok_or_else(|| bad("a mesh has a bad size"))
}

/// The bytes of a legacy array: the custom data layer of that type, else the pointer the mesh
/// itself has (before 2.8).
fn legacy<'a>(file: &File<'a>, mesh: &Rec<'_, 'a>, custom: &str, ty: i32, ptr: &str) -> &'a [u8] {
    if let Some(cd) = mesh.sub(custom)
        && let Some(layer) = attrs::layers(file, cd).into_iter().find(|l| l.ty == ty)
        && !layer.data.is_empty()
    {
        return layer.data;
    }
    mesh.bytes(ptr).unwrap_or(&[])
}

/// Where a field of a legacy structure is, and how big the structure is.
struct Stride {
    size: usize,
    fields: Vec<(&'static str, usize)>,
}

impl Stride {
    fn of(file: &File, name: &str, wanted: &[&'static str]) -> Option<Self> {
        let st = file.dna.find(name)?;
        let fields = wanted
            .iter()
            .map(|&w| st.field(w).map(|f| (w, f.offset)))
            .collect::<Option<Vec<_>>>()?;
        (st.size > 0).then_some(Self {
            size: st.size,
            fields,
        })
    }

    fn at(&self, name: &str) -> usize {
        self.fields.iter().find(|f| f.0 == name).map_or(0, |f| f.1)
    }
}

fn rd_i32(file: &File, b: &[u8], at: usize) -> i32 {
    let Some(b) = b.get(at..at + 4).and_then(|b| <[u8; 4]>::try_from(b).ok()) else {
        return 0;
    };
    if file.le {
        i32::from_le_bytes(b)
    } else {
        i32::from_be_bytes(b)
    }
}

fn rd_i16(file: &File, b: &[u8], at: usize) -> i16 {
    let Some(b) = b.get(at..at + 2).and_then(|b| <[u8; 2]>::try_from(b).ok()) else {
        return 0;
    };
    if file.le {
        i16::from_le_bytes(b)
    } else {
        i16::from_be_bytes(b)
    }
}

fn rd_f32(file: &File, b: &[u8], at: usize) -> f32 {
    f32::from_bits(rd_i32(file, b, at) as u32)
}

const CD_MVERT: i32 = 0;
const CD_MEDGE: i32 = 3;
const CD_MLOOPUV: i32 = 16;
const CD_MPOLY: i32 = 25;
const CD_MLOOP: i32 = 26;
/// `Mesh::flag` of the versions before 4.1: the angle of `smoothresh` splits smooth faces.
const ME_AUTOSMOOTH: i64 = 1 << 5;
/// `MPoly::flag`: the face is drawn smooth.
const ME_SMOOTH: i64 = 1;
/// `MEdge::flag`: the edge splits smooth faces.
const ME_SHARP: i64 = 1 << 9;

/// Reads the mesh at `mesh`.
pub(crate) fn read(file: &File, mesh: &Rec) -> Result<MeshData, ModelError> {
    let nv = count(mesh, "totvert", MAX_VERTICES)?;
    let np = count(mesh, "totpoly", MAX_INDICES)?;
    let nl = count(mesh, "totloop", MAX_INDICES)?;
    let ne = count(mesh, "totedge", MAX_INDICES)?;
    let all = attrs::attributes(file, mesh);

    // Points.
    let mut positions = Vec::new();
    if let Some(a) = attrs::find(&all, Domain::Point, "position").filter(|a| a.kind == Kind::Float3)
    {
        if !a.covers(nv) {
            return Err(bad("the points of a mesh are cut short"));
        }
        positions = (0..nv).map(|i| a.float3(i)).collect();
    } else if let Some(s) = Stride::of(file, "MVert", &["co"]) {
        let bytes = legacy(file, mesh, "vdata", CD_MVERT, "mvert");
        if bytes.len() < nv * s.size {
            return Err(bad("the points of a mesh are cut short"));
        }
        positions = (0..nv)
            .map(|i| {
                let at = i * s.size + s.at("co");
                [
                    rd_f32(file, bytes, at),
                    rd_f32(file, bytes, at + 4),
                    rd_f32(file, bytes, at + 8),
                ]
            })
            .collect();
    }
    if nv > 0 && positions.is_empty() {
        return Err(bad("a mesh has no points"));
    }

    // Faces.
    let mut face_start = Vec::new();
    let mut face_len = Vec::new();
    let mut material = Vec::new();
    let mut flat = Vec::new();
    let offsets = ["poly_offset_indices", "face_offset_indices"]
        .into_iter()
        .find_map(|n| mesh.bytes(n));
    let mut legacy_flags = None;
    if let Some(bytes) = offsets {
        if bytes.len() < (np + 1) * 4 {
            return Err(bad("the faces of a mesh are cut short"));
        }
        let at = |i: usize| rd_i32(file, bytes, i * 4);
        face_start.reserve(np);
        face_len.reserve(np);
        for i in 0..np {
            let (a, b) = (at(i), at(i + 1));
            if a < 0 || b < a || b as usize > nl {
                return Err(bad("a face has a bad range of corners"));
            }
            face_start.push(a as u32);
            face_len.push((b - a) as u32);
        }
    } else if np > 0 {
        let s = Stride::of(file, "MPoly", &["loopstart", "totloop"])
            .ok_or_else(|| bad("a mesh has no faces"))?;
        let bytes = legacy(file, mesh, "pdata", CD_MPOLY, "mpoly");
        if bytes.len() < np * s.size {
            return Err(bad("the faces of a mesh are cut short"));
        }
        let mat = Stride::of(file, "MPoly", &["mat_nr"]).map(|m| m.at("mat_nr"));
        let flg = Stride::of(file, "MPoly", &["flag"]).map(|m| m.at("flag"));
        for i in 0..np {
            let at = i * s.size;
            let (a, n) = (
                rd_i32(file, bytes, at + s.at("loopstart")),
                rd_i32(file, bytes, at + s.at("totloop")),
            );
            if a < 0 || n < 0 || a as usize + n as usize > nl {
                return Err(bad("a face has a bad range of corners"));
            }
            face_start.push(a as u32);
            face_len.push(n as u32);
            if let Some(m) = mat {
                material.push(rd_i16(file, bytes, at + m).max(0) as u16);
            }
            if let Some(f) = flg {
                flat.push(i64::from(bytes.get(at + f).copied().unwrap_or(0)) & ME_SMOOTH == 0);
            }
        }
        legacy_flags = Some(());
    }

    // Corners.
    let mut corner_vert = Vec::new();
    if let Some(a) =
        attrs::find(&all, Domain::Corner, ".corner_vert").filter(|a| a.kind == Kind::Int32)
    {
        if !a.covers(nl) {
            return Err(bad("the corners of a mesh are cut short"));
        }
        corner_vert = (0..nl).map(|i| a.int(i) as u32).collect();
    } else if nl > 0 {
        let s = Stride::of(file, "MLoop", &["v"]).ok_or_else(|| bad("a mesh has no corners"))?;
        let bytes = legacy(file, mesh, "ldata", CD_MLOOP, "mloop");
        if bytes.len() < nl * s.size {
            return Err(bad("the corners of a mesh are cut short"));
        }
        corner_vert = (0..nl)
            .map(|i| rd_i32(file, bytes, i * s.size + s.at("v")) as u32)
            .collect();
    }
    if corner_vert.iter().any(|&v| v as usize >= nv) {
        return Err(bad("a corner points past the last point"));
    }

    // Material slot and smoothing of each face, as attributes.
    if let Some(a) = attrs::find(&all, Domain::Face, "material_index").filter(|a| a.covers(np)) {
        material = (0..np).map(|i| a.int(i).clamp(0, 65_535) as u16).collect();
    }
    if let Some(a) = attrs::find(&all, Domain::Face, "sharp_face")
        .filter(|a| a.kind == Kind::Bool && a.covers(np))
    {
        flat = (0..np).map(|i| a.flag(i)).collect();
    } else if legacy_flags.is_none() {
        flat = Vec::new();
    }

    // Sharp edges.
    let autosmooth = file.version < 401 && mesh.int("flag") & ME_AUTOSMOOTH != 0;
    let mut sharp_edges: Vec<(u32, u32)> = Vec::new();
    let pair = |a: i32, b: i32| (a.min(b) as u32, a.max(b) as u32);
    let verts = attrs::find(&all, Domain::Edge, ".edge_verts").filter(|a| a.kind == Kind::Int32x2);
    // Before 4.1 sharp edges only count while the angle based smoothing is on.
    let splits = autosmooth || file.version >= 401;
    if splits
        && let (Some(sharp), Some(verts)) = (
            attrs::find(&all, Domain::Edge, "sharp_edge").filter(|a| a.kind == Kind::Bool),
            verts,
        )
        && sharp.covers(ne)
        && verts.covers(ne)
    {
        for i in 0..ne {
            if sharp.flag(i) {
                let [a, b] = verts.int2(i);
                sharp_edges.push(pair(a, b));
            }
        }
    } else if ne > 0
        && let Some(s) = Stride::of(file, "MEdge", &["v1", "v2", "flag"])
    {
        let bytes = legacy(file, mesh, "edata", CD_MEDGE, "medge");
        for i in 0..ne.min(bytes.len() / s.size) {
            let at = i * s.size;
            let flag = i64::from(rd_i16(file, bytes, at + s.at("flag")));
            if flag & ME_SHARP != 0 {
                sharp_edges.push(pair(
                    rd_i32(file, bytes, at + s.at("v1")),
                    rd_i32(file, bytes, at + s.at("v2")),
                ));
            }
        }
    }
    sharp_edges.sort_unstable();
    sharp_edges.dedup();
    let smooth_cos = autosmooth.then(|| {
        mesh.f32("smoothresh")
            .unwrap_or(std::f32::consts::FRAC_PI_6)
            .cos()
    });

    Ok(MeshData {
        uv: read_uv(file, mesh, &all, nl),
        color: read_color(file, mesh, &all, nl, nv, &corner_vert),
        positions,
        corner_vert,
        face_start,
        face_len,
        material,
        flat,
        sharp_edges,
        smooth_cos,
    })
}

/// The uv map used for rendering: the default one of 5.x, else the active render layer.
fn read_uv(file: &File, mesh: &Rec, all: &[Attr], nl: usize) -> Vec<[f32; 2]> {
    let named = ["default_uv_map_attribute", "active_uv_map_attribute"]
        .into_iter()
        .filter_map(|n| mesh.pointed_string(n))
        .find(|n| !n.is_empty());
    let maps: Vec<&Attr> = all
        .iter()
        .filter(|a| {
            a.domain == Domain::Corner && a.kind == Kind::Float2 && !a.name.starts_with('.')
        })
        .collect();
    let chosen = named
        .and_then(|n| maps.iter().find(|a| a.name == n))
        .or_else(|| maps.first());
    if let Some(a) = chosen
        && a.covers(nl)
    {
        return (0..nl).map(|i| a.float2(i)).collect();
    }
    // The legacy uv layers.
    let (Some(cd), Some(s)) = (mesh.sub("ldata"), Stride::of(file, "MLoopUV", &["uv"])) else {
        return Vec::new();
    };
    let layers: Vec<Layer> = attrs::layers(file, cd)
        .into_iter()
        .filter(|l| l.ty == CD_MLOOPUV)
        .collect();
    let pick = layers
        .first()
        .map_or(0, |l| usize::try_from(l.active_render).unwrap_or(0));
    let Some(layer) = layers.get(pick).or(layers.first()) else {
        return Vec::new();
    };
    if layer.data.len() < nl * s.size {
        return Vec::new();
    }
    (0..nl)
        .map(|i| {
            let at = i * s.size + s.at("uv");
            [
                rd_f32(file, layer.data, at),
                rd_f32(file, layer.data, at + 4),
            ]
        })
        .collect()
}

/// The colour attribute Blender shows by default, spread to the corners.
fn read_color(
    file: &File,
    mesh: &Rec,
    all: &[Attr],
    nl: usize,
    nv: usize,
    corner_vert: &[u32],
) -> Vec<[u8; 4]> {
    let colors: Vec<&Attr> = all
        .iter()
        .filter(|a| {
            matches!(a.kind, Kind::ByteColor | Kind::FloatColor)
                && matches!(a.domain, Domain::Point | Domain::Corner)
        })
        .collect();
    let named = ["default_color_attribute", "active_color_attribute"]
        .into_iter()
        .filter_map(|n| mesh.pointed_string(n))
        .find(|n| !n.is_empty());
    let chosen = named
        .and_then(|n| colors.iter().find(|a| a.name == n))
        .or_else(|| colors.first());
    let _ = file;
    let Some(a) = chosen else {
        return Vec::new();
    };
    match a.domain {
        Domain::Corner if a.covers(nl) => (0..nl).map(|i| a.color(i)).collect(),
        Domain::Point if a.covers(nv) => corner_vert.iter().map(|&v| a.color(v as usize)).collect(),
        _ => Vec::new(),
    }
}
