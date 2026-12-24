//! `EXT_meshopt_compression` and `KHR_meshopt_compression`, with views made by the meshoptimizer
//! encoders from small meshes of our own.

use meshopt::{
    EncodeExpMode, encode_filter_color, encode_filter_exp, encode_filter_oct, encode_index_buffer,
    encode_index_sequence, encode_vertex_buffer,
};
use serde_json::{Value, json};

use super::super::super::ModelFormat;
use super::super::super::robustness::shake;
use super::super::super::scene::Scene;
use super::{F32, I8, I16, U8, U16, U32, base64, glb_bytes, parse};
use crate::model3d::ModelError;

/// A glTF under construction: compressed bytes in buffer 0, the uncompressed fallback (never read)
/// as buffer 1.
struct Builder {
    extension: &'static str,
    bin: Vec<u8>,
    fallback: usize,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Builder {
    fn new(extension: &'static str) -> Self {
        Self {
            extension,
            bin: Vec::new(),
            fallback: 0,
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }

    /// A compressed view of `count` elements of `stride` bytes.
    fn view(
        &mut self,
        encoded: &[u8],
        count: usize,
        stride: usize,
        mode: &str,
        filter: &str,
    ) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let mut ext = json!({
            "buffer": 0, "byteOffset": self.bin.len(), "byteLength": encoded.len(),
            "byteStride": stride, "count": count, "mode": mode,
        });
        if filter != "NONE" {
            ext["filter"] = json!(filter);
        }
        self.bin.extend_from_slice(encoded);
        let mut view = json!({
            "buffer": 1, "byteOffset": self.fallback, "byteLength": count * stride,
            "extensions": {self.extension: ext},
        });
        if mode == "ATTRIBUTES" {
            view["byteStride"] = json!(stride);
        }
        self.fallback += count * stride;
        self.views.push(view);
        self.views.len() - 1
    }

    fn accessor(
        &mut self,
        view: usize,
        ctype: u32,
        count: usize,
        ty: &str,
        normalized: bool,
    ) -> usize {
        let mut a = json!({"bufferView": view, "componentType": ctype, "count": count, "type": ty});
        if normalized {
            a["normalized"] = json!(true);
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }

    fn json(self, rest: Value) -> Value {
        let mut doc = rest;
        doc["asset"] = json!({"version": "2.0"});
        doc["extensionsUsed"] = json!([self.extension]);
        doc["extensionsRequired"] = json!([self.extension]);
        doc["buffers"] = json!([
            {"byteLength": self.bin.len(), "uri": format!("data:application/octet-stream;base64,{}", base64(&self.bin))},
            {"byteLength": self.fallback, "extensions": {self.extension: {"fallback": true}}},
        ]);
        doc["bufferViews"] = json!(self.views);
        doc["accessors"] = json!(self.accessors);
        doc
    }

    fn gltf(self, rest: Value) -> Vec<u8> {
        serde_json::to_vec(&self.json(rest)).unwrap()
    }

    /// The same file as a `.glb`: the compressed bytes are its BIN chunk.
    fn glb(self, rest: Value) -> Vec<u8> {
        let bin = self.bin.clone();
        let mut doc = self.json(rest);
        doc["buffers"][0].as_object_mut().unwrap().remove("uri");
        glb_bytes(&serde_json::to_vec(&doc).unwrap(), &bin)
    }
}

const POSITIONS: [[f32; 3]; 4] = [[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 1.]];

fn flat<const N: usize>(v: &[[f32; N]]) -> Vec<[f32; 4]> {
    v.iter()
        .map(|c| std::array::from_fn(|i| c.get(i).copied().unwrap_or(0.0)))
        .collect()
}

/// A quad: float positions, octahedral normals, exponent-filtered uvs, filtered colours and
/// 16-bit triangle indices, all compressed.
fn quad(extension: &'static str) -> Vec<u8> {
    quad_file(extension, false)
}

fn quad_file(extension: &'static str, glb: bool) -> Vec<u8> {
    let mut b = Builder::new(extension);
    let pv = b.view(
        &encode_vertex_buffer(&POSITIONS).unwrap(),
        4,
        12,
        "ATTRIBUTES",
        "NONE",
    );
    let position = b.accessor(pv, F32, 4, "VEC3", false);
    let normals = flat(&[[0.0f32, 0.0, 1.0]; 4]);
    let oct: Vec<[i8; 4]> = encode_filter_oct(&normals, 8);
    let nv = b.view(
        &encode_vertex_buffer(&oct).unwrap(),
        4,
        4,
        "ATTRIBUTES",
        "OCTAHEDRAL",
    );
    let normal = b.accessor(nv, I8, 4, "VEC3", true);
    let uvs = [[0.0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let exp = encode_filter_exp(&uvs, 14, EncodeExpMode::SharedVector);
    let uv_view = b.view(
        &encode_vertex_buffer(&exp).unwrap(),
        4,
        8,
        "ATTRIBUTES",
        "EXPONENTIAL",
    );
    let uv = b.accessor(uv_view, F32, 4, "VEC2", false);
    let colours = flat(&[
        [1.0f32, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
        [1.0, 1.0, 1.0, 1.0],
    ]);
    let packed: Vec<[u8; 4]> = encode_filter_color(&colours, 8);
    let cv = b.view(
        &encode_vertex_buffer(&packed).unwrap(),
        4,
        4,
        "ATTRIBUTES",
        "COLOR",
    );
    let color = b.accessor(cv, U8, 4, "VEC4", true);
    let indices = [0u32, 1, 2, 0, 2, 3];
    let iv = b.view(
        &encode_index_buffer(&indices, 4).unwrap(),
        6,
        2,
        "TRIANGLES",
        "NONE",
    );
    let index = b.accessor(iv, U16, 6, "SCALAR", false);
    let rest = json!({
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": position, "NORMAL": normal, "TEXCOORD_0": uv, "COLOR_0": color},
            "indices": index,
        }]}],
        "nodes": [{"mesh": 0}],
    });
    if glb { b.glb(rest) } else { b.gltf(rest) }
}

fn check_quad(s: &Scene) {
    assert_eq!(s.triangle_count(), 2);
    assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    for (v, p) in s.vertices.iter().zip(POSITIONS) {
        assert_eq!(v.position, p);
        assert!(
            (v.normal[2] - 1.0).abs() < 0.02 && v.normal[0].abs() < 0.02,
            "{:?}",
            v.normal
        );
    }
    assert!((s.vertices[1].uv[0] - 1.0).abs() < 1e-3 && (s.vertices[3].uv[1]).abs() < 1e-3);
    // Colours are linear in the file and sRGB bytes in the vertex: red stays full, black stays black.
    assert_eq!(s.vertices[0].color[0], 255);
    assert!(s.vertices[0].color[1] < 40, "{:?}", s.vertices[0].color);
    assert!(s.vertices.iter().all(|v| v.color[3] == 255));
}

#[test]
fn every_mode_and_filter_decodes_under_both_extension_names() {
    for extension in ["EXT_meshopt_compression", "KHR_meshopt_compression"] {
        let s = parse(&quad(extension)).unwrap_or_else(|e| panic!("{extension}: {e}"));
        check_quad(&s);
    }
}

#[test]
fn an_index_sequence_with_32_bit_indices_draws_a_strip() {
    let mut b = Builder::new("EXT_meshopt_compression");
    let pv = b.view(
        &encode_vertex_buffer(&POSITIONS).unwrap(),
        4,
        12,
        "ATTRIBUTES",
        "NONE",
    );
    let position = b.accessor(pv, F32, 4, "VEC3", false);
    let strip = [0u32, 1, 3, 2];
    let iv = b.view(
        &encode_index_sequence(&strip, 4).unwrap(),
        4,
        4,
        "INDICES",
        "NONE",
    );
    let index = b.accessor(iv, U32, 4, "SCALAR", false);
    let s = parse(&b.gltf(json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": position}, "indices": index, "mode": 5}]}],
        "nodes": [{"mesh": 0}],
    })))
    .unwrap();
    assert_eq!(s.triangle_count(), 2);
}

#[test]
fn quantized_positions_work_with_meshopt() {
    // 16-bit integer positions padded to 8 bytes, as KHR_mesh_quantization files have them.
    let mut b = Builder::new("EXT_meshopt_compression");
    let ints: Vec<[i16; 4]> = POSITIONS
        .iter()
        .map(|p| [p[0] as i16 * 100, p[1] as i16 * 100, p[2] as i16 * 100, 0])
        .collect();
    let pv = b.view(
        &encode_vertex_buffer(&ints).unwrap(),
        4,
        8,
        "ATTRIBUTES",
        "NONE",
    );
    let position = b.accessor(pv, I16, 4, "VEC3", false);
    let iv = b.view(
        &encode_index_buffer(&[0u32, 1, 2, 0, 2, 3], 4).unwrap(),
        6,
        2,
        "TRIANGLES",
        "NONE",
    );
    let index = b.accessor(iv, U16, 6, "SCALAR", false);
    let mut doc = b.json(json!({
        "meshes": [{"primitives": [{"attributes": {"POSITION": position}, "indices": index}]}],
        "nodes": [{"mesh": 0, "scale": [0.01, 0.01, 0.01]}],
    }));
    doc["extensionsRequired"] = json!(["EXT_meshopt_compression", "KHR_mesh_quantization"]);
    let s = parse(&serde_json::to_vec(&doc).unwrap()).unwrap();
    assert_eq!(s.vertices[1].position, [2.0, 0.0, 0.0]);
    assert_eq!(s.vertices[3].position, [0.0, 2.0, 1.0]);
}

/// The quad with `edit` applied to its JSON.
fn edited(edit: impl FnOnce(&mut Value)) -> Result<Scene, ModelError> {
    let mut doc: Value = serde_json::from_slice(&quad("EXT_meshopt_compression")).unwrap();
    edit(&mut doc);
    parse(&serde_json::to_vec(&doc).unwrap())
}

fn ext(doc: &mut Value, view: usize) -> &mut Value {
    &mut doc["bufferViews"][view]["extensions"]["EXT_meshopt_compression"]
}

#[test]
fn views_that_do_not_add_up_are_damage() {
    let malformed = |r: Result<Scene, ModelError>, what: &str| {
        assert!(matches!(r, Err(ModelError::Malformed(_))), "{what}: {r:?}");
    };
    malformed(
        edited(|d| ext(d, 0)["count"] = json!(5)),
        "count against byteLength",
    );
    malformed(edited(|d| ext(d, 0)["byteStride"] = json!(10)), "stride");
    malformed(
        edited(|d| ext(d, 1)["byteStride"] = json!(12)),
        "octahedral stride",
    );
    malformed(edited(|d| ext(d, 4)["count"] = json!(5)), "triangle count");
    malformed(edited(|d| ext(d, 0)["mode"] = json!("MAGIC")), "mode");
    malformed(
        edited(|d| ext(d, 0)["filter"] = json!("OCTAHEDRAL")),
        "filter against stride",
    );
    malformed(
        edited(|d| ext(d, 4)["filter"] = json!("EXPONENTIAL")),
        "filter on indices",
    );
    malformed(
        edited(|d| ext(d, 0)["byteLength"] = json!(1 << 30)),
        "range past the buffer",
    );
    malformed(edited(|d| ext(d, 0)["buffer"] = json!(9)), "buffer index");
    malformed(
        edited(|d| ext(d, 0)["byteOffset"] = json!(usize::MAX)),
        "offset overflow",
    );
}

#[test]
fn views_that_decode_to_more_than_a_gigabyte_are_refused() {
    // A few bytes of constant data can stand for a great many (the codec has no lower bound on the
    // ratio), so the decoded size itself is what is limited.
    let huge = 1usize << 27;
    let r = edited(|d| {
        ext(d, 0)["count"] = json!(huge);
        d["bufferViews"][0]["byteLength"] = json!(huge * 12);
    });
    assert!(matches!(r, Err(ModelError::Malformed(_))), "{r:?}");
}

#[test]
fn cut_and_scrambled_streams_are_damage_not_crashes() {
    let good: Value = serde_json::from_slice(&quad("EXT_meshopt_compression")).unwrap();
    let uri = good["buffers"][0]["uri"].as_str().unwrap().to_string();
    let (_, data) = uri.split_once("base64,").unwrap();
    let bin = decode_base64(data);
    for cut in 0..bin.len() {
        let mut doc = good.clone();
        doc["buffers"][0]["uri"] = json!(format!(
            "data:application/octet-stream;base64,{}",
            base64(&bin[..cut])
        ));
        doc["buffers"][0]["byteLength"] = json!(cut);
        let _ = parse(&serde_json::to_vec(&doc).unwrap());
    }
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    for _ in 0..2000 {
        let mut noisy = bin.clone();
        for _ in 0..1 + state % 6 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let at = (state % noisy.len() as u64) as usize;
            noisy[at] = (state >> 24) as u8;
        }
        let mut doc = good.clone();
        doc["buffers"][0]["uri"] = json!(format!(
            "data:application/octet-stream;base64,{}",
            base64(&noisy)
        ));
        let _ = parse(&serde_json::to_vec(&doc).unwrap());
    }
}

fn decode_base64(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let mut out = Vec::new();
    for chunk in text.trim_end_matches('=').as_bytes().chunks(4) {
        let n = chunk
            .iter()
            .fold(0u32, |n, &c| n << 6 | u32::from(value(c)))
            << (6 * (4 - chunk.len()));
        out.extend_from_slice(&n.to_be_bytes()[1..chunk.len()]);
    }
    out
}

#[test]
fn the_fallback_buffer_is_not_read_even_when_it_is_missing_or_huge() {
    let r = edited(|d| {
        d["buffers"][1]["byteLength"] = json!(u64::MAX / 2);
        d["buffers"][1]["uri"] = json!("does-not-exist.bin");
    });
    // The views still say how many bytes they decode to, so the huge buffer is not what fails.
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn a_meshopt_file_survives_damage() {
    shake(
        "meshopt gltf",
        &quad("EXT_meshopt_compression"),
        ModelFormat::Gltf,
        None,
    );
    shake(
        "meshopt glb",
        &quad_file("KHR_meshopt_compression", true),
        ModelFormat::Glb,
        None,
    );
}
