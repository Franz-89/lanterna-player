//! Tests of the Blender reader: small files written by `builder` in the layouts of several Blender
//! versions, damaged files, and (ignored, needing `samples/models/blend`) real files against
//! Blender's own glTF export.

mod builder;
pub(in crate::model3d) mod files;
pub(in crate::model3d) mod limits;

use std::path::{Path, PathBuf};
use std::time::Instant;

use super::super::{ModelError, ModelFormat, Scene, TextureSource, UpAxis, Warning, load_bytes};
use super::{file, preview};
pub(in crate::model3d) use builder::{gzip, zstd};
use files::{Extras, Layout, scene as scene_file};

fn samples() -> PathBuf {
    std::env::var_os("LANTERNA_BLEND_SAMPLES")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples/models/blend"))
}

fn triangles(s: &Scene) -> usize {
    s.indices.len() / 3
}

fn open(bytes: &[u8]) -> Result<Scene, ModelError> {
    load_bytes(bytes, ModelFormat::Blend, None)
}

fn plain(layout: Layout) -> Vec<u8> {
    scene_file(layout, true, &Extras::default())
}

fn assert_model(scene: &Scene) {
    assert_eq!(scene.format, ModelFormat::Blend);
    assert_eq!(scene.up, UpAxis::Z);
    assert_eq!(triangles(scene), 3);
    assert_eq!(scene.bounds.min, [2.0, 0.0, 0.0]);
    assert_eq!(scene.bounds.max, [4.0, 2.0, 2.0]);
    assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
}

#[test]
fn every_layout_reads_the_same_model() {
    for layout in [
        Layout::Pointers,
        Layout::Layers,
        Layout::Attributes,
        Layout::Storage,
    ] {
        for wide in [true, false] {
            let bytes = scene_file(layout, wide, &Extras::default());
            let scene = open(&bytes).unwrap_or_else(|e| panic!("{layout:?} wide {wide}: {e}"));
            assert_model(&scene);
        }
    }
}

#[test]
fn compressed_files_read_like_plain_ones() {
    for layout in [Layout::Layers, Layout::Storage] {
        let bytes = plain(layout);
        assert_model(&open(&gzip(&bytes)).unwrap());
        // Many small frames and a seek table, as Blender writes them.
        assert_model(&open(&zstd(&bytes, 300)).unwrap());
        assert_model(&open(&zstd(&bytes, bytes.len())).unwrap());
    }
}

#[test]
fn a_file_that_unpacks_to_too_much_is_refused() {
    let zeros = vec![0u8; 1 << 20];
    for packed in [gzip(&zeros), zstd(&zeros, 1 << 16)] {
        assert!(file::unpack_up_to(&packed, 1 << 20, false).is_ok());
        assert!(file::unpack_up_to(&packed, (1 << 20) - 1, false).is_err());
        // The start of a file is enough for its preview.
        assert_eq!(file::unpack_up_to(&packed, 1000, true).unwrap().len(), 1000);
    }
}

#[test]
fn a_mesh_is_found_through_the_group_of_its_own_block() {
    // Both meshes keep their data at the same addresses, as freed memory is reused.
    for layout in [Layout::Layers, Layout::Attributes, Layout::Storage] {
        let extras = Extras {
            shared_addresses: true,
            ..Extras::default()
        };
        assert_model(&open(&scene_file(layout, true, &extras)).unwrap());
    }
}

#[test]
fn the_object_matrix_follows_parents() {
    // The triangle is at (0, 0, 1) in a parent scaled by 2 and moved to (2, 0, 0).
    let scene = open(&plain(Layout::Attributes)).unwrap();
    let top = scene
        .vertices
        .iter()
        .map(|v| v.position[2])
        .fold(f32::MIN, f32::max);
    assert_eq!(top, 2.0);
}

#[test]
fn enabled_modifiers_that_change_the_shape_are_counted() {
    let extras = Extras {
        modifiers: vec![
            ("SubsurfModifierData", 1),
            ("TriangulateModifierData", 1),
            ("SubsurfModifierData", 0),
        ],
        ..Extras::default()
    };
    let scene = open(&scene_file(Layout::Layers, true, &extras)).unwrap();
    assert_eq!(
        scene.warnings,
        [Warning::MissingModifiers {
            objects: 1,
            names: vec!["Subdivision".into()]
        }]
    );
    // Nothing but a modifier that keeps the shape: nothing is missing.
    let extras = Extras {
        modifiers: vec![("TriangulateModifierData", 1)],
        ..Extras::default()
    };
    assert!(
        open(&scene_file(Layout::Layers, true, &extras))
            .unwrap()
            .warnings
            .is_empty()
    );
}

#[test]
fn an_object_hidden_in_the_viewport_is_left_out() {
    let extras = Extras {
        hide_triangle: true,
        ..Extras::default()
    };
    for layout in [Layout::Pointers, Layout::Layers] {
        let scene = open(&scene_file(layout, true, &extras)).unwrap();
        assert_eq!(triangles(&scene), 2);
        assert_eq!(scene.bounds.max, [4.0, 2.0, 0.0]);
    }
}

#[test]
fn loops_of_parents_and_lists_end() {
    let extras = Extras {
        cycles: true,
        ..Extras::default()
    };
    for layout in [Layout::Pointers, Layout::Layers] {
        let scene = open(&scene_file(layout, true, &extras)).unwrap();
        assert_eq!(triangles(&scene), 3);
    }
}

#[test]
fn a_material_takes_its_values_and_its_packed_image_from_the_node() {
    let extras = Extras {
        material: true,
        ..Extras::default()
    };
    for layout in [Layout::Layers, Layout::Storage] {
        let scene = open(&scene_file(layout, true, &extras)).unwrap();
        assert_eq!(scene.materials.len(), 1);
        let m = &scene.materials[0];
        assert_eq!(m.name, "Shiny");
        assert_eq!(m.base_color, [0.2, 0.4, 0.6, 1.0]);
        assert_eq!((m.metallic, m.roughness), (0.5, 0.25));
        assert_eq!(m.emissive, [2.0, 0.0, 0.0]);
        let texture = m.base_color_texture.expect("the linked image");
        match &scene.textures[texture.texture as usize].source {
            TextureSource::Embedded { bytes, .. } => assert_eq!(&bytes[..4], &files::PNG[..4]),
            other => panic!("{other:?}"),
        }
        // The quad uses it, the triangle has none.
        assert!(scene.parts.iter().any(|p| p.material == Some(0)));
        assert!(scene.parts.iter().any(|p| p.material.is_none()));
    }
}

#[test]
fn the_preview_comes_top_row_first() {
    // Two rows: the bottom one (written first) is red, the top one blue.
    let pixels: Vec<u8> = [[255, 0, 0, 255]; 2]
        .into_iter()
        .chain([[0, 0, 255, 255]; 2])
        .flatten()
        .collect();
    let extras = Extras {
        preview: Some((2, 2, pixels)),
        ..Extras::default()
    };
    for layout in [Layout::Layers, Layout::Storage, Layout::Pointers] {
        let bytes = scene_file(layout, true, &extras);
        for file in [bytes.clone(), gzip(&bytes), zstd(&bytes, 500)] {
            let p = preview(&file).expect("a preview");
            assert_eq!((p.width, p.height), (2, 2));
            assert_eq!(&p.rgba[..4], &[0, 0, 255, 255]);
            assert_eq!(&p.rgba[8..12], &[255, 0, 0, 255]);
        }
    }
    assert!(preview(&plain(Layout::Layers)).is_none());
    assert!(preview(b"BLENDER").is_none());
    assert!(preview(b"not a blend file").is_none());
}

#[test]
fn files_that_are_not_blend_files_are_errors() {
    assert!(open(b"").is_err());
    assert!(open(b"BLENDER").is_err());
    assert!(open(b"BLENDER-v280").is_err());
    assert!(open(b"BLENDER17-01v0500").is_err());
    assert!(open(b"BLENDER99-02v0500").is_err());
    assert!(open(&[0x28, 0xb5, 0x2f, 0xfd, 0, 0]).is_err());
}

/// Bounds of a glb loaded from Blender's own export, turned from Y up back to Z up.
fn z_up(s: &Scene) -> ([f32; 3], [f32; 3]) {
    let (a, b) = (s.bounds.min, s.bounds.max);
    ([a[0], -b[2], a[1]], [b[0], -a[2], b[1]])
}

/// Our triangles and bounds against Blender's own glTF export without modifiers.
#[test]
#[ignore = "needs samples/models/blend"]
fn compare_with_blender_export() {
    let dir = samples();
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .expect("samples/models/blend")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "blend"))
        .collect();
    names.sort();
    for path in names {
        let bytes = std::fs::read(&path).unwrap();
        let started = Instant::now();
        let ours = load_bytes(&bytes, ModelFormat::Blend, path.parent());
        let took = started.elapsed();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let reference = std::fs::read(dir.join("ref").join(format!("{name}.glb")))
            .ok()
            .and_then(|b| load_bytes(&b, ModelFormat::Glb, None).ok());
        match (ours, reference) {
            (Ok(o), Some(r)) => {
                let (rmin, rmax) = z_up(&r);
                println!(
                    "{name:10} tris {:7} vs {:7}  min {:?} vs {:?}  max {:?} vs {:?}  warnings {:?}  {:?}",
                    triangles(&o),
                    triangles(&r),
                    o.bounds.min,
                    rmin,
                    o.bounds.max,
                    rmax,
                    o.warnings,
                    took
                );
            }
            (Ok(o), None) => println!("{name:10} tris {} (no reference) {:?}", triangles(&o), took),
            (Err(e), _) => println!("{name:10} FAILS: {e}"),
        }
    }
}

/// Per object: name, world bounds of its starting mesh and its triangles, as the reader sees them.
fn objects(bytes: &[u8]) -> Vec<(String, [f64; 6], usize)> {
    use super::{file, mesh, world};
    let data = file::unpack(bytes).unwrap();
    let f = file::File::parse(&data).unwrap();
    let collected = world::collect(&f);
    let mut out = Vec::new();
    for placed in &collected.placed {
        let name = placed
            .object
            .sub("id")
            .map(|i| i.string("name"))
            .unwrap_or_default()[2..]
            .to_owned();
        let Some(m) = placed.object.target_of("data", "Mesh") else {
            continue;
        };
        let d = mesh::read(&f, &m).unwrap();
        let mut b = [f64::MAX, f64::MAX, f64::MAX, f64::MIN, f64::MIN, f64::MIN];
        let mx = &placed.matrix;
        for p in &d.positions {
            for k in 0..3 {
                let v = f64::from(mx[k]) * f64::from(p[0])
                    + f64::from(mx[4 + k]) * f64::from(p[1])
                    + f64::from(mx[8 + k]) * f64::from(p[2])
                    + f64::from(mx[12 + k]);
                b[k] = b[k].min(v);
                b[3 + k] = b[3 + k].max(v);
            }
        }
        let tris = d
            .face_len
            .iter()
            .map(|&n| n.saturating_sub(2) as usize)
            .sum();
        out.push((name, b, tris));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Object by object against what Blender itself says about the visible meshes.
#[test]
#[ignore = "needs samples/models/blend"]
fn objects_match_blender() {
    let dir = samples();
    let mut bad = 0;
    for name in [
        "2_80",
        "2_90",
        "3_0",
        "3_5",
        "4_2",
        "5_2",
        "basic",
        "flags",
        "flags_zst",
    ] {
        let bytes = std::fs::read(dir.join(format!("{name}.blend"))).unwrap();
        let json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(dir.join("ref").join(format!("{name}.objects.json"))).unwrap(),
        )
        .unwrap();
        let ours = objects(&bytes);
        let theirs = json.as_object().unwrap();
        let mut seen = 0;
        for (n, b, t) in &ours {
            // A collection instance shows an object again somewhere else.
            if ours.iter().filter(|o| &o.0 == n).count() > 1 {
                continue;
            }
            let Some(r) = theirs.get(n) else {
                println!("{name}: {n} is shown but Blender hides it");
                bad += 1;
                continue;
            };
            seen += 1;
            let r: Vec<f64> = r
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let worst = (0..6).map(|k| (b[k] - r[k]).abs()).fold(0.0, f64::max);
            if worst > 1e-3 || *t as f64 != r[6] {
                println!("{name}: {n} off by {worst} (tris {t} vs {})", r[6]);
                bad += 1;
            }
        }
        for n in theirs.keys() {
            if !ours.iter().any(|o| &o.0 == n) {
                println!("{name}: {n} is missing");
                bad += 1;
            }
        }
        println!("{name}: {seen} objects compared");
    }
    assert_eq!(bad, 0);
}

/// Our normals against Blender's own export, vertex by vertex (same position, same direction).
#[test]
#[ignore = "needs samples/models/blend"]
fn normals_match_blender_export() {
    use std::collections::HashMap;
    let dir = samples();
    for name in ["basic", "flags", "3_5"] {
        let bytes = std::fs::read(dir.join(format!("{name}.blend"))).unwrap();
        let ours = load_bytes(&bytes, ModelFormat::Blend, Some(&dir)).unwrap();
        let reference = load_bytes(
            &std::fs::read(dir.join("ref").join(format!("{name}.glb"))).unwrap(),
            ModelFormat::Glb,
            None,
        )
        .unwrap();
        let key = |p: [f32; 3]| {
            [
                (p[0] * 500.0).round() as i64,
                (p[1] * 500.0).round() as i64,
                (p[2] * 500.0).round() as i64,
            ]
        };
        let mut theirs: HashMap<[i64; 3], Vec<[f32; 3]>> = HashMap::new();
        for v in &reference.vertices {
            // Y up to Z up.
            let p = [v.position[0], -v.position[2], v.position[1]];
            let n = [v.normal[0], -v.normal[2], v.normal[1]];
            theirs.entry(key(p)).or_default().push(n);
        }
        let (mut same, mut total) = (0usize, 0usize);
        for v in &ours.vertices {
            total += 1;
            let ok = theirs.get(&key(v.position)).is_some_and(|ns| {
                ns.iter()
                    .any(|n| n[0] * v.normal[0] + n[1] * v.normal[1] + n[2] * v.normal[2] > 0.995)
            });
            same += usize::from(ok);
        }
        println!("{name}: {same} of {total} vertices have Blender's normal");
    }
}

/// Colour attributes made by Blender 5.3: float and byte, on points and on corners.
#[test]
#[ignore = "needs samples/models/blend"]
fn colors_match_blender() {
    let dir = samples();
    let bytes = std::fs::read(dir.join("colors.blend")).unwrap();
    let scene = load_bytes(&bytes, ModelFormat::Blend, Some(&dir)).unwrap();
    assert!(!scene.vertices.is_empty());
    for v in &scene.vertices {
        for k in 0..4 {
            let d = i32::from(v.color[k]) - i32::from(files::COLOR_BYTES[k]);
            assert!(d.abs() <= 1, "{:?}", v.color);
        }
    }
    println!(
        "colors: {} vertices all {:?}",
        scene.vertices.len(),
        scene.vertices[0].color
    );
}

/// The leaves of a structure: offset and size of every member that is not itself a structure,
/// structures inside it (and the first few elements of arrays of them) opened up.
fn leaves(
    dna: &super::dna::Dna,
    index: usize,
    base: usize,
    nest: usize,
    out: &mut Vec<(usize, usize)>,
) {
    let st = &dna.structs[index];
    for f in &st.fields {
        match f.struct_index {
            Some(inner) if nest < 4 && dna.structs[inner].size > 0 => {
                let each = dna.structs[inner].size;
                for k in 0..(f.size / each).min(4) {
                    leaves(dna, inner, base + f.offset + k * each, nest + 1, out);
                }
            }
            _ => out.push((base + f.offset, f.size)),
        }
    }
}

/// Calls `f` with `bytes` damaged one member at a time: every member of the first two structures
/// of every block set to zero, all ones, a large count, and the address of another block (pointers to the wrong kind of block, loops). Returns how many files were made.
pub(in crate::model3d) fn for_each_field_mutation(
    bytes: &[u8],
    every: usize,
    mut f: impl FnMut(&[u8]),
) -> usize {
    let parsed = file::File::parse(bytes).expect("a valid file to damage");
    let addresses: Vec<u64> = parsed
        .blocks
        .iter()
        .map(|b| b.old)
        .filter(|&a| a != 0)
        .collect();
    let mut copy = bytes.to_vec();
    let mut made = 0;
    let mut counter = 0usize;
    for (number, block) in parsed.blocks.iter().enumerate() {
        let index = block.sdna as usize;
        if block.code == *b"DNA1" || index == 0 || index >= parsed.dna.structs.len() {
            continue;
        }
        let size = parsed.dna.structs[index].size;
        if size == 0 {
            continue;
        }
        for element in 0..(block.len / size).min(2) {
            let mut members = Vec::new();
            leaves(&parsed.dna, index, element * size, 0, &mut members);
            for (offset, width) in members {
                let width = width.min(8);
                let at = block.start + offset;
                if width == 0 || at + width > bytes.len() {
                    continue;
                }
                for k in 0..4 {
                    let value: u64 = match k {
                        0 => 0,
                        1 => u64::MAX,
                        2 => 0x7FFF_FFFF,
                        _ => addresses[(number * 7 + element + 3) % addresses.len()],
                    };
                    let le = value.to_le_bytes();
                    let be = value.to_be_bytes();
                    let cut = if parsed.le {
                        &le[..width]
                    } else {
                        &be[8 - width..]
                    };
                    counter += 1;
                    // A fixed sample: every `every`th member and value.
                    if !counter.is_multiple_of(every) {
                        continue;
                    }
                    copy[at..at + width].copy_from_slice(cut);
                    f(&copy);
                    made += 1;
                }
                copy[at..at + width].copy_from_slice(&bytes[at..at + width]);
            }
        }
    }
    made
}

/// `bytes` with the member `field` of the first block holding a `structure` set to `value`.
pub(in crate::model3d) fn with_member(
    bytes: &[u8],
    structure: &str,
    field: &str,
    value: i64,
) -> Vec<u8> {
    let parsed = file::File::parse(bytes).unwrap();
    let index = parsed.dna.index_of(structure).unwrap();
    let block = parsed
        .blocks
        .iter()
        .find(|b| b.sdna as usize == index)
        .unwrap();
    let member = parsed.dna.structs[index].field(field).unwrap();
    let mut out = bytes.to_vec();
    let at = block.start + member.offset;
    let le = value.to_le_bytes();
    let be = value.to_be_bytes();
    let w = member.size.min(8);
    out[at..at + w].copy_from_slice(if parsed.le { &le[..w] } else { &be[8 - w..] });
    out
}
