//! `KHR_draco_mesh_compression`, with streams made by encoding small meshes of our own.

use draco_core::{
    DataType, EncoderBuffer, EncoderOptions, FaceIndex, GeometryAttributeType, Mesh, MeshEncoder,
    PointAttribute,
};
use serde_json::{Value, json};

use super::super::super::ModelFormat;
use super::super::super::robustness::shake;
use super::super::super::scene::Scene;
use super::{Doc, F32, TRI, U8, U16, U32, parse};
use crate::model3d::ModelError;

/// A bumpy grid with normals and uvs: the plain data of the mesh.
struct Grid {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    faces: Vec<[u32; 3]>,
}

fn grid() -> Grid {
    grid_of(16)
}

fn grid_of(side: usize) -> Grid {
    let mut g = Grid {
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        faces: Vec::new(),
    };
    for y in 0..side {
        for x in 0..side {
            let (fx, fy) = (x as f32 / (side - 1) as f32, y as f32 / (side - 1) as f32);
            let z = (fx * 6.0).sin() * (fy * 6.0).cos() * 0.25;
            g.positions.push([fx, fy, z]);
            let (dx, dy) = (
                1.5 * (fx * 6.0).cos() * (fy * 6.0).cos(),
                -1.5 * (fx * 6.0).sin() * (fy * 6.0).sin(),
            );
            let len = (dx * dx + dy * dy + 1.0).sqrt();
            g.normals.push([-dx / len, -dy / len, 1.0 / len]);
            g.uvs.push([fx, 1.0 - fy]);
        }
    }
    for y in 0..side as u32 - 1 {
        for x in 0..side as u32 - 1 {
            let tl = y * side as u32 + x;
            let (tr, bl) = (tl + 1, tl + side as u32);
            g.faces.push([tl, bl, tr]);
            g.faces.push([tr, bl, bl + 1]);
        }
    }
    g
}

fn attribute(
    kind: GeometryAttributeType,
    ty: DataType,
    comps: u8,
    normalized: bool,
    data: &[u8],
) -> PointAttribute {
    let width = comps as usize * ty.byte_length();
    let mut a = PointAttribute::new();
    a.init(kind, comps, ty, normalized, data.len() / width);
    a.buffer_mut().write(0, data);
    a
}

fn f32s<const N: usize>(v: &[[f32; N]]) -> Vec<u8> {
    v.iter().flatten().flat_map(|x| x.to_le_bytes()).collect()
}

/// The Draco stream of `g` (positions, normals and uvs, attribute ids 0 to 2).
fn stream(g: &Grid, bits: i32) -> Vec<u8> {
    stream_with(g, bits, false)
}

/// With `u16_uvs` the uvs are 16-bit normalised integers (what KHR_mesh_quantization writes).
fn stream_with(g: &Grid, bits: i32, u16_uvs: bool) -> Vec<u8> {
    let mut mesh = Mesh::new();
    mesh.add_attribute(attribute(
        GeometryAttributeType::Position,
        DataType::Float32,
        3,
        false,
        &f32s(&g.positions),
    ));
    mesh.add_attribute(attribute(
        GeometryAttributeType::Normal,
        DataType::Float32,
        3,
        false,
        &f32s(&g.normals),
    ));
    mesh.add_attribute(if u16_uvs {
        let packed: Vec<u8> = g
            .uvs
            .iter()
            .flatten()
            .flat_map(|v| ((v * 65535.0).round() as u16).to_le_bytes())
            .collect();
        attribute(
            GeometryAttributeType::TexCoord,
            DataType::Uint16,
            2,
            true,
            &packed,
        )
    } else {
        attribute(
            GeometryAttributeType::TexCoord,
            DataType::Float32,
            2,
            false,
            &f32s(&g.uvs),
        )
    });
    mesh.set_num_faces(g.faces.len());
    for (i, f) in g.faces.iter().enumerate() {
        mesh.set_face(FaceIndex(i as u32), [f[0].into(), f[1].into(), f[2].into()]);
    }
    let mut options = EncoderOptions::new();
    options.set_global_int("encoding_speed", 5);
    options.set_global_int("decoding_speed", 5);
    options.set_attribute_int(0, "quantization_bits", bits);
    options.set_attribute_int(1, "quantization_bits", 10);
    options.set_attribute_int(2, "quantization_bits", 14);
    let mut encoder = MeshEncoder::new();
    encoder.set_mesh(mesh);
    let mut out = EncoderBuffer::new();
    encoder.encode(&options, &mut out).unwrap();
    out.data().to_vec()
}

/// A glTF with one Draco primitive of the grid. `points` and `corners` are what the accessors
/// declare; `index_type` is the type of the indices accessor.
fn gltf(stream: &[u8], points: usize, corners: usize, index_type: u32, rest: Value) -> Vec<u8> {
    let mut d = Doc::default();
    let view = d.view(stream, None);
    let position = d.accessor(None, F32, points, "VEC3", false);
    let normal = d.accessor(None, F32, points, "VEC3", false);
    let uv = d.accessor(None, F32, points, "VEC2", false);
    let indices = d.accessor(None, index_type, corners, "SCALAR", false);
    let mut doc = json!({
        "extensionsUsed": ["KHR_draco_mesh_compression"],
        "extensionsRequired": ["KHR_draco_mesh_compression"],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": position, "NORMAL": normal, "TEXCOORD_0": uv},
            "indices": indices,
            "extensions": {"KHR_draco_mesh_compression": {
                "bufferView": view,
                "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}
            }}
        }]}],
        "nodes": [{"mesh": 0}],
    });
    for (k, v) in rest.as_object().into_iter().flatten() {
        doc[k] = v.clone();
    }
    d.gltf(doc)
}

fn load(g: &Grid, bits: i32, index_type: u32) -> Scene {
    let n = g.positions.len();
    parse(&gltf(
        &stream(g, bits),
        n,
        g.faces.len() * 3,
        index_type,
        json!({}),
    ))
    .unwrap()
}

/// Every triangle of `s` as its three corner positions.
fn triangles(s: &Scene) -> Vec<[[f32; 3]; 3]> {
    s.indices
        .chunks(3)
        .map(|t| [0, 1, 2].map(|k| s.vertices[t[k] as usize].position))
        .collect()
}

fn same(a: [f32; 3], b: [f32; 3], tolerance: f32) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}

/// Whether the triangle is among `all`, with any corner first, within `tolerance`.
fn has(all: &[[[f32; 3]; 3]], t: &[[f32; 3]; 3], tolerance: f32) -> bool {
    all.iter()
        .any(|o| (0..3).any(|r| (0..3).all(|k| same(o[(k + r) % 3], t[k], tolerance))))
}

#[test]
fn a_draco_mesh_has_the_triangles_and_attributes_of_the_original() {
    let g = grid();
    let s = load(&g, 16, U16);
    assert_eq!(s.triangle_count(), g.faces.len());
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    let original: Vec<[[f32; 3]; 3]> = g
        .faces
        .iter()
        .map(|f| f.map(|i| g.positions[i as usize]))
        .collect();
    for t in triangles(&s) {
        assert!(has(&original, &t, 2e-4), "{t:?} is not in the original");
    }
    // The normals come from the file (decoded, unit length) and the uvs are kept.
    for v in &s.vertices {
        let len: f32 = v.normal.iter().map(|c| c * c).sum::<f32>().sqrt();
        assert!((len - 1.0).abs() < 0.02, "{:?}", v.normal);
        assert!((0.0..=1.0).contains(&v.uv[0]) && (0.0..=1.0).contains(&v.uv[1]));
    }
    assert!(s.bounds.max[0] > 0.99 && s.bounds.min[0] < 0.01);
}

#[test]
fn the_indices_accessor_may_be_any_unsigned_type() {
    let g = grid();
    for ty in [U8, U16, U32] {
        let n = g.positions.len();
        let result = parse(&gltf(&stream(&g, 14), n, g.faces.len() * 3, ty, json!({})));
        assert_eq!(result.unwrap().triangle_count(), g.faces.len(), "{ty}");
    }
}

#[test]
fn counts_that_disagree_with_the_stream_refuse_the_file_without_a_fallback() {
    let g = grid();
    let n = g.positions.len();
    let bytes = stream(&g, 14);
    for (points, corners) in [
        (n + 1, g.faces.len() * 3),
        (n, g.faces.len() * 3 + 3),
        (n - 1, g.faces.len() * 3),
    ] {
        let result = parse(&gltf(&bytes, points, corners, U16, json!({})));
        assert!(
            matches!(&result, Err(ModelError::Malformed(m)) if m.contains("Draco")),
            "{points} {corners}: {result:?}"
        );
    }
}

#[test]
fn a_damaged_stream_uses_the_plain_accessors_when_there_are_some() {
    // The same primitive with accessors that have data: what a file written for readers that do not
    // know the extension looks like.
    let mut d = Doc::default();
    let view = d.view(b"this is not a Draco stream", None);
    let p = d.floats(&TRI, "VEC3");
    let i = d.indices16(&[0, 1, 2]);
    let bytes = d.gltf(json!({
        "extensionsUsed": ["KHR_draco_mesh_compression"],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": p}, "indices": i,
            "extensions": {"KHR_draco_mesh_compression": {"bufferView": view, "attributes": {"POSITION": 0}}}
        }]}],
        "nodes": [{"mesh": 0}],
    }));
    let s = parse(&bytes).unwrap();
    assert_eq!(s.triangle_count(), 1);
    assert_eq!(s.vertices.len(), 3);
}

#[test]
fn garbage_and_cut_streams_are_damage_not_panics() {
    let g = grid();
    let n = g.positions.len();
    let good = stream(&g, 14);
    for cut in (0..good.len()).step_by(7) {
        let result = parse(&gltf(&good[..cut], n, g.faces.len() * 3, U16, json!({})));
        assert!(result.is_err(), "cut at {cut}");
    }
    let mut noise = good.clone();
    for (i, b) in noise.iter_mut().enumerate().skip(12) {
        *b = (i as u8).wrapping_mul(97) ^ 0x5A;
    }
    assert!(parse(&gltf(&noise, n, g.faces.len() * 3, U16, json!({}))).is_err());
}

#[test]
fn a_huge_declared_count_is_refused_before_anything_is_decoded() {
    let g = grid();
    let result = parse(&gltf(&stream(&g, 14), 1 << 25, 3 << 20, U32, json!({})));
    assert!(
        matches!(result, Err(ModelError::Malformed(_))),
        "{result:?}"
    );
}

#[test]
fn draco_works_with_quantized_attributes() {
    // The uvs are 16-bit normalised integers in the stream and in their accessor.
    let g = grid();
    let n = g.positions.len();
    let bytes = stream_with(&g, 14, true);
    let mut d = Doc::default();
    let view = d.view(&bytes, None);
    let position = d.accessor(None, F32, n, "VEC3", false);
    let normal = d.accessor(None, F32, n, "VEC3", false);
    let uv = d.accessor(None, U16, n, "VEC2", true);
    let indices = d.accessor(None, U16, g.faces.len() * 3, "SCALAR", false);
    let doc = json!({
        "extensionsRequired": ["KHR_draco_mesh_compression", "KHR_mesh_quantization"],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": position, "NORMAL": normal, "TEXCOORD_0": uv},
            "indices": indices,
            "extensions": {"KHR_draco_mesh_compression": {
                "bufferView": view, "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}
            }}
        }]}],
        "nodes": [{"mesh": 0}],
    });
    let s = parse(&d.gltf(doc)).unwrap();
    assert_eq!(s.triangle_count(), g.faces.len());
    // Every vertex has the uv of its place in the grid.
    for v in &s.vertices {
        let want = [v.position[0], 1.0 - v.position[1]];
        assert!(
            (v.uv[0] - want[0]).abs() < 1e-3 && (v.uv[1] - want[1]).abs() < 1e-3,
            "{:?} {:?}",
            v.position,
            v.uv
        );
    }
}

#[test]
fn a_strip_primitive_gets_the_triangles_of_the_decoded_faces() {
    let g = grid();
    let n = g.positions.len();
    // A strip of F + 2 indices makes F triangles; the stream holds the faces of the mesh.
    let plain = gltf(&stream(&g, 14), n, g.faces.len() + 2, U16, json!({}));
    let text = String::from_utf8(plain).unwrap();
    let strip = text.replacen("\"indices\":", "\"mode\":5,\"indices\":", 1);
    assert_ne!(strip, text);
    let s = parse(strip.as_bytes()).unwrap();
    assert_eq!(s.triangle_count(), g.faces.len());
    let corners: Vec<_> = triangles(&s);
    for f in &g.faces {
        let t = f.map(|i| g.positions[i as usize]);
        assert!(has(&corners, &t, 2e-3), "{f:?}");
    }
    // More faces than a strip of that length can have is damage.
    let short = gltf(&stream(&g, 14), n, g.faces.len() / 2, U16, json!({}));
    let short =
        String::from_utf8(short)
            .unwrap()
            .replacen("\"indices\":", "\"mode\":5,\"indices\":", 1);
    assert!(matches!(
        parse(short.as_bytes()),
        Err(ModelError::Malformed(m)) if m.contains("Draco")
    ));
}

/// The grid with uvs as 16-bit normalised integers in the stream but a float uv accessor, or the
/// other way round.
#[test]
fn an_attribute_of_another_type_than_its_accessor_is_damage() {
    let g = grid();
    let n = g.positions.len();
    let corners = g.faces.len() * 3;
    for (u16_stream, uv_type, normalized) in
        [(true, F32, false), (false, U16, true), (true, U16, false)]
    {
        let bytes = stream_with(&g, 14, u16_stream);
        let mut d = Doc::default();
        let view = d.view(&bytes, None);
        let position = d.accessor(None, F32, n, "VEC3", false);
        let normal = d.accessor(None, F32, n, "VEC3", false);
        let uv = d.accessor(None, uv_type, n, "VEC2", normalized);
        let indices = d.accessor(None, U16, corners, "SCALAR", false);
        let doc = json!({
            "extensionsRequired": ["KHR_draco_mesh_compression", "KHR_mesh_quantization"],
            "meshes": [{"primitives": [{
                "attributes": {"POSITION": position, "NORMAL": normal, "TEXCOORD_0": uv},
                "indices": indices,
                "extensions": {"KHR_draco_mesh_compression": {
                    "bufferView": view, "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}
                }}
            }]}],
            "nodes": [{"mesh": 0}],
        });
        let result = parse(&d.gltf(doc));
        assert!(
            matches!(&result, Err(ModelError::Malformed(m)) if m.contains("Draco")),
            "{u16_stream} {uv_type} {normalized}: {result:?}"
        );
    }
}

#[test]
fn attribute_ids_that_are_not_in_the_stream_are_damage() {
    let g = grid();
    let (n, corners) = (g.positions.len(), g.faces.len() * 3);
    let bytes = stream(&g, 14);
    // Absent from the stream, and not a 32-bit number (it would wrap onto attribute 0).
    for id in [9u64, (1 << 32) + 1, 1 << 40] {
        let text = String::from_utf8(gltf(&bytes, n, corners, U16, json!({}))).unwrap();
        // The extension's attribute map is the second one that says NORMAL: 1.
        let at = text.rfind("\"NORMAL\":1").unwrap();
        let wrong = format!("{}\"NORMAL\":{id}{}", &text[..at], &text[at + 10..]);
        assert_ne!(wrong, text);
        let result = parse(wrong.as_bytes());
        assert!(
            matches!(&result, Err(ModelError::Malformed(m)) if m.contains("Draco") || m.contains("id")),
            "{id}: {result:?}"
        );
    }
}

#[test]
fn the_declared_sizes_of_all_attributes_are_capped_together() {
    let g = grid();
    let (n, corners) = (g.positions.len(), g.faces.len() * 3);
    let text = String::from_utf8(gltf(&stream(&g, 14), n, corners, U16, json!({}))).unwrap();
    // Twenty more texture coordinate sets of 64 MiB each, which the stream could carry.
    let mut doc: Value = serde_json::from_str(&text).unwrap();
    let mut accessors = doc["accessors"].as_array().unwrap().clone();
    for k in 0..20 {
        accessors.push(json!({"componentType": F32, "count": 1 << 22, "type": "VEC4"}));
        let at = accessors.len() - 1;
        doc["meshes"][0]["primitives"][0]["attributes"][format!("TEXCOORD_{}", k + 1)] = json!(at);
    }
    doc["accessors"] = Value::Array(accessors);
    let result = parse(doc.to_string().as_bytes());
    assert!(
        matches!(&result, Err(ModelError::Malformed(m)) if m.contains("1 GiB")),
        "{result:?}"
    );
}

#[test]
fn a_panic_in_the_decoder_is_an_error_of_that_stream() {
    let result: Result<(), String> = super::super::draco::contained(|| panic!("a decoder bug"));
    assert_eq!(result, Err("the decoder failed".to_string()));
    assert_eq!(super::super::draco::contained(|| Ok::<_, String>(3)), Ok(3));
}

#[test]
fn a_draco_file_survives_damage() {
    let g = grid_of(5);
    let (n, corners) = (g.positions.len(), g.faces.len() * 3);
    let bytes = stream(&g, 12);
    shake(
        "draco gltf",
        &gltf(&bytes, n, corners, U16, json!({})),
        ModelFormat::Gltf,
        None,
    );
    // The same stream as the BIN chunk of a .glb: the mutations reach it byte by byte.
    let mut d = Doc::default();
    let view = d.view(&bytes, None);
    let position = d.accessor(None, F32, n, "VEC3", false);
    let indices = d.accessor(None, U16, corners, "SCALAR", false);
    let glb = d.glb(json!({
        "extensionsRequired": ["KHR_draco_mesh_compression"],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": position}, "indices": indices,
            "extensions": {"KHR_draco_mesh_compression": {"bufferView": view, "attributes": {"POSITION": 0}}}
        }]}],
        "nodes": [{"mesh": 0}],
    }));
    shake("draco glb", &glb, ModelFormat::Glb, None);
}
