//! Hostile and heavy files: shared collections and instances, work budgets, block counts, paths
//! that name other machines, colours, previews read from disk.

use std::path::Path;

use super::builder::{Blend, Head, V, gzip, zstd};
use super::files::{self, COLOR_BYTES, Colors, Extras, Layout, dna, forest, instancing, scene};
use super::{open, triangles};
use crate::model3d::ModelError;
use crate::model3d::blend::file::{File, MAX_BLOCKS};
use crate::model3d::blend::network::is_network_path;
use crate::model3d::blend::world::{collect, collect_within, modifier_name};
use crate::model3d::blend::{links_network_path, names_network_paths, preview_file};

#[test]
fn collections_held_twice_by_each_level_are_visited_once() {
    for without_layer in [false, true] {
        let extras = Extras {
            dag: 32,
            without_layer,
            ..Extras::default()
        };
        let bytes = scene(Layout::Layers, true, &extras);
        let file = File::parse(&bytes).unwrap();
        let collected = collect(&file);
        // A few collections per level; walking every path would take 2^32 steps.
        assert!(collected.scene_work < 200, "{}", collected.scene_work);
        assert_eq!(collected.placed.len(), 2);
        assert_eq!(triangles(&open(&bytes).unwrap()), 3);
    }
}

#[test]
fn instances_that_show_themselves_are_cut_by_a_budget() {
    // Ten empties, each showing a collection of the same ten: 10^8 visits without a budget.
    let bytes = instancing(10);
    assert!(matches!(open(&bytes), Err(ModelError::Empty)));
    let file = File::parse(&bytes).unwrap();
    for budget in [1000, 50_000] {
        let collected = collect_within(&file, budget);
        assert!(collected.placed.is_empty());
        assert!(collected.skipped > 0);
        assert!(collected.visits <= budget + 20, "{}", collected.visits);
    }
    // A small fan of instances is all walked: nothing is cut.
    let bytes = instancing(2);
    let file = File::parse(&bytes).unwrap();
    let collected = collect(&file);
    assert_eq!(collected.skipped, 0);
    assert!(collected.visits > 100);
}

#[test]
fn polygons_are_ear_clipped_until_the_budget_is_spent_and_fanned_after() {
    use crate::model3d::blend::mesh::MeshData;
    use crate::model3d::blend::shape::{Clipping, build_within};
    let star: Vec<[f32; 3]> = (0..200)
        .map(|i| {
            let (s, c) = (i as f32 * std::f32::consts::TAU / 200.0).sin_cos();
            let r = if i % 2 == 0 { 1.0 } else { 0.4 };
            [r * c, r * s, 0.0]
        })
        .collect();
    let faces = 40usize;
    let data = MeshData {
        positions: star,
        corner_vert: (0..faces).flat_map(|_| 0..200u32).collect(),
        face_start: (0..faces as u32).map(|f| f * 200).collect(),
        face_len: vec![200; faces],
        material: Vec::new(),
        flat: vec![true; faces],
        sharp_edges: Vec::new(),
        smooth_cos: None,
        uv: Vec::new(),
        color: Vec::new(),
    };
    let (shape, none) = build_within(&data, false, 0).unwrap();
    assert_eq!(
        none,
        Clipping {
            clipped: 0,
            fanned: faces
        }
    );
    assert_eq!(shape.indices.len(), faces * 198 * 3);
    let (shape, some) = build_within(&data, false, 100_000).unwrap();
    assert_eq!(some.clipped + some.fanned, faces);
    assert!(some.clipped >= 1 && some.fanned >= 1, "{some:?}");
    assert_eq!(shape.indices.len(), faces * 198 * 3);
    let (_, all) = build_within(&data, false, u64::MAX).unwrap();
    assert_eq!(all.fanned, 0);
}

#[test]
fn a_file_of_too_many_blocks_is_refused() {
    let dna = dna(true, 8);
    let mut b = Blend::new(&dna, Head::Old64, "280");
    for _ in 0..100 {
        b.raw("DATA", 0, 0, 0, Vec::new());
    }
    let bytes = b.finish();
    assert!(File::parse_within(&bytes, 200).is_ok());
    assert!(File::parse_within(&bytes, 50).is_err());
    const { assert!(MAX_BLOCKS >= 1 << 20) };
}

#[test]
fn a_modifier_name_from_the_file_is_plain_text_or_nothing() {
    assert_eq!(
        modifier_name("SubsurfModifierData").as_deref(),
        Some("Subdivision")
    );
    assert_eq!(
        modifier_name("MirrorModifierData").as_deref(),
        Some("Mirror")
    );
    assert_eq!(
        modifier_name("SimpleDeformModifierData").as_deref(),
        Some("Simple Deform")
    );
    assert_eq!(modifier_name("Bad\u{202e}Modifier"), None);
    assert_eq!(modifier_name("Evil<b>ModifierData"), None);
    assert_eq!(modifier_name("ModifierData"), None);
    assert_eq!(modifier_name(&"A".repeat(40)), None);
    assert_eq!(modifier_name("\u{e9}tonnantModifierData"), None);
}

#[test]
fn vertex_colors_are_read_in_every_layout() {
    for layout in [Layout::Layers, Layout::Attributes, Layout::Storage] {
        for corner in [false, true] {
            for byte in [false, true] {
                let extras = Extras {
                    material: true,
                    vertex_color_material: true,
                    colors: Some(Colors { corner, byte }),
                    ..Extras::default()
                };
                let scene = open(&scene(layout, true, &extras)).unwrap();
                let coloured: Vec<_> = scene
                    .vertices
                    .iter()
                    .filter(|v| v.color != [255; 4])
                    .collect();
                assert_eq!(coloured.len(), 4, "{layout:?} corner {corner} byte {byte}");
                for v in coloured {
                    for k in 0..4 {
                        let d = i32::from(v.color[k]) - i32::from(COLOR_BYTES[k]);
                        assert!(
                            d.abs() <= 1,
                            "{layout:?} corner {corner} byte {byte}: {:?}",
                            v.color
                        );
                    }
                }
            }
        }
    }
}

// ---- paths on the network ------------------------------------------------------------------

#[test]
fn paths_that_name_another_machine() {
    for path in [
        "\\\\host\\share\\a.png",
        "//\\host/share",
        "/\\host\\share",
        "\\/host/share",
        "\\\\\u{e9}host\\share",
        "\\\\\u{e9}",
        "///host/share",
        "//\\host",
        "\\\\\\host\\share",
        "\\\\?\\UNC\\host\\share",
        "\\\\.\\pipe\\x",
        "http://host/x.png",
        "HTTPS://host/x.png",
        "smb://nas/x",
        "file://nas/x",
        "ftp://h/x",
    ] {
        assert!(is_network_path(path.as_bytes()), "{path}");
    }
    for path in [
        "",
        "//",
        "//textures/a.png",
        "//a",
        "//..\\a",
        "C:\\x\\y.png",
        "\\\\?\\C:\\x",
        "file:///C:/x",
        "file://localhost/x",
        "../../x.png",
        "textures\\a.png",
        "/home/u/a.png",
        "\\x",
        "https:/x",
        "gopher://x/y",
        "\\\\",
        "\\\\\u{1}\u{2}",
    ] {
        assert!(!is_network_path(path.as_bytes()), "{path:?}");
    }
}

/// A file holding `Image` and `Library` blocks with the given paths, and raw blocks.
pub(in crate::model3d) fn paths_file(
    images: &[&str],
    libraries: &[&str],
    raw: &[&[u8]],
) -> Vec<u8> {
    let dna = dna(true, 8);
    let mut b = Blend::new(&dna, Head::Old64, "280");
    let mut at = 0x1000u64;
    for p in images {
        let id = dna.emit("ID", &[("name", V::S("IMpicture"))]);
        b.add("IM", "Image", at, &[("id", V::B(&id)), ("name", V::S(p))]);
        at += 0x1000;
    }
    for p in libraries {
        let id = dna.emit("ID", &[("name", V::S("LIlibrary"))]);
        b.add(
            "LI",
            "Library",
            at,
            &[("id", V::B(&id)), ("filepath", V::S(p))],
        );
        at += 0x1000;
    }
    for data in raw {
        b.bytes(at, data.to_vec());
        at += 0x1000;
    }
    b.finish()
}

/// Bytes that look like floats, from a fixed seed.
fn noise(len: usize) -> Vec<u8> {
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

#[test]
fn only_the_places_that_hold_paths_are_looked_at() {
    assert!(!names_network_paths(&paths_file(&["//a.png"], &[], &[])));
    assert!(names_network_paths(&paths_file(
        &["\\\\host\\a.png"],
        &[],
        &[]
    )));
    assert!(names_network_paths(&paths_file(
        &[],
        &["/\\host\\lib.blend"],
        &[]
    )));
    // A string kept in a block of its own (a custom property, a `char *`).
    assert!(names_network_paths(&paths_file(
        &[],
        &[],
        &[b"\\\\host\\share\0"]
    )));
    assert!(!names_network_paths(&paths_file(&[], &[], &[b"//a\0"])));
    // Data that is not a path: 4 MB of floats (many starts of blocks), a packed picture.
    let mut picture = files::PNG.to_vec();
    picture.extend(noise(1 << 20));
    let floats = noise(4 << 20);
    assert!(!names_network_paths(&paths_file(
        &["//a.png"],
        &[],
        &[&floats, &picture]
    )));
    let many: Vec<Vec<u8>> = (0..2000).map(|i| noise(64 + i % 7)).collect();
    let refs: Vec<&[u8]> = many.iter().map(|v| v.as_slice()).collect();
    assert!(!names_network_paths(&paths_file(&[], &[], &refs)));
    // The same text in the middle of data is not a path.
    let mut inside = noise(100);
    inside.extend(b"\\\\host\\share\0");
    assert!(!names_network_paths(&paths_file(&[], &[], &[&inside])));
    // Compressed and damaged files.
    let bad = paths_file(&["\\\\host\\a.png"], &[], &[]);
    assert!(names_network_paths(&gzip(&bad)));
    assert!(names_network_paths(&zstd(&bad, 300)));
    assert!(names_network_paths(&[0x1f, 0x8b, 1, 2, 3]));
    assert!(names_network_paths(b"BLENDER"));
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

#[test]
fn linked_libraries_are_followed_beside_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let main = paths_file(&[], &["//lib.blend"], &[]);
    let main_path = write(d, "main.blend", &main);
    // A library that cannot be read is fine.
    assert!(!links_network_path(&main_path, &main));
    write(d, "lib.blend", b"garbage");
    assert!(!links_network_path(&main_path, &main));
    // A library that names a network path is not.
    write(d, "lib.blend", &paths_file(&["\\\\host\\a.png"], &[], &[]));
    assert!(links_network_path(&main_path, &main));
    assert!(!names_network_paths(&main));
    // Two levels down, compressed.
    write(
        d,
        "lib.blend",
        &gzip(&paths_file(&[], &["//deep/lib2.blend"], &[])),
    );
    std::fs::create_dir(d.join("deep")).unwrap();
    write(
        d,
        "deep/lib2.blend",
        &paths_file(&["smb://nas/x"], &[], &[]),
    );
    assert!(links_network_path(&main_path, &main));
    // An absolute path.
    let abs = d.join("deep/lib2.blend");
    let main = paths_file(&[], &[abs.to_str().unwrap()], &[]);
    assert!(links_network_path(&main_path, &main));
}

#[test]
fn libraries_that_link_each_other_end() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let a = paths_file(&[], &["//b.blend", "//a.blend", "//missing.blend"], &[]);
    let a_path = write(d, "a.blend", &a);
    write(
        d,
        "b.blend",
        &paths_file(&[], &["//a.blend", "//b.blend"], &[]),
    );
    assert!(!links_network_path(&a_path, &a));
}

#[test]
fn too_many_libraries_are_not_vouched_for() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let clean = paths_file(&["//a.png"], &[], &[]);
    let names: Vec<String> = (0..70).map(|i| format!("//lib{i}.blend")).collect();
    for i in 0..70 {
        write(d, &format!("lib{i}.blend"), &clean);
    }
    let few: Vec<&str> = names[..10].iter().map(|s| s.as_str()).collect();
    let main = paths_file(&[], &few, &[]);
    let main_path = write(d, "main.blend", &main);
    assert!(!links_network_path(&main_path, &main));
    let all: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let main = paths_file(&[], &all, &[]);
    assert!(links_network_path(&main_path, &main));
}

// ---- previews read from disk ---------------------------------------------------------------

#[test]
fn a_preview_is_read_from_the_start_of_a_big_file() {
    let dir = tempfile::tempdir().unwrap();
    let extras = Extras {
        preview: Some((2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8])),
        ..Extras::default()
    };
    let mut bytes = scene(Layout::Storage, true, &extras);
    // Far more after the preview than the reader may take.
    bytes.extend(noise(12 << 20));
    for (name, file) in [
        ("plain.blend", bytes.clone()),
        ("gz.blend", gzip(&bytes)),
        ("zst.blend", zstd(&bytes, 4000)),
    ] {
        let path = write(dir.path(), name, &file);
        let p = preview_file(&path).unwrap_or_else(|| panic!("{name}"));
        assert_eq!((p.width, p.height), (2, 1));
        assert_eq!(p.rgba, [1, 2, 3, 4, 5, 6, 7, 8]);
    }
    assert!(preview_file(&dir.path().join("missing.blend")).is_none());
}

#[test]
fn a_mesh_that_declares_far_more_than_it_holds_is_refused_without_the_memory() {
    for layout in [Layout::Layers, Layout::Attributes, Layout::Storage] {
        let bytes = scene(layout, true, &Extras::default());
        for field in ["totvert", "totpoly", "totloop"] {
            for value in [i64::from(i32::MAX), 1 << 24, 5000, -1] {
                let damaged = super::super::tests::with_member(&bytes, "Mesh", field, value);
                let result = open(&damaged);
                // The first mesh is the quad; the triangle may still show.
                if let Ok(scene) = result {
                    assert!(triangles(&scene) <= 1);
                }
            }
        }
    }
}

#[test]
fn a_hundred_thousand_instances_of_one_collection_are_all_placed() {
    let bytes = forest(100_000, None);
    let started = std::time::Instant::now();
    let scene = open(&bytes).unwrap();
    assert_eq!(triangles(&scene), 100_000);
    // Printed, not asserted: it depends on the machine.
    eprintln!(
        "forest of 100000 instances loaded in {:?}",
        started.elapsed()
    );
}

#[test]
fn a_child_shared_by_many_collections_is_charged_to_the_budget() {
    // A hundred collections, each holding the same child of 2000 entries: 200,000 steps.
    let bytes = forest(100, Some(2000));
    let file = File::parse(&bytes).unwrap();
    let collected = collect_within(&file, 5000);
    assert!(
        collected.skipped > 0,
        "the shared child was walked for free"
    );
    assert!(collected.visits <= 5000 + 2100, "{}", collected.visits);
    let all = collect_within(&file, 1 << 22);
    assert_eq!(all.skipped, 0);
}

/// A file holding a library packed in itself.
fn packed_library(inner: &[u8]) -> Vec<u8> {
    let dna = dna(true, 8);
    let mut b = Blend::new(&dna, Head::Old64, "280");
    let id = dna.emit("ID", &[("name", V::S("LIlibrary"))]);
    b.add(
        "LI",
        "Library",
        0x1000,
        &[
            ("id", V::B(&id)),
            ("filepath", V::S("//packed.blend")),
            ("packedfile", V::P(0x2000)),
        ],
    );
    b.add(
        "DATA",
        "PackedFile",
        0x2000,
        &[("size", V::I(inner.len() as i64)), ("data", V::P(0x3000))],
    );
    b.bytes(0x3000, inner.to_vec());
    b.finish()
}

#[test]
fn a_packed_library_is_looked_into_like_a_linked_one() {
    let bad = paths_file(&["\\\\host\\a.png"], &[], &[]);
    let clean = paths_file(&["//a.png"], &[], &[]);
    assert!(names_network_paths(&packed_library(&bad)));
    assert!(names_network_paths(&packed_library(&gzip(&bad))));
    assert!(!names_network_paths(&packed_library(&clean)));
    // Packed in a packed library, and in a linked file.
    assert!(names_network_paths(&packed_library(&packed_library(&bad))));
    let dir = tempfile::tempdir().unwrap();
    let outer = paths_file(&[], &["//lib.blend"], &[]);
    let outer_path = write(dir.path(), "main.blend", &outer);
    write(dir.path(), "lib.blend", &packed_library(&bad));
    assert!(links_network_path(&outer_path, &outer));
    // A packed file that is not all there is not vouched for.
    let mut cut = packed_library(&clean);
    cut.truncate(cut.len() - 40);
    assert!(open(&cut).is_err());
    // Nesting without end is stopped by the limit on files.
    let mut nested = clean.clone();
    for _ in 0..70 {
        nested = packed_library(&nested);
    }
    assert!(names_network_paths(&nested));
}

#[test]
fn text_arrays_in_long_arrays_of_structures_are_all_looked_at() {
    use super::builder::Dna;
    let dna = Dna::new(
        true,
        8,
        &[
            ("Link", &["void *next"]),
            ("Slot", &["char path[64]"]),
            ("Holder", &["Slot slots[12]"]),
        ],
    );
    let make = |slot: usize, path: &str| {
        let mut b = Blend::new(&dna, Head::Old64, "280");
        let mut slots = vec![0u8; 12 * 64];
        slots[slot * 64..slot * 64 + path.len()].copy_from_slice(path.as_bytes());
        b.add("DATA", "Holder", 0x1000, &[("slots", V::B(&slots))]);
        b.finish()
    };
    assert!(names_network_paths(&make(11, "\\\\host\\x")));
    assert!(names_network_paths(&make(0, "\\\\host\\x")));
    assert!(!names_network_paths(&make(11, "//x")));
}

#[test]
fn the_number_of_libraries_queued_is_bounded() {
    let names: Vec<String> = (0..300).map(|i| format!("//missing{i}.blend")).collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let main = paths_file(&[], &refs, &[]);
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "main.blend", &main);
    assert!(links_network_path(&path, &main));
}
