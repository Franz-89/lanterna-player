//! `KHR_draco_mesh_compression`: the indices and attributes of a primitive come from one Draco
//! stream instead of from its accessors.
//!
//! Every placed primitive that has the extension is decoded once, in parallel, before the accessors
//! are read. What comes out replaces the data of the accessors the extension serves (positions,
//! normals, UV set 0, `COLOR_0` and the indices), in the type each accessor declares, so the rest of
//! the loader reads them like any other accessor.
//!
//! The decoder is not ours: the sizes it may produce are limited to ours before it starts, the point
//! and face counts it returns must equal what the accessors declare, and a panic inside it is caught.
//! A primitive whose stream fails to decode uses its plain accessors when it has them (the extension
//! allows a fallback), and otherwise the file is refused as damaged.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use ::gltf::json::accessor::ComponentType;
use ::gltf::json::mesh::{Mode, Semantic};
use ::gltf::json::validation::Checked;
use ::gltf::json::{self, Index};
use draco_core::{DecodeLimits, DecoderBuffer, Mesh, MeshDecoder};
use rayon::prelude::*;
use serde_json::Value;

use super::super::error::ModelError;
use super::accessor::{Ctx, bad, comp_size};
use super::{MAX_INDICES, MAX_VERTICES};

const EXTENSION: &str = "KHR_draco_mesh_compression";
/// What one stream may take as decoded attribute values: the limit that bounds its memory.
const MAX_DECODED_BYTES: u64 = 1 << 30;

/// The extension object of a primitive, if it has one.
fn extension(prim: &json::mesh::Primitive) -> Option<&Value> {
    prim.extensions.as_ref()?.others.get(EXTENSION)
}

/// Every accessor of a primitive with the extension that the stream can serve. Their counts are
/// declared by the file and checked against the stream; they have no buffer view of their own.
pub(super) fn served_accessors(root: &json::Root) -> HashSet<usize> {
    let mut served = HashSet::new();
    for prim in root.meshes.iter().flat_map(|m| &m.primitives) {
        if extension(prim).is_some() {
            served.extend(prim.indices.map(|i| i.value()));
            served.extend(
                prim.attributes
                    .iter()
                    .filter(|(s, _)| matches!(s, Checked::Valid(s) if used(s)))
                    .map(|(_, a)| a.value()),
            );
        }
    }
    served
}

/// The attributes the loader reads.
fn used(semantic: &Semantic) -> bool {
    matches!(
        semantic,
        Semantic::Positions | Semantic::Normals | Semantic::TexCoords(0) | Semantic::Colors(0)
    )
}

/// One primitive's stream and what it serves.
struct Stream<'a> {
    bytes: &'a [u8],
    /// Accessor and the unique id of its attribute in the stream.
    attributes: Vec<(usize, u32)>,
    indices: Option<usize>,
    /// Every accessor above has a buffer view to read instead.
    has_fallback: bool,
}

fn stream<'a>(
    ctx: &'a Ctx,
    prim: &json::mesh::Primitive,
) -> Result<Option<Stream<'a>>, ModelError> {
    let Some(ext) = extension(prim) else {
        return Ok(None);
    };
    if matches!(prim.mode, Checked::Valid(m) if m != Mode::Triangles) {
        return Ok(None);
    }
    let view = ext
        .get("bufferView")
        .and_then(Value::as_u64)
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| bad("a Draco primitive has no buffer view"))?;
    let (bytes, _) = ctx.view_bytes(Index::new(view as u32))?;
    let ids = ext
        .get("attributes")
        .and_then(Value::as_object)
        .ok_or_else(|| bad("a Draco primitive has no attributes"))?;
    let mut attributes = Vec::new();
    for (semantic, accessor) in &prim.attributes {
        let Checked::Valid(semantic) = semantic else {
            continue;
        };
        if !used(semantic) {
            continue;
        }
        if let Some(id) = ids.get(&semantic.to_string()).and_then(Value::as_u64) {
            attributes.push((accessor.value(), id as u32));
        }
    }
    let indices = prim.indices.map(|i| i.value());
    let has_fallback = attributes.iter().map(|&(a, _)| a).chain(indices).all(|a| {
        ctx.root
            .accessors
            .get(a)
            .is_some_and(|a| a.buffer_view.is_some())
    });
    Ok(Some(Stream {
        bytes,
        attributes,
        indices,
        has_fallback,
    }))
}

/// The expanded accessors of every primitive with the extension in `meshes`, by accessor index.
pub(super) fn decode(
    ctx: &Ctx,
    meshes: &[usize],
) -> Result<std::collections::HashMap<usize, Vec<u8>>, ModelError> {
    let mut streams = Vec::new();
    for &mesh in meshes {
        for prim in &ctx.root.meshes[mesh].primitives {
            streams.extend(stream(ctx, prim)?);
        }
    }
    let results: Vec<_> = streams
        .par_iter()
        .map(|s| {
            catch_unwind(AssertUnwindSafe(|| decode_stream(ctx, s)))
                .unwrap_or_else(|_| Err("the decoder failed".into()))
        })
        .collect();
    let mut accessors = std::collections::HashMap::new();
    for (stream, result) in streams.iter().zip(results) {
        match result {
            Ok(done) => accessors.extend(done),
            Err(_) if stream.has_fallback => {}
            Err(why) => return Err(bad(format!("the Draco data of a mesh is damaged: {why}"))),
        }
    }
    Ok(accessors)
}

fn decode_stream(ctx: &Ctx, stream: &Stream) -> Result<Vec<(usize, Vec<u8>)>, String> {
    let mut limits = DecodeLimits::default();
    limits.max_points = MAX_VERTICES as u64;
    limits.max_faces = (MAX_INDICES / 3) as u64;
    limits.max_decoded_bytes = MAX_DECODED_BYTES;
    let mut buffer = DecoderBuffer::new(stream.bytes).with_limits(limits);
    let mut mesh = Mesh::new();
    MeshDecoder::new()
        .decode(&mut buffer, &mut mesh)
        .map_err(|e| e.to_string())?;
    let accessor = |i: usize| &ctx.root.accessors[i];
    let mut out = Vec::new();
    for &(index, id) in &stream.attributes {
        let a = accessor(index);
        let count = usize::try_from(a.count.0).map_err(|_| "a count is too large")?;
        if count != mesh.num_points() {
            return Err(format!(
                "the stream has {} points where an accessor says {count}",
                mesh.num_points()
            ));
        }
        let attribute = mesh
            .attribute_by_unique_id(id)
            .ok_or("an attribute is missing from the stream")?;
        let Checked::Valid(ctype) = a.component_type else {
            return Err("an accessor has an unknown component type".into());
        };
        let ncomp = match a.type_ {
            Checked::Valid(json::accessor::Type::Scalar) => 1,
            Checked::Valid(json::accessor::Type::Vec2) => 2,
            Checked::Valid(json::accessor::Type::Vec3) => 3,
            Checked::Valid(json::accessor::Type::Vec4) => 4,
            _ => return Err("an attribute accessor is not a vector".into()),
        };
        if usize::from(attribute.num_components()) != ncomp {
            return Err("an attribute has another number of components".into());
        }
        let values = attribute.read_f32s(count, ncomp);
        out.push((index, pack(&values, ctype.0)?));
    }
    if let Some(index) = stream.indices {
        let a = accessor(index);
        let count = usize::try_from(a.count.0).map_err(|_| "a count is too large")?;
        if count != mesh.num_faces() * 3 {
            return Err(format!(
                "the stream has {} faces where an accessor has {count} indices",
                mesh.num_faces()
            ));
        }
        let Checked::Valid(ctype) = a.component_type else {
            return Err("an accessor has an unknown component type".into());
        };
        out.push((index, pack_indices(mesh.faces(), ctype.0)?));
    }
    Ok(out)
}

/// Attribute values as the accessor stores them: the stream gives numbers, rounded to the integer
/// types and kept as they are for `f32`.
fn pack(values: &[f32], ctype: ComponentType) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(values.len() * comp_size(ctype));
    for &v in values {
        match ctype {
            ComponentType::F32 => out.extend_from_slice(&v.to_le_bytes()),
            ComponentType::U8 => out.push(v.round() as u8),
            ComponentType::I8 => out.push(v.round() as i8 as u8),
            ComponentType::U16 => out.extend_from_slice(&(v.round() as u16).to_le_bytes()),
            ComponentType::I16 => out.extend_from_slice(&(v.round() as i16).to_le_bytes()),
            ComponentType::U32 => out.extend_from_slice(&(v.round() as u32).to_le_bytes()),
        }
    }
    Ok(out)
}

/// The triangle corners as the indices accessor stores them.
fn pack_indices(faces: &[draco_core::mesh::Face], ctype: ComponentType) -> Result<Vec<u8>, String> {
    let corners = faces.iter().flatten().map(|p| p.0);
    let mut out = Vec::with_capacity(faces.len() * 3 * comp_size(ctype));
    for i in corners {
        match ctype {
            ComponentType::U8 => out.push(u8::try_from(i).map_err(|_| "an index is too large")?),
            ComponentType::U16 => out.extend_from_slice(
                &u16::try_from(i)
                    .map_err(|_| "an index is too large")?
                    .to_le_bytes(),
            ),
            ComponentType::U32 => out.extend_from_slice(&i.to_le_bytes()),
            _ => return Err("indices must be unsigned integers".into()),
        }
    }
    Ok(out)
}
