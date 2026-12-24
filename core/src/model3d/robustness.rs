//! Damaged and hostile files: for every format, a small valid file is cut at every length and
//! mutated a few thousand times (fixed seed, no dependency). Whatever comes out must be a scene or
//! a `ModelError`, never a panic, and it must come quickly.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::Instant;

use super::testing::{ascii_stl, binary_stl, cube};
use super::{ModelFormat, load_bytes};

const MUTATIONS: usize = 3000;

/// xorshift64*: the same sequence on every run and platform.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// A copy of `bytes` with one to four bytes (sometimes a run) replaced, or a chunk deleted or
/// repeated.
fn mutate(bytes: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut out = bytes.to_vec();
    if out.is_empty() {
        return out;
    }
    const SPECIAL: [u8; 8] = [0x00, 0xFF, 0x7F, 0x80, b'9', b'-', b' ', b'\n'];
    match rng.below(10) {
        0 => {
            let at = rng.below(out.len());
            let n = 1 + rng.below(16);
            out.drain(at..(at + n).min(out.len()));
        }
        1 => {
            let at = rng.below(out.len());
            let n = 1 + rng.below(32).min(out.len() - at);
            let chunk: Vec<u8> = out[at..(at + n).min(out.len())].to_vec();
            out.splice(at..at, chunk);
        }
        _ => {
            for _ in 0..1 + rng.below(4) {
                let at = rng.below(out.len());
                out[at] = if rng.below(2) == 0 {
                    SPECIAL[rng.below(SPECIAL.len())]
                } else {
                    rng.next() as u8
                };
            }
        }
    }
    out
}

fn attempt(name: &str, case: &str, bytes: &[u8], format: ModelFormat, dir: Option<&Path>) {
    let started = Instant::now();
    let result = catch_unwind(AssertUnwindSafe(|| load_bytes(bytes, format, dir)));
    assert!(result.is_ok(), "{name}: {case} panicked");
    assert!(
        started.elapsed().as_secs() < 5,
        "{name}: {case} took {:?}",
        started.elapsed()
    );
}

/// Every truncation and `MUTATIONS` mutations of `valid`; `valid` itself must load.
pub(super) fn shake(name: &str, valid: &[u8], format: ModelFormat, dir: Option<&Path>) {
    load_bytes(valid, format, dir).unwrap_or_else(|e| panic!("{name}: the fixture fails: {e}"));
    for cut in 0..valid.len() {
        attempt(name, &format!("cut at {cut}"), &valid[..cut], format, dir);
    }
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ valid.len() as u64);
    for i in 0..MUTATIONS {
        let mut bytes = mutate(valid, &mut rng);
        // Some mutations are applied twice: damage on top of damage.
        if i % 4 == 0 {
            bytes = mutate(&bytes, &mut rng);
        }
        attempt(name, &format!("mutation {i}"), &bytes, format, dir);
    }
}

fn base64(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for k in 0..=chunk.len() {
            out.push(A[(n >> (18 - 6 * k) & 63) as usize] as char);
        }
        for _ in chunk.len() + 1..4 {
            out.push('=');
        }
    }
    out
}

/// Positions, uvs and indices of a quad as one glTF buffer.
fn gltf_buffer() -> Vec<u8> {
    let mut bin = Vec::new();
    for v in [
        [0.0f32, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ] {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    for uv in [[0.0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]] {
        for c in uv {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    for i in [0u16, 1, 2, 0, 2, 3] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    bin
}

const GLTF_JSON: &str = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
"nodes":[{"mesh":0,"translation":[1,2,3],"children":[1]},{"mesh":0,"scale":[2,2,2]}],
"meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"indices":2,"material":0}]}],
"materials":[{"pbrMetallicRoughness":{"baseColorFactor":[1,0.5,0.5,1],"baseColorTexture":{"index":0}}}],
"textures":[{"source":0,"sampler":0}],"samplers":[{"wrapS":33071}],"images":[{"uri":"tex.png"}],
"buffers":[{"byteLength":92,"uri":"BUFFER"}],
"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":48},{"buffer":0,"byteOffset":48,"byteLength":32},{"buffer":0,"byteOffset":80,"byteLength":12}],
"accessors":[{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
{"bufferView":1,"componentType":5126,"count":4,"type":"VEC2"},
{"bufferView":2,"componentType":5123,"count":6,"type":"SCALAR"}]}"#;

fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
    let mut json = json.as_bytes().to_vec();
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

fn ply_ascii() -> Vec<u8> {
    b"ply\nformat ascii 1.0\ncomment test\nelement vertex 4\nproperty float x\nproperty float y\n\
property float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nproperty float s\nproperty float t\n\
element face 2\nproperty list uchar int vertex_indices\nend_header\n\
0 0 0 255 0 0 0 0\n1 0 0 0 255 0 1 0\n1 1 0 0 0 255 1 1\n0 1 0 9 9 9 0 1\n3 0 1 2\n3 0 2 3\n"
        .to_vec()
}

fn ply_binary(big: bool) -> Vec<u8> {
    let format = if big {
        "binary_big_endian"
    } else {
        "binary_little_endian"
    };
    let mut out = format!(
        "ply\nformat {format} 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\n\
         property uchar red\nproperty uchar green\nproperty uchar blue\n\
         element face 2\nproperty list uchar uint vertex_indices\nend_header\n"
    )
    .into_bytes();
    let f32_bytes = |v: f32| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let u32_bytes = |v: u32| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    for (p, c) in [
        ([0.0, 0.0, 0.0], [255u8, 0, 0]),
        ([1.0, 0.0, 0.0], [0, 255, 0]),
        ([1.0, 1.0, 0.0], [0, 0, 255]),
        ([0.0, 1.0, 0.0], [9, 9, 9]),
    ] {
        for v in p {
            out.extend_from_slice(&f32_bytes(v));
        }
        out.extend_from_slice(&c);
    }
    for face in [[0u32, 1, 2], [0, 2, 3]] {
        out.push(3);
        for i in face {
            out.extend_from_slice(&u32_bytes(i));
        }
    }
    out
}

const OBJ: &str = "# a quad\nmtllib lib.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0 0.5 0.5 0.5\nv 0 1 0\n\
vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 0 0 1\ng quad\nusemtl wood\n\
f 1/1/1 2/2/1 3/3/1 4/4/1\nusemtl plain\nf -4 -3 -2\nf 1 \\\n 3 4\nl 1 2\n";

/// A folder with the library and texture the OBJ and glTF fixtures name.
fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("lib.mtl"),
        "newmtl wood\nKd 0.8 0.6 0.4\nKe 0 0 0\nNs 50\nd 0.9\nmap_Kd -clamp on tex.png\n\
         newmtl plain\nKd 0.2 0.2 0.2\nillum 0\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("tex.png"), b"not really a png").unwrap();
    dir
}

#[test]
fn stl_survives_damage() {
    shake(
        "binary stl",
        &binary_stl(b"made by a test", &cube()),
        ModelFormat::Stl,
        None,
    );
    shake(
        "ascii stl",
        ascii_stl(&cube()).as_bytes(),
        ModelFormat::Stl,
        None,
    );
}

#[test]
fn ply_survives_damage() {
    shake("ascii ply", &ply_ascii(), ModelFormat::Ply, None);
    shake(
        "little endian ply",
        &ply_binary(false),
        ModelFormat::Ply,
        None,
    );
    shake("big endian ply", &ply_binary(true), ModelFormat::Ply, None);
}

#[test]
fn obj_survives_damage() {
    let dir = folder();
    shake("obj", OBJ.as_bytes(), ModelFormat::Obj, Some(dir.path()));
    shake("obj without folder", OBJ.as_bytes(), ModelFormat::Obj, None);
}

#[test]
fn gltf_survives_damage() {
    let dir = folder();
    let bin = gltf_buffer();
    let uri = format!("data:application/octet-stream;base64,{}", base64(&bin));
    let json = GLTF_JSON.replace("BUFFER", &uri);
    shake("gltf", json.as_bytes(), ModelFormat::Gltf, Some(dir.path()));
    let json = GLTF_JSON.replace(r#","uri":"BUFFER""#, "");
    shake("glb", &glb(&json, &bin), ModelFormat::Glb, Some(dir.path()));
}

#[test]
fn blend_survives_damage() {
    use super::blend::tests::files::{Extras, Layout, scene};
    let extras = Extras {
        material: true,
        modifiers: vec![("SubsurfModifierData", 1)],
        preview: Some((1, 1, vec![9, 9, 9, 255])),
        ..Extras::default()
    };
    for layout in [
        Layout::Pointers,
        Layout::Layers,
        Layout::Attributes,
        Layout::Storage,
    ] {
        let bytes = scene(layout, true, &extras);
        shake(
            &format!("blend {layout:?}"),
            &bytes,
            ModelFormat::Blend,
            None,
        );
    }
    // Damage inside a compressed file is mostly found by the decompressor.
    let bytes = scene(Layout::Storage, true, &extras);
    let zipped = super::blend::tests::gzip(&bytes);
    shake("gzip blend", &zipped, ModelFormat::Blend, None);
    let zst = super::blend::tests::zstd(&bytes, 700);
    shake("zstd blend", &zst, ModelFormat::Blend, None);
}

/// A file damaged one member at a time (pointers into other blocks, counts, sizes), through every
/// entry point of the reader; `every` takes every nth damage only.
fn blend_member_damage(every: usize) -> usize {
    use super::blend::tests::files::{Colors, Extras, Layout, instancing, scene};
    use super::blend::tests::for_each_field_mutation;
    use super::blend::tests::limits::paths_file;
    let extras = Extras {
        material: true,
        modifiers: vec![("SubsurfModifierData", 1)],
        preview: Some((1, 1, vec![9, 9, 9, 255])),
        dag: 3,
        colors: Some(Colors {
            corner: true,
            byte: false,
        }),
        ..Extras::default()
    };
    let mut files = vec![
        ("instances", instancing(3)),
        (
            "paths",
            paths_file(&["//a.png", "\\\\host\\a"], &["//lib.blend"], &[b"//x\0"]),
        ),
    ];
    for layout in [
        Layout::Pointers,
        Layout::Layers,
        Layout::Attributes,
        Layout::Storage,
    ] {
        files.push(("scene", scene(layout, true, &extras)));
    }
    let mut total = 0;
    for (name, bytes) in files {
        total += for_each_field_mutation(&bytes, every, |damaged| {
            let result = catch_unwind(AssertUnwindSafe(|| {
                let _ = load_bytes(damaged, ModelFormat::Blend, None);
                let _ = super::blend::names_network_paths(damaged);
                let _ = super::blend::preview(damaged);
            }));
            assert!(result.is_ok(), "{name}: a damaged member panicked");
        });
    }
    total
}

#[test]
fn blend_survives_damage_to_sampled_members() {
    assert!(blend_member_damage(9) > 300);
}

#[test]
#[ignore = "the full sweep of members takes a minute in a debug build"]
fn blend_survives_damage_to_every_member() {
    assert!(blend_member_damage(1) > 3000);
}

#[test]
fn fbx_survives_damage() {
    let [ascii, binary] = super::fbx::tests::both(&super::fbx::tests::sample());
    shake("ascii fbx", &ascii, ModelFormat::Fbx, None);
    shake("binary fbx", &binary, ModelFormat::Fbx, None);
}

#[test]
fn threemf_survives_damage() {
    use super::threemf::tests::{model, package};
    let part = model(
        r#"<object id="1" type="model"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="1" y="1" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object><object id="2"><components><component objectid="1" transform="1 0 0 0 1 0 0 0 1 1 2 3"/></components></object>"#,
        r#"<item objectid="2"/>"#,
    );
    shake(
        "deflated 3mf",
        &package(&part, true),
        ModelFormat::ThreeMf,
        None,
    );
    shake(
        "stored 3mf",
        &package(&part, false),
        ModelFormat::ThreeMf,
        None,
    );
}

const USDA: &str = "#usda 1.0\n(\n    upAxis = \"Z\"\n)\n\ndef Xform \"Root\"\n{\n    double3 xformOp:translate = (1, 2, 3)\n    uniform token[] xformOpOrder = [\"xformOp:translate\"]\n\n    def Mesh \"Tri\"\n    {\n        int[] faceVertexCounts = [3]\n        int[] faceVertexIndices = [0, 1, 2]\n        point3f[] points = [(0, 0, 0), (1, 0, 0), (1, 1, 0)]\n    }\n}\n";

#[test]
fn usd_survives_damage() {
    shake("usda", USDA.as_bytes(), ModelFormat::Usd, None);
    let package = super::threemf::tests::zip(&[("scene.usda", USDA.as_bytes(), true)]);
    shake("usdz", &package, ModelFormat::Usdz, None);
}

/// A PLY cloud with colours and normals, or a Gaussian splat when `splat` is set.
fn ply_cloud(format: &str, splat: bool) -> Vec<u8> {
    let big = format.ends_with("big_endian");
    let extra = if splat {
        "property float f_dc_0\nproperty float f_dc_1\nproperty float f_dc_2\nproperty float opacity\n"
    } else {
        "property float nx\nproperty float ny\nproperty float nz\nproperty uchar red\nproperty uchar green\nproperty uchar blue\n"
    };
    let mut out = format!(
        "ply\nformat {format} 1.0\nelement vertex 6\nproperty float x\nproperty float y\nproperty float z\n{extra}end_header\n"
    )
    .into_bytes();
    for i in 0..6u8 {
        let mut values = vec![f32::from(i), f32::from(i) * 0.5, 1.0];
        let tail: Vec<u8> = if splat {
            values.extend([0.1, 0.2, 0.3, if i == 4 { -9.0 } else { 2.0 }]);
            Vec::new()
        } else {
            values.extend([0.0, 0.0, 1.0]);
            vec![i * 40, 255 - i * 40, 7]
        };
        if format == "ascii" {
            let text: Vec<String> = values.iter().map(f32::to_string).collect();
            let tail: Vec<String> = tail.iter().map(u8::to_string).collect();
            out.extend_from_slice(format!("{} {}\n", text.join(" "), tail.join(" ")).as_bytes());
        } else {
            for v in values {
                out.extend_from_slice(&if big {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                });
            }
            out.extend_from_slice(&tail);
        }
    }
    out
}

#[test]
fn clouds_survive_damage() {
    for format in ["ascii", "binary_little_endian", "binary_big_endian"] {
        shake(
            &format!("{format} cloud"),
            &ply_cloud(format, false),
            ModelFormat::Ply,
            None,
        );
        shake(
            &format!("{format} splat"),
            &ply_cloud(format, true),
            ModelFormat::Ply,
            None,
        );
    }
    let obj = "v 0 0 0 1 0 0\nv 1 0 0\nv 1 1 0\nvn 0 0 1\nvn 0 1 0\nvn 1 0 0\n";
    shake("obj cloud", obj.as_bytes(), ModelFormat::Obj, None);
    let json = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0,"scale":[2,2,2]}],
"meshes":[{"primitives":[{"attributes":{"POSITION":0},"mode":0}]}],
"buffers":[{"byteLength":36,"uri":"BUFFER"}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36}],
"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]}"#;
    let bin = gltf_buffer();
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        base64(&bin[..36])
    );
    shake(
        "gltf points",
        json.replace("BUFFER", &uri).as_bytes(),
        ModelFormat::Gltf,
        None,
    );
}
