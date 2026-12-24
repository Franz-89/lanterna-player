use serde_json::{Value, json};

use super::super::scene::{AlphaMode, Slot, TextureRole, TextureSource, Warning, Wrap};
use super::super::{ModelError, ModelFormat, Scene, load, load_bytes};

mod draco;
mod ktx2;
mod meshopt;
mod webp;

const F32: u32 = 5126;
const U8: u32 = 5121;
const I8: u32 = 5120;
const U16: u32 = 5123;
const I16: u32 = 5122;
const U32: u32 = 5125;

/// The embedded images of a texture source, best first (a choice lists several).
fn embedded(source: &crate::model3d::TextureSource) -> Vec<Vec<u8>> {
    use crate::model3d::TextureSource;
    match source {
        TextureSource::Embedded { bytes, .. } => vec![bytes.to_vec()],
        TextureSource::Choice(all) => all.iter().flat_map(embedded).collect(),
        TextureSource::File(_) | TextureSource::Combined(_) => Vec::new(),
    }
}

fn base64(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for k in 0..=chunk.len() {
            out.push(A[(n >> (18 - 6 * k) & 63) as usize] as char);
        }
        for _ in chunk.len() + 1..4 {
            out.push('=');
        }
    }
    out
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn u16_bytes(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// A glTF document under construction: one buffer, views and accessors added in order.
#[derive(Default)]
struct Doc {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Doc {
    fn view(&mut self, data: &[u8], stride: Option<usize>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let mut v = json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": data.len()});
        if let Some(s) = stride {
            v["byteStride"] = json!(s);
        }
        self.bin.extend_from_slice(data);
        self.views.push(v);
        self.views.len() - 1
    }

    fn accessor(
        &mut self,
        view: Option<usize>,
        ctype: u32,
        count: usize,
        ty: &str,
        normalized: bool,
    ) -> usize {
        let mut a = json!({"componentType": ctype, "count": count, "type": ty});
        if let Some(v) = view {
            a["bufferView"] = json!(v);
        }
        if normalized {
            a["normalized"] = json!(true);
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }

    fn floats(&mut self, v: &[f32], ty: &str) -> usize {
        let n = match ty {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            _ => 4,
        };
        let view = self.view(&f32_bytes(v), None);
        self.accessor(Some(view), F32, v.len() / n, ty, false)
    }

    fn indices16(&mut self, v: &[u16]) -> usize {
        let view = self.view(&u16_bytes(v), None);
        self.accessor(Some(view), U16, v.len(), "SCALAR", false)
    }

    fn finish(mut self, mut rest: Value, uri: Option<String>) -> (Value, Vec<u8>) {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let mut buffer = json!({"byteLength": self.bin.len()});
        if let Some(u) = uri {
            buffer["uri"] = json!(u);
        }
        rest["asset"] = json!({"version": "2.0"});
        rest["buffers"] = json!([buffer]);
        rest["bufferViews"] = json!(self.views);
        rest["accessors"] = json!(self.accessors);
        (rest, self.bin)
    }

    /// A `.gltf` with the buffer as a data URI.
    fn gltf(mut self, rest: Value) -> Vec<u8> {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let bin = self.bin.clone();
        let (doc, _) = self.finish(
            rest,
            Some(format!(
                "data:application/octet-stream;base64,{}",
                base64(&bin)
            )),
        );
        serde_json::to_vec(&doc).unwrap()
    }

    /// A `.glb` with the buffer as the BIN chunk.
    fn glb(self, rest: Value) -> Vec<u8> {
        let (doc, bin) = self.finish(rest, None);
        glb_bytes(&serde_json::to_vec(&doc).unwrap(), &bin)
    }
}

fn glb_bytes(json: &[u8], bin: &[u8]) -> Vec<u8> {
    let mut json = json.to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = b"glTF".to_vec();
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(bin);
    out
}

fn parse(bytes: &[u8]) -> Result<Scene, ModelError> {
    load_bytes(bytes, ModelFormat::Gltf, None)
}

const TRI: [f32; 9] = [0., 0., 0., 1., 0., 0., 0., 1., 0.];

/// One mesh with one triangle primitive and the attributes `attrs`, placed by one node.
fn single(doc: Doc, attrs: Value, indices: Option<usize>, node: Value, extra: Value) -> Vec<u8> {
    let mut node = node;
    node["mesh"] = json!(0);
    let mut prim = json!({"attributes": attrs});
    if let Some(i) = indices {
        prim["indices"] = json!(i);
    }
    let mut rest = json!({
        "meshes": [{"primitives": [prim]}],
        "nodes": [node],
        "scenes": [{"nodes": [0]}],
        "scene": 0,
    });
    for (k, v) in extra.as_object().into_iter().flatten() {
        rest[k] = v.clone();
    }
    doc.gltf(rest)
}

fn position(s: &Scene, corner: usize) -> [f32; 3] {
    s.vertices[s.indices[corner] as usize].position
}

fn face_normal(s: &Scene, tri: usize) -> [f32; 3] {
    let p: Vec<[f32; 3]> = (0..3).map(|k| position(s, tri * 3 + k)).collect();
    let (a, b) = (
        [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]],
        [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]],
    );
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn near(a: [f32; 3], b: [f32; 3]) {
    assert!(
        a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-4),
        "{a:?} != {b:?}"
    );
}

#[test]
fn an_indexed_triangle_loads_with_generated_normals() {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let i = d.indices16(&[0, 1, 2]);
    let s = parse(&single(
        d,
        json!({"POSITION": p}),
        Some(i),
        json!({}),
        json!({}),
    ))
    .unwrap();
    assert_eq!(
        (s.format, s.up),
        (ModelFormat::Gltf, super::super::UpAxis::Y)
    );
    assert_eq!((s.vertex_count(), s.triangle_count()), (3, 1));
    assert_eq!(s.parts.len(), 1);
    near(s.vertices[0].normal, [0., 0., 1.]);
    assert_eq!(s.bounds.max, [1., 1., 0.]);
    assert!(s.warnings.is_empty());
}

#[test]
fn a_non_indexed_primitive_uses_its_vertices_in_order() {
    let mut d = Doc::default();
    let p = d.floats(
        &[
            0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 1., 0., 1., 0., 1., 1.,
        ],
        "VEC3",
    );
    let s = parse(&single(
        d,
        json!({"POSITION": p}),
        None,
        json!({}),
        json!({}),
    ))
    .unwrap();
    assert_eq!(s.indices, vec![0, 1, 2, 3, 4, 5]);
}

#[test]
fn node_transforms_move_positions_and_normals() {
    let build = |node: Value| {
        let mut d = Doc::default();
        let p = d.floats(&TRI, "VEC3");
        let n = d.floats(&[0., 0., 1., 0., 0., 1., 0., 0., 1.], "VEC3");
        let i = d.indices16(&[0, 1, 2]);
        parse(&single(
            d,
            json!({"POSITION": p, "NORMAL": n}),
            Some(i),
            node,
            json!({}),
        ))
        .unwrap()
    };
    // Scale, rotate 90 degrees about Z, then translate: (1, 0, 0) -> (2, 0, 0) -> (0, 2, 0) -> (1, 4, 3).
    let h = std::f32::consts::FRAC_1_SQRT_2;
    let trs =
        build(json!({"translation": [1, 2, 3], "rotation": [0, 0, h, h], "scale": [2, 2, 2]}));
    near(trs.vertices[1].position, [1., 4., 3.]);
    near(trs.vertices[1].normal, [0., 0., 1.]);

    // The same placement as a column-major matrix.
    let m = build(json!({"matrix": [0, 2, 0, 0, -2, 0, 0, 0, 0, 0, 2, 0, 1, 2, 3, 1]}));
    near(m.vertices[1].position, [1., 4., 3.]);

    // A parent's transform applies to its children.
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let rest = json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}}]}],
        "nodes": [{"translation": [10, 0, 0], "children": [1]}, {"mesh": 0, "translation": [0, 5, 0]}],
        "scenes": [{"nodes": [0]}],
    });
    let s = parse(&d.gltf(rest)).unwrap();
    near(s.vertices[0].position, [10., 5., 0.]);
}

#[test]
fn a_mirroring_node_keeps_faces_pointing_the_same_way() {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let n = d.floats(&[0., 0., 1., 0., 0., 1., 0., 0., 1.], "VEC3");
    let i = d.indices16(&[0, 1, 2]);
    let s = parse(&single(
        d,
        json!({"POSITION": p, "NORMAL": n}),
        Some(i),
        json!({"scale": [-1, 1, 1]}),
        json!({}),
    ))
    .unwrap();
    near(position(&s, 1), [0., 1., 0.]);
    assert!(s.vertices.iter().any(|v| v.position == [-1., 0., 0.]));
    // The winding was reversed with the mirror: the face still looks along +Z, like the normals.
    assert!(face_normal(&s, 0)[2] > 0.0);
    near(s.vertices[0].normal, [0., 0., 1.]);
}

#[test]
fn quantized_and_interleaved_attributes_are_decoded() {
    // Position i16 (not normalised), normal i8 normalised, uv u16 normalised, in one view of stride 16.
    let mut data = Vec::new();
    for (pos, n, uv) in [
        ([0i16, 0, 0], [0i8, 0, 127], [0u16, 0]),
        ([100, 0, 0], [0, 0, 127], [65535, 0]),
        ([0, 100, 0], [0, 0, 127], [0, 65535]),
    ] {
        let start = data.len();
        for c in pos {
            data.extend_from_slice(&c.to_le_bytes());
        }
        data.extend_from_slice(&[0, 0]); // padding to 8
        for c in n {
            data.push(c as u8);
        }
        data.push(0);
        for c in uv {
            data.extend_from_slice(&c.to_le_bytes());
        }
        data.resize(start + 16, 0);
    }
    let mut d = Doc::default();
    let view = d.view(&data, Some(16));
    let mut at = |ctype, ty, normalized, offset: usize| {
        let a = d.accessor(Some(view), ctype, 3, ty, normalized);
        d.accessors[a]["byteOffset"] = json!(offset);
        a
    };
    let (p, n, t) = (
        at(I16, "VEC3", false, 0),
        at(I8, "VEC3", true, 8),
        at(U16, "VEC2", true, 12),
    );
    let s = parse(&single(
        d,
        json!({"POSITION": p, "NORMAL": n, "TEXCOORD_0": t}),
        None,
        json!({"scale": [0.01, 0.01, 0.01]}),
        json!({}),
    ))
    .unwrap();
    near(s.vertices[1].position, [1., 0., 0.]);
    near(s.vertices[2].position, [0., 1., 0.]);
    near(s.vertices[1].normal, [0., 0., 1.]);
    assert_eq!(s.vertices[1].uv, [1., 0.]);
    assert_eq!(s.vertices[2].uv, [0., 1.]);
}

#[test]
fn a_sparse_accessor_replaces_elements_of_its_base() {
    let mut d = Doc::default();
    // No buffer view: all zeros except vertex 1 and 2.
    let p = d.accessor(None, F32, 3, "VEC3", false);
    let iv = d.view(&u16_bytes(&[1, 2]), None);
    let vv = d.view(&f32_bytes(&[1., 0., 0., 0., 1., 0.]), None);
    d.accessors[p]["sparse"] = json!({
        "count": 2,
        "indices": {"bufferView": iv, "componentType": U16},
        "values": {"bufferView": vv},
    });
    let s = parse(&single(
        d,
        json!({"POSITION": p}),
        None,
        json!({}),
        json!({}),
    ))
    .unwrap();
    assert_eq!(s.vertices[0].position, [0., 0., 0.]);
    assert_eq!(s.vertices[1].position, [1., 0., 0.]);
    assert_eq!(s.vertices[2].position, [0., 1., 0.]);
}

#[test]
fn strips_and_fans_become_triangles() {
    let corners = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]];
    // (mode, vertex order that makes a convex polygon, expected corners as vertex numbers)
    for (mode, order, expect) in [
        (5, [0usize, 1, 2, 3], [0, 1, 2, 2, 1, 3]),
        (6, [0, 1, 3, 2], [1, 2, 0, 2, 3, 0]),
    ] {
        let mut d = Doc::default();
        let flat: Vec<f32> = order.iter().flat_map(|&i| corners[i]).collect();
        let p = d.floats(&flat, "VEC3");
        let rest = json!({
            "meshes": [{"primitives": [{"attributes": {"POSITION": p}, "mode": mode}]}],
            "nodes": [{"mesh": 0}],
        });
        let s = parse(&d.gltf(rest)).unwrap();
        let got: Vec<[f32; 3]> = (0..6).map(|c| position(&s, c)).collect();
        let want: Vec<[f32; 3]> = expect.iter().map(|&i| corners[order[i]]).collect();
        assert_eq!(got, want, "mode {mode}");
        assert!(
            face_normal(&s, 0)[2] > 0.0 && face_normal(&s, 1)[2] > 0.0,
            "mode {mode}"
        );
    }
}

#[test]
fn points_are_kept_and_lines_are_skipped_with_a_warning() {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let rest = json!({
        "meshes": [{"primitives": [
            {"attributes": {"POSITION": p}, "mode": 0},
            {"attributes": {"POSITION": p}, "mode": 1},
            {"attributes": {"POSITION": p}},
        ]}],
        "nodes": [{"mesh": 0}],
    });
    let s = parse(&d.gltf(rest)).unwrap();
    assert_eq!(s.triangle_count(), 1);
    assert_eq!(s.points.len(), 3);
    assert_eq!(s.points[1].position, [TRI[3], TRI[4], TRI[5]]);
    assert!(s.warnings.contains(&Warning::Skipped {
        what: "line primitives".into(),
        count: 1
    }));

    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let rest = json!({"meshes": [{"primitives": [{"attributes": {"POSITION": p}, "mode": 0}]}], "nodes": [{"mesh": 0}]});
    let s = parse(&d.gltf(rest)).unwrap();
    assert!((s.triangle_count(), s.points.len()) == (0, 3));

    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let rest = json!({"meshes": [{"primitives": [{"attributes": {"POSITION": p}, "mode": 1}]}], "nodes": [{"mesh": 0}]});
    assert!(matches!(
        parse(&d.gltf(rest)),
        Err(ModelError::Unsupported(_))
    ));
}

#[test]
fn a_mesh_used_by_two_nodes_is_expanded_into_one_part() {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let i = d.indices16(&[0, 1, 2]);
    let rest = json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}, "indices": i, "material": 0}]}],
        "materials": [{}],
        "nodes": [{"mesh": 0}, {"mesh": 0, "translation": [5, 0, 0]}],
        "scenes": [{"nodes": [0, 1]}],
    });
    let s = parse(&d.gltf(rest)).unwrap();
    assert_eq!((s.vertex_count(), s.triangle_count()), (6, 2));
    assert_eq!(s.parts.len(), 1);
    assert_eq!((s.parts[0].index_count, s.parts[0].material), (6, Some(0)));
    assert!(s.vertices.iter().any(|v| v.position == [6., 0., 0.]));
}

#[test]
fn primitives_with_other_materials_stay_separate_parts() {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let rest = json!({
        "meshes": [{"primitives": [
            {"attributes": {"POSITION": p}, "material": 1},
            {"attributes": {"POSITION": p}},
        ]}],
        "materials": [{}, {}],
        "nodes": [{"mesh": 0}],
    });
    let s = parse(&d.gltf(rest)).unwrap();
    assert_eq!(s.parts.len(), 2);
    assert_eq!((s.parts[0].material, s.parts[1].material), (Some(1), None));
    assert_eq!(s.parts[1].first_index, 3);
}

#[test]
fn vertex_colours_become_rgba_bytes() {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let c = d.floats(&[1., 0., 0., 0., 1., 0., 0., 0.5, 1.], "VEC3");
    let s = parse(&single(
        d,
        json!({"POSITION": p, "COLOR_0": c}),
        None,
        json!({}),
        json!({}),
    ))
    .unwrap();
    assert_eq!(s.vertices[0].color, [255, 0, 0, 255]);
    // Linear 0.5 is 188 in sRGB.
    assert_eq!(s.vertices[2].color, [0, 188, 255, 255]);

    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let view = d.view(&[255, 0, 0, 128, 0, 255, 0, 255, 0, 0, 255, 0], None);
    let c = d.accessor(Some(view), U8, 3, "VEC4", true);
    let s = parse(&single(
        d,
        json!({"POSITION": p, "COLOR_0": c}),
        None,
        json!({}),
        json!({}),
    ))
    .unwrap();
    assert_eq!(s.vertices[0].color, [255, 0, 0, 128]);
    assert_eq!(s.vertices[2].color, [0, 0, 255, 0]);
}

#[test]
fn normals_from_the_file_are_kept_only_when_every_primitive_has_them() {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let n = d.floats(&[0., 0., -1., 0., 0., -1., 0., 0., -1.], "VEC3");
    let rest = json!({
        "meshes": [{"primitives": [
            {"attributes": {"POSITION": p, "NORMAL": n}},
            {"attributes": {"POSITION": p, "NORMAL": n}},
        ]}],
        "nodes": [{"mesh": 0}],
    });
    let s = parse(&d.gltf(rest)).unwrap();
    near(s.vertices[0].normal, [0., 0., -1.]);

    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let n = d.floats(&[0., 0., -1., 0., 0., -1., 0., 0., -1.], "VEC3");
    let rest = json!({
        "meshes": [{"primitives": [
            {"attributes": {"POSITION": p, "NORMAL": n}},
            {"attributes": {"POSITION": p}},
        ]}],
        "nodes": [{"mesh": 0}],
    });
    let s = parse(&d.gltf(rest)).unwrap();
    assert!(
        s.vertices.iter().all(|v| (v.normal[2] - 1.0).abs() < 1e-4),
        "generated for all"
    );
}

#[test]
fn a_buffer_can_be_an_external_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let bin = d.bin.clone();
    std::fs::write(dir.path().join("my model.bin"), &bin).unwrap();
    let rest = json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}}]}],
        "nodes": [{"mesh": 0}],
    });
    let (mut doc, _) = d.finish(rest, Some("my%20model.bin".into()));
    doc["images"] = json!([{"uri": "missing.png"}]);
    doc["textures"] = json!([{"source": 0}]);
    doc["materials"] = json!([{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}]);
    let path = dir.path().join("model.gltf");
    std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    let s = load(&path).unwrap();
    assert_eq!(s.triangle_count(), 1);
    assert!(
        s.warnings
            .contains(&Warning::MissingFile(dir.path().join("missing.png")))
    );
    assert!(s.materials[0].base_color_texture.is_none());

    // The same file with the image present.
    std::fs::write(dir.path().join("missing.png"), b"png").unwrap();
    let s = load(&path).unwrap();
    assert_eq!(
        s.textures[0].source,
        TextureSource::File(dir.path().join("missing.png"))
    );
    assert_eq!(s.materials[0].base_color_texture.unwrap().texture, 0);

    // A missing buffer file is an error.
    std::fs::remove_file(dir.path().join("my model.bin")).unwrap();
    assert!(matches!(load(&path), Err(ModelError::Malformed(_))));
}

#[test]
fn a_glb_keeps_its_embedded_image_undecoded() {
    let png: Vec<u8> = (0..40u8).collect();
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let t = d.floats(&[0., 0., 1., 0., 0., 1.], "VEC2");
    let image_view = d.view(&png, None);
    let rest = json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": p, "TEXCOORD_0": t}, "material": 0}]}],
        "nodes": [{"mesh": 0}],
        "images": [{"bufferView": image_view, "mimeType": "image/png"}],
        "samplers": [{"wrapS": 33071, "wrapT": 33648}],
        "textures": [{"source": 0, "sampler": 0}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
    });
    let s = parse(&d.glb(rest)).unwrap();
    assert_eq!(s.format, ModelFormat::Glb);
    assert_eq!(s.vertices[1].uv, [1., 0.]);
    let tex = &s.textures[0];
    assert_eq!((tex.wrap_s, tex.wrap_t), (Wrap::Clamp, Wrap::Mirror));
    match &tex.source {
        TextureSource::Embedded { bytes, mime } => {
            assert_eq!(&bytes[..], &png[..]);
            assert_eq!(mime.as_deref(), Some("image/png"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_image_can_be_a_data_uri() {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let rest = json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}, "material": 0}]}],
        "nodes": [{"mesh": 0}],
        "images": [{"uri": format!("data:image/jpeg;base64,{}", base64(b"jpegdata"))}],
        "textures": [{"source": 0}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
    });
    let s = parse(&d.gltf(rest)).unwrap();
    assert_eq!(
        s.textures[0].source,
        TextureSource::Embedded {
            bytes: b"jpegdata"[..].into(),
            mime: Some("image/jpeg".into())
        }
    );
    assert_eq!(
        (s.textures[0].wrap_s, s.textures[0].wrap_t),
        (Wrap::Repeat, Wrap::Repeat)
    );
}

#[test]
fn materials_carry_their_factors_alpha_mode_and_texture_transform() {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let rest = json!({
        "extensionsUsed": ["KHR_materials_unlit", "KHR_texture_transform"],
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}, "material": 0}]}],
        "nodes": [{"mesh": 0}],
        "images": [{"uri": format!("data:image/png;base64,{}", base64(b"x"))}],
        "textures": [{"source": 0}],
        "materials": [
            {
                "name": "paint",
                "alphaMode": "MASK", "alphaCutoff": 0.3, "doubleSided": true,
                "emissiveFactor": [0.1, 0.2, 0.3],
                "extensions": {"KHR_materials_unlit": {}},
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.5, 0.25, 1, 0.75], "metallicFactor": 0.4, "roughnessFactor": 0.6,
                    "baseColorTexture": {"index": 0, "extensions": {"KHR_texture_transform": {
                        "offset": [0.5, 0.25], "rotation": 1.5, "scale": [2, 3]
                    }}}
                }
            },
            {"alphaMode": "BLEND"},
            {"alphaMode": "MASK"},
            {},
            {"pbrMetallicRoughness": {"baseColorTexture": {"index": 0, "texCoord": 1}}},
            {"emissiveFactor": [1, 1, 1], "emissiveTexture": {"index": 0}},
        ],
    });
    let s = parse(&d.gltf(rest)).unwrap();
    // The factor stays: it scales the glow texture.
    assert_eq!(s.materials[5].emissive, [1.0; 3]);
    assert!(s.materials[5].glow_texture.is_some());
    let m = &s.materials[0];
    assert_eq!(m.name, "paint");
    assert_eq!(m.alpha, AlphaMode::Mask(0.3));
    assert!(m.double_sided && m.unlit);
    assert_eq!(m.base_color, [0.5, 0.25, 1., 0.75]);
    assert_eq!(
        (m.metallic, m.roughness, m.emissive),
        (0.4, 0.6, [0.0; 3]),
        "KHR_materials_unlit uses the base colour only"
    );
    let tr = m.base_color_texture.unwrap().transform.unwrap();
    assert_eq!(
        (tr.offset, tr.rotation, tr.scale),
        ([0.5, 0.25], 1.5, [2., 3.])
    );
    assert_eq!(s.materials[1].alpha, AlphaMode::Blend);
    assert_eq!(s.materials[2].alpha, AlphaMode::Mask(0.5));
    assert_eq!(s.materials[3].alpha, AlphaMode::Opaque);
    assert!(!s.materials[3].unlit && !s.materials[3].double_sided);
    // UV set 1 is not supported: no texture, one warning.
    assert!(s.materials[4].base_color_texture.is_none());
    assert!(
        s.warnings
            .iter()
            .any(|w| matches!(w, Warning::Skipped { count: 1, .. }))
    );
    assert!(
        s.warnings
            .iter()
            .all(|w| !matches!(w, Warning::IgnoredExtension(_)))
    );
}

fn scene_with_material(material: Value, textures: Value) -> Scene {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let image = |n: u8| json!({"uri": format!("data:image/png;base64,{}", base64(&[n]))});
    let rest = json!({
        "extensionsUsed": ["KHR_texture_transform"],
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}, "material": 0}]}],
        "nodes": [{"mesh": 0}],
        "images": [image(1), image(2), image(3), image(4), image(5)],
        "samplers": [{"wrapS": 33071, "wrapT": 33648}],
        "textures": textures,
        "materials": [material],
    });
    parse(&d.gltf(rest)).unwrap()
}

fn five_textures() -> Value {
    json!([
        {"source": 0}, {"source": 1, "sampler": 0}, {"source": 2}, {"source": 3}, {"source": 4}
    ])
}

#[test]
fn a_material_with_all_five_textures_keeps_each_with_its_role_wrap_and_factor() {
    let s = scene_with_material(
        json!({
            "emissiveFactor": [0.5, 0.25, 1.0],
            "normalTexture": {"index": 1, "scale": 0.8, "extensions": {"KHR_texture_transform": {"offset": [0.1, 0.2], "rotation": 0.5}}},
            "occlusionTexture": {"index": 2, "strength": 0.6, "texCoord": 1, "extensions": {"KHR_texture_transform": {"scale": [3, 4], "texCoord": 0}}},
            "emissiveTexture": {"index": 3, "extensions": {"KHR_texture_transform": {"offset": [0.5, 0.0]}}},
            "pbrMetallicRoughness": {
                "baseColorTexture": {"index": 0, "extensions": {"KHR_texture_transform": {"offset": [0.9, 0.9]}}},
                "metallicRoughnessTexture": {"index": 4, "extensions": {"KHR_texture_transform": {"scale": [2, 2]}}},
                "metallicFactor": 0.9, "roughnessFactor": 0.4
            }
        }),
        five_textures(),
    );
    let m = &s.materials[0];
    let role = |slot: Slot| s.textures[m.slot_texture(slot).unwrap().texture as usize].role;
    assert_eq!(role(Slot::Color), TextureRole::Color);
    assert_eq!(role(Slot::Relief), TextureRole::Normal);
    assert_eq!(role(Slot::Metal), TextureRole::Data);
    assert_eq!(role(Slot::Glow), TextureRole::Glow);
    assert_eq!(role(Slot::Shadow), TextureRole::Data);
    assert_eq!(s.textures.len(), 5);
    assert_eq!(m.relief.unwrap().scale, 0.8);
    assert_eq!(m.shadow.unwrap().strength, 0.6);
    assert_eq!(
        m.emissive,
        [0.5, 0.25, 1.0],
        "the factor scales the glow texture"
    );
    assert_eq!((m.metallic, m.roughness), (0.9, 0.4));
    // Each keeps its own transform and its own sampler wrap.
    assert_eq!(
        m.glow_texture.unwrap().transform.unwrap().offset,
        [0.5, 0.0]
    );
    assert_eq!(
        m.metal_texture.unwrap().transform.unwrap().scale,
        [2.0, 2.0]
    );
    let base = m.base_color_texture.unwrap().transform.unwrap();
    assert_eq!((base.offset, base.scale), ([0.9, 0.9], [1.0, 1.0]));
    // The normal and occlusion textures have their own transform, never the base colour's.
    let normal = m.relief.unwrap().texture.transform.unwrap();
    assert_eq!(
        (normal.offset, normal.rotation, normal.scale),
        ([0.1, 0.2], 0.5, [1.0, 1.0])
    );
    let occlusion = m.shadow.unwrap().texture.transform.unwrap();
    assert_eq!(
        (occlusion.offset, occlusion.rotation, occlusion.scale),
        ([0.0, 0.0], 0.0, [3.0, 4.0])
    );
    let relief = &s.textures[m.relief.unwrap().texture.texture as usize];
    assert_eq!((relief.wrap_s, relief.wrap_t), (Wrap::Clamp, Wrap::Mirror));
    let layers = s.layers();
    assert_eq!(layers, super::super::ModelLayers::ALL);
}

#[test]
fn an_image_that_holds_occlusion_roughness_and_metal_is_one_data_texture() {
    let s = scene_with_material(
        json!({
            "occlusionTexture": {"index": 4},
            "pbrMetallicRoughness": {"metallicRoughnessTexture": {"index": 4}}
        }),
        five_textures(),
    );
    let m = &s.materials[0];
    assert_eq!(
        s.textures.len(),
        1,
        "one image, one decode, one GPU texture"
    );
    assert_eq!(
        m.metal_texture.unwrap().texture,
        m.shadow.unwrap().texture.texture
    );
    assert_eq!(s.textures[0].role, TextureRole::Data);
    // The same image as colour is another texture.
    let s = scene_with_material(
        json!({
            "emissiveTexture": {"index": 0},
            "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}
        }),
        five_textures(),
    );
    assert_eq!(s.textures.len(), 2);
    assert_eq!(
        (s.textures[0].role, s.textures[1].role),
        (TextureRole::Color, TextureRole::Glow)
    );
}

#[test]
fn a_texture_on_another_uv_set_is_skipped_with_one_warning_that_counts_them_all() {
    let s = scene_with_material(
        json!({
            "normalTexture": {"index": 1, "texCoord": 1},
            "occlusionTexture": {"index": 2, "texCoord": 1},
            "emissiveTexture": {"index": 3},
            "pbrMetallicRoughness": {
                "baseColorTexture": {"index": 0, "texCoord": 1},
                "metallicRoughnessTexture": {"index": 4, "texCoord": 2}
            }
        }),
        five_textures(),
    );
    let m = &s.materials[0];
    assert!(m.base_color_texture.is_none() && m.relief.is_none());
    assert!(m.shadow.is_none() && m.metal_texture.is_none());
    assert!(m.glow_texture.is_some(), "the one on set 0 stays");
    assert!(s.warnings.iter().any(|w| matches!(
        w,
        Warning::Skipped { what, count: 4 } if what.contains("UV set")
    )));
}

fn with_extensions(required: &[&str], used: &[&str]) -> Vec<u8> {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    d.gltf(json!({
        "extensionsRequired": required,
        "extensionsUsed": used,
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}}]}],
        "nodes": [{"mesh": 0}],
    }))
}

#[test]
fn unknown_required_extensions_are_refused_by_name() {
    let name = |bytes: Vec<u8>| match parse(&bytes) {
        Err(ModelError::Unsupported(n)) => n,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        name(with_extensions(&["VENDOR_magic"], &[])),
        "VENDOR_magic"
    );
    // The ones that are handled are accepted, also in a file that has nothing compressed.
    for known in [
        "KHR_mesh_quantization",
        "KHR_draco_mesh_compression",
        "EXT_meshopt_compression",
        "KHR_meshopt_compression",
        "EXT_texture_webp",
        "KHR_texture_basisu",
    ] {
        assert!(
            parse(&with_extensions(&[known], &[known])).is_ok(),
            "{known}"
        );
    }
}

#[test]
fn unknown_optional_extensions_are_a_warning() {
    let s = parse(&with_extensions(
        &[],
        &["KHR_mesh_quantization", "VENDOR_magic"],
    ))
    .unwrap();
    assert_eq!(
        s.warnings,
        vec![Warning::IgnoredExtension("VENDOR_magic".into())]
    );
}

#[test]
fn damaged_files_are_errors_and_never_panic() {
    assert!(matches!(parse(b"{ nope"), Err(ModelError::Malformed(_))));
    assert!(matches!(parse(b"glTF"), Err(ModelError::Malformed(_))));
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let glb = d.glb(json!({"meshes": [{"primitives": [{"attributes": {"POSITION": p}}]}], "nodes": [{"mesh": 0}]}));
    for cut in [11, 12, 20, glb.len() / 2, glb.len() - 1] {
        assert!(parse(&glb[..cut]).is_err(), "cut at {cut}");
    }
    // An index past the last vertex.
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let i = d.indices16(&[0, 1, 3]);
    let bytes = single(d, json!({"POSITION": p}), Some(i), json!({}), json!({}));
    assert!(matches!(parse(&bytes), Err(ModelError::Malformed(_))));
    // An accessor that reaches past its view.
    let mut d = Doc::default();
    let view = d.view(&f32_bytes(&TRI), None);
    let p = d.accessor(Some(view), F32, 4, "VEC3", false);
    let bytes = single(d, json!({"POSITION": p}), None, json!({}), json!({}));
    assert!(matches!(parse(&bytes), Err(ModelError::Malformed(_))));
    // A node that is its own child.
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let rest = json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}}]}],
        "nodes": [{"mesh": 0, "children": [0]}],
        "scenes": [{"nodes": [0]}],
    });
    assert!(matches!(
        parse(&d.gltf(rest)),
        Err(ModelError::Malformed(_))
    ));
}

#[test]
fn a_file_without_nodes_places_its_meshes_as_they_are() {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let rest = json!({"meshes": [{"primitives": [{"attributes": {"POSITION": p}}]}]});
    assert_eq!(parse(&d.gltf(rest)).unwrap().triangle_count(), 1);
}

#[test]
fn u32_and_u8_indices_and_a_stride_on_indices_work() {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let v32 = d.view(
        &[0u32, 1, 2]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>(),
        None,
    );
    let i32 = d.accessor(Some(v32), U32, 3, "SCALAR", false);
    let s = parse(&single(
        d,
        json!({"POSITION": p}),
        Some(i32),
        json!({}),
        json!({}),
    ))
    .unwrap();
    assert_eq!(s.indices, vec![0, 1, 2]);

    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let v8 = d.view(&[2, 0, 1, 0, 0, 0], None);
    let i8_ = d.accessor(Some(v8), U8, 3, "SCALAR", false);
    let s = parse(&single(
        d,
        json!({"POSITION": p}),
        Some(i8_),
        json!({}),
        json!({}),
    ))
    .unwrap();
    assert_eq!(s.indices, vec![2, 0, 1]);
}

fn file_of(uri: &str, dir: &std::path::Path) -> Option<std::path::PathBuf> {
    match super::uri::parse(uri, Some(dir)).unwrap() {
        super::uri::Uri::File(path) => Some(path),
        _ => None,
    }
}

#[test]
fn escaped_network_and_absolute_paths_stay_beside_the_model() {
    let dir = std::path::Path::new("models");
    let beside = Some(dir.join("a.bin"));
    for uri in [
        "%2F%2Fserver%2Fshare%2Fa.bin",
        "%5C%5Cserver%5Cshare%5Ca.bin",
        "%2f%2fserver%2fshare%2fa.bin",
        "//server/share/a.bin",
        "\\\\server\\share\\a.bin",
        "/etc/a.bin",
        "C%3A%5CUsers%5Cme%5Ca.bin",
        "C:/Users/me/a.bin",
        "%5C%5C%3F%5CC%3A%5Ca.bin",
    ] {
        assert_eq!(file_of(uri, dir), beside, "{uri}");
    }
    assert_eq!(
        file_of("sub%20dir/a%20b.bin", dir),
        Some(dir.join("sub dir").join("a b.bin"))
    );
    // A web address is not a file.
    assert!(file_of("http://example.com/a.bin", dir).is_none());
    assert!(file_of("http%3A%2F%2Fexample.com%2Fa.bin", dir).is_none());
    assert!(file_of("file:///etc/passwd", dir).is_none());
}

#[test]
fn an_accessor_without_data_does_not_size_the_scene() {
    // No buffer view and no sparse values: count says a billion zeros, the file holds none.
    let mut d = Doc::default();
    let p = d.accessor(None, F32, 1_000_000_000, "VEC3", false);
    let good = d.floats(&TRI, "VEC3");
    let rest = json!({
        "meshes": [{"primitives": [
            {"attributes": {"POSITION": p}},
            {"attributes": {"POSITION": good}},
        ]}],
        "nodes": [{"mesh": 0}],
    });
    let s = parse(&d.gltf(rest)).unwrap();
    assert_eq!((s.vertex_count(), s.triangle_count()), (3, 1));
    assert!(s.warnings.iter().any(|w| matches!(
        w,
        Warning::Skipped { what, count: 1 } if what.contains("hold no data")
    )));
    // Indices without data are refused the same way.
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let i = d.accessor(None, U32, 1_000_000_000, "SCALAR", false);
    let rest = json!({"meshes": [{"primitives": [{"attributes": {"POSITION": p}, "indices": i}]}], "nodes": [{"mesh": 0}]});
    assert!(matches!(parse(&d.gltf(rest)), Err(ModelError::Empty)));
}

#[test]
fn instancing_a_mesh_past_the_limits_fails_before_allocating() {
    // One 3-vertex triangle placed by a tree of nodes that repeats it 2^20 times.
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let mut nodes = vec![json!({"mesh": 0, "children": [1, 1]})];
    for i in 1..20 {
        nodes.push(json!({"children": [i + 1, i + 1]}));
    }
    nodes.push(json!({"mesh": 0}));
    let rest = json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}}]}],
        "nodes": nodes,
        "scenes": [{"nodes": [0]}],
    });
    let started = std::time::Instant::now();
    assert!(matches!(
        parse(&d.gltf(rest)),
        Err(ModelError::Malformed(m)) if m.contains("too many")
    ));
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn a_big_mesh_instanced_many_times_hits_the_vertex_limit() {
    // 1 M vertices by 64 placements is 64 M: over the limit, found from the declared counts alone.
    let mut d = Doc::default();
    let view = d.view(&[0u8; 12], None);
    let p = d.accessor(Some(view), F32, 1, "VEC3", false);
    d.accessors[p]["count"] = json!(1_000_000);
    let rest = json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}}]}],
        "nodes": (0..64).map(|_| json!({"mesh": 0})).collect::<Vec<_>>(),
        "scenes": [{"nodes": (0..64).collect::<Vec<_>>()}],
    });
    assert!(matches!(
        parse(&d.gltf(rest)),
        Err(ModelError::Malformed(m)) if m.contains("too many")
    ));
}

#[test]
fn a_buffer_file_that_is_a_directory_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("b.bin")).unwrap();
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let rest = json!({"meshes": [{"primitives": [{"attributes": {"POSITION": p}}]}], "nodes": [{"mesh": 0}]});
    let (doc, _) = d.finish(rest, Some("b.bin".into()));
    let path = dir.path().join("m.gltf");
    std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    assert!(matches!(load(&path), Err(ModelError::Malformed(_))));
}

#[test]
fn a_million_placements_of_a_mesh_with_nothing_to_draw_are_cheap_and_counted_once_per_placement() {
    // Mesh 0 holds a triangle, mesh 1 only a line list; the line mesh is placed 300 000 times.
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let count = 300_000;
    let mut nodes = vec![json!({"mesh": 0})];
    nodes.extend((0..count).map(|_| json!({"mesh": 1})));
    let rest = json!({
        "meshes": [
            {"primitives": [{"attributes": {"POSITION": p}}]},
            {"primitives": [{"attributes": {"POSITION": p}, "mode": 1}, {"attributes": {}}]},
        ],
        "nodes": nodes,
        "scenes": [{"nodes": (0..=count).collect::<Vec<_>>()}],
    });
    let started = std::time::Instant::now();
    let scene = parse(&d.gltf(rest)).unwrap();
    assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
    assert_eq!(scene.triangle_count(), 1);
    assert!(scene.warnings.iter().any(|w| matches!(
        w,
        Warning::Skipped { what, count: c } if what.contains("line") && *c == count
    )));
    assert!(scene.warnings.iter().any(|w| matches!(
        w,
        Warning::Skipped { what, count: c } if what.contains("without positions") && *c == count
    )));
}

fn buffer_root(buffers: Value) -> ::gltf::json::Root {
    let doc = json!({"asset": {"version": "2.0"}, "buffers": buffers});
    ::gltf::json::Root::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap()
}

#[test]
fn buffers_that_name_the_same_data_are_read_once_and_the_total_is_bounded() {
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        base64(&[7u8; 100])
    );
    let root = buffer_root(json!([
        {"byteLength": 100, "uri": uri},
        {"byteLength": 100, "uri": uri},
        {"byteLength": 100, "uri": uri},
    ]));
    // Three buffers, one copy: 100 bytes fit a budget of 100.
    let buffers = super::load_buffers(&root, None, None, 100).unwrap();
    assert!(std::sync::Arc::ptr_eq(&buffers[0], &buffers[2]));

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.bin"), [1u8; 100]).unwrap();
    let root = buffer_root(json!([
        {"byteLength": 100, "uri": "a.bin"},
        {"byteLength": 100, "uri": "./a.bin"},
    ]));
    let buffers = super::load_buffers(&root, None, Some(dir.path()), 150).unwrap();
    assert!(std::sync::Arc::ptr_eq(&buffers[0], &buffers[1]));

    // Different data past the total is refused, data URIs and files alike.
    let other = format!(
        "data:application/octet-stream;base64,{}",
        base64(&[9u8; 100])
    );
    let root = buffer_root(json!([
        {"byteLength": 100, "uri": uri},
        {"byteLength": 100, "uri": other},
    ]));
    assert!(super::load_buffers(&root, None, None, 150).is_err());
    std::fs::write(dir.path().join("b.bin"), [2u8; 100]).unwrap();
    let root = buffer_root(json!([
        {"byteLength": 100, "uri": "a.bin"},
        {"byteLength": 100, "uri": "b.bin"},
    ]));
    assert!(super::load_buffers(&root, None, Some(dir.path()), 150).is_err());
}

#[test]
fn indexed_points_are_the_vertices_the_indices_name_in_that_order() {
    let mut d = Doc::default();
    let p = d.floats(&[0., 0., 0., 1., 0., 0., 0., 1., 0.], "VEC3");
    let i = d.indices16(&[2, 2, 0]);
    let rest = json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}, "indices": i, "mode": 0}]}],
        "nodes": [{"mesh": 0}],
    });
    let s = parse(&d.gltf(rest)).unwrap();
    let at: Vec<[f32; 3]> = s.points.iter().map(|p| p.position).collect();
    assert_eq!(at, [[0., 1., 0.], [0., 1., 0.], [0., 0., 0.]]);

    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    let i = d.indices16(&[0, 3]);
    let rest = json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}, "indices": i, "mode": 0}]}],
        "nodes": [{"mesh": 0}],
    });
    assert!(
        parse(&d.gltf(rest)).is_err(),
        "an index past the last vertex"
    );
}
