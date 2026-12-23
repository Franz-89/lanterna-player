//! `KHR_draco_mesh_compression`: the indices and attributes of a primitive come from one Draco
//! stream instead of from its accessors.
//!
//! Every placed primitive that has the extension is decoded once, in parallel, before the accessors
//! are read. What comes out replaces the data of the accessors the extension serves (positions,
//! normals, UV set 0, `COLOR_0` and the indices), in the type each accessor declares, so the rest of
//! the loader reads them like any other accessor.
//!
//! The decoder is not ours: the sizes it may produce are limited, stream by stream, to what the
//! accessors of its primitive declare (and all streams together to one cap), the point and face
//! counts it returns must equal what the accessors declare, each attribute must have the type the
//! accessor declares, and a panic inside it is caught. A `TRIANGLE_STRIP` primitive is served as
//! the triangle list of the decoded faces.
//! A primitive whose stream fails to decode uses its plain accessors when it has them (the extension
//! allows a fallback), and otherwise the file is refused as damaged.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use ::gltf::json::accessor::ComponentType;
use ::gltf::json::mesh::{Mode, Semantic};
use ::gltf::json::validation::Checked;
use ::gltf::json::{self, Index};
use draco_core::{DataType, DecodeLimits, DecoderBuffer, Mesh, MeshDecoder};
use rayon::prelude::*;
use serde_json::Value;

use super::super::error::ModelError;
use super::accessor::{Ctx, bad, comp_size};
use super::{MAX_INDICES, MAX_VERTICES};

const EXTENSION: &str = "KHR_draco_mesh_compression";
/// What all streams together may decode to, counted from the sizes the accessors declare.
const MAX_DECODED_BYTES: u64 = 1 << 30;
/// Room a stream may take beyond the sizes its accessors declare: the decoder keeps attribute
/// values in its own coding next to the output.
const DECODER_SLACK: u64 = 1 << 20;

/// The extension object of a primitive, if it has one.
fn extension(prim: &json::mesh::Primitive) -> Option<&Value> {
    prim.extensions.as_ref()?.others.get(EXTENSION)
}

/// Every accessor of a primitive with the extension that the stream can serve. Their counts are
/// declared by the file and checked against the stream; they have no buffer view of their own.
pub(super) fn served_accessors(root: &json::Root) -> HashSet<usize> {
    let mut served = HashSet::new();
    for prim in root.meshes.iter().flat_map(|m| &m.primitives) {
        if let Some(ext) = extension(prim) {
            let ids = ext.get("attributes").and_then(Value::as_object);
            served.extend(prim.indices.map(|i| i.value()));
            served.extend(
                prim.attributes
                    .iter()
                    .filter(|(s, _)| {
                        matches!(s, Checked::Valid(s) if used(s)
                            && ids.is_some_and(|ids| ids.contains_key(&s.to_string())))
                    })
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
    /// The primitive is a strip: its indices are served as the triangle list of the faces.
    strip: bool,
    /// Every accessor above has a buffer view to read instead.
    has_fallback: bool,
    /// What the accessors declare: the most points and faces the stream may have, and the bytes
    /// they add up to (all of the primitive's attributes, which the stream also carries).
    max_points: u64,
    max_faces: u64,
    declared_bytes: u64,
}

fn stream<'a>(
    ctx: &'a Ctx,
    prim: &json::mesh::Primitive,
) -> Result<Option<Stream<'a>>, ModelError> {
    let Some(ext) = extension(prim) else {
        return Ok(None);
    };
    let strip = match prim.mode {
        Checked::Valid(Mode::Triangles) => false,
        Checked::Valid(Mode::TriangleStrip) => true,
        _ => return Ok(None),
    };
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
        if let Some(id) = ids.get(&semantic.to_string()) {
            let id = id
                .as_u64()
                .and_then(|id| u32::try_from(id).ok())
                .ok_or_else(|| bad("a Draco attribute id is not a 32-bit number"))?;
            attributes.push((accessor.value(), id));
        }
    }
    let (mut max_points, mut declared_bytes) = (0u64, 0u64);
    for accessor in prim.attributes.values() {
        if let Some(a) = ctx.root.accessors.get(accessor.value()) {
            max_points = max_points.max(a.count.0);
            declared_bytes = declared_bytes.saturating_add(declared_size(a));
        }
    }
    let index_accessor = prim.indices.and_then(|i| ctx.root.accessors.get(i.value()));
    let index_count = index_accessor.map_or(max_points, |a| a.count.0);
    declared_bytes = declared_bytes.saturating_add(index_accessor.map_or(0, declared_size));
    // A list has a third of its indices in faces; a strip one less than its indices (two fewer
    // corners), and the faces of a strip primitive are what the stream decodes to.
    let max_faces = if strip {
        index_count.saturating_sub(2)
    } else {
        index_count / 3
    };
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
        strip,
        has_fallback,
        max_points: max_points.min(MAX_VERTICES as u64),
        max_faces: max_faces.min((MAX_INDICES / 3) as u64),
        declared_bytes,
    }))
}

/// The bytes an accessor declares: its count times the size of one element.
fn declared_size(a: &json::Accessor) -> u64 {
    let ncomp = match a.type_ {
        Checked::Valid(json::accessor::Type::Scalar) => 1,
        Checked::Valid(json::accessor::Type::Vec2) => 2,
        Checked::Valid(json::accessor::Type::Vec3) => 3,
        Checked::Valid(json::accessor::Type::Vec4) => 4,
        _ => 16,
    };
    let size = match a.component_type {
        Checked::Valid(c) => comp_size(c.0),
        Checked::Invalid => 4,
    };
    a.count.0.saturating_mul(ncomp * size as u64)
}

/// The expanded accessors of every primitive with the extension in `meshes`, by accessor index.
pub(super) fn decode(ctx: &Ctx, meshes: &[usize]) -> Result<Decoded, ModelError> {
    let mut streams = Vec::new();
    for &mesh in meshes {
        for prim in &ctx.root.meshes[mesh].primitives {
            streams.extend(stream(ctx, prim)?);
        }
    }
    let mut accessors = std::collections::HashMap::new();
    let mut lists = HashSet::new();
    // Most files have no stream: nothing to start.
    if streams.is_empty() {
        return Ok(Decoded { accessors, lists });
    }
    let declared = streams
        .iter()
        .fold(0u64, |sum, s| sum.saturating_add(s.declared_bytes));
    if declared > MAX_DECODED_BYTES {
        return Err(bad("the Draco streams decode to more than 1 GiB"));
    }
    let results: Vec<_> = streams
        .par_iter()
        .map(|s| contained(|| decode_stream(ctx, s)))
        .collect();
    for (stream, result) in streams.iter().zip(results) {
        match result {
            Ok(done) => {
                accessors.extend(done);
                if stream.strip {
                    lists.extend(stream.indices);
                }
            }
            Err(_) if stream.has_fallback => {}
            Err(why) => return Err(bad(format!("the Draco data of a mesh is damaged: {why}"))),
        }
    }
    Ok(Decoded { accessors, lists })
}

/// What the streams decoded to.
pub(super) struct Decoded {
    /// The accessors the streams serve, by index, with their elements.
    pub accessors: std::collections::HashMap<usize, Vec<u8>>,
    /// Index accessors that now hold a triangle list although their primitive says strip.
    pub lists: HashSet<usize>,
}

/// Runs a decoder that is not ours: a panic inside it (a bug a damaged stream reached) becomes the
/// error of this one stream.
pub(super) fn contained<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| Err("the decoder failed".into()))
}

fn decode_stream(ctx: &Ctx, stream: &Stream) -> Result<Vec<(usize, Vec<u8>)>, String> {
    let mut limits = DecodeLimits::default();
    limits.max_points = stream.max_points;
    limits.max_faces = stream.max_faces;
    limits.max_decoded_bytes = stream.declared_bytes.saturating_mul(2) + DECODER_SLACK;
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
        // Not `attribute_by_unique_id`: it indexes with the id and panics on one the stream lacks.
        let attribute = (0..mesh.num_attributes())
            .map(|i| mesh.attribute(i))
            .find(|a| a.unique_id() == id)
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
        if !same_type(
            attribute.data_type(),
            attribute.normalized(),
            ctype.0,
            a.normalized,
        ) {
            return Err("an attribute has another type than its accessor".into());
        }
        if count > 0 && attribute.buffer().data().is_empty() {
            return Err("an attribute has no values".into());
        }
        let values = attribute.read_f32s(count, ncomp);
        out.push((index, pack(&values, ctype.0)?));
    }
    if let Some(index) = stream.indices {
        let a = accessor(index);
        let count = usize::try_from(a.count.0).map_err(|_| "a count is too large")?;
        let faces = mesh.num_faces();
        let fits = if stream.strip {
            faces <= count.saturating_sub(2)
        } else {
            count == faces * 3
        };
        if !fits {
            return Err(format!(
                "the stream has {faces} faces where an accessor has {count} indices"
            ));
        }
        let Checked::Valid(ctype) = a.component_type else {
            return Err("an accessor has an unknown component type".into());
        };
        out.push((index, pack_indices(mesh.faces(), ctype.0)?));
    }
    Ok(out)
}

/// True when the stream stores an attribute in the type its accessor declares: floats as floats,
/// integers as the same integers with the same `normalized` flag. Wider integers do not survive
/// the `f32` the decoder hands over, so they are refused.
fn same_type(
    data: DataType,
    normalized: bool,
    ctype: ComponentType,
    accessor_normalized: bool,
) -> bool {
    match (data, ctype) {
        (DataType::Float32, ComponentType::F32) => true,
        (DataType::Int8, ComponentType::I8)
        | (DataType::Uint8, ComponentType::U8)
        | (DataType::Int16, ComponentType::I16)
        | (DataType::Uint16, ComponentType::U16) => normalized == accessor_normalized,
        _ => false,
    }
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
