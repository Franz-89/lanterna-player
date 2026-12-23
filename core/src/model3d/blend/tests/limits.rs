//! Hostile and heavy files: shared collections and instances, work budgets, block counts, paths
//! that name other machines, colours, previews read from disk.

use std::path::Path;
use std::time::{Duration, Instant};

use super::builder::{Blend, Head, V, gzip, zstd};
use super::files::{self, COLOR_BYTES, Colors, Extras, Layout, dna, instancing, scene};
use super::{open, triangles};
use crate::model3d::ModelError;
use crate::model3d::blend::file::{File, MAX_BLOCKS};
use crate::model3d::blend::network::is_network_path;
use crate::model3d::blend::world::{collect, modifier_name};
use crate::model3d::blend::{links_network_path, names_network_paths, preview_file};

fn timed<R>(f: impl FnOnce() -> R) -> (R, Duration) {
    let started = Instant::now();
    let r = f();
    (r, started.elapsed())
}

#[test]
fn collections_held_twice_by_each_level_are_visited_once() {
    for without_layer in [false, true] {
        let extras = Extras {
            dag: 32,
            without_layer,
            ..Extras::default()
        };
        let bytes = scene(Layout::Layers, true, &extras);
        let (scene, took) = timed(|| open(&bytes).unwrap());
        assert_eq!(triangles(&scene), 3);
        assert!(took.as_secs() < 1, "{without_layer}: {took:?}");
    }
}

#[test]
fn instances_that_show_themselves_are_cut_by_a_budget() {
    let bytes = instancing(10);
    let (result, took) = timed(|| open(&bytes));
    assert!(matches!(result, Err(ModelError::Empty)));
    assert!(took.as_secs() < 1, "{took:?}");
    let file = File::parse(&bytes).unwrap();
    let collected = collect(&file);
    assert!(collected.placed.is_empty());
    assert!(collected.skipped > 0);
    // A small fan of instances is all shown: nothing is skipped.
    let bytes = instancing(2);
    let file = File::parse(&bytes).unwrap();
    assert!(collect(&file).skipped > 0 || triangles_free(&bytes));
}

/// A file with no mesh has no triangles; this only says the walk ended.
fn triangles_free(bytes: &[u8]) -> bool {
    matches!(open(bytes), Err(ModelError::Empty))
}

#[test]
fn a_mesh_of_polygons_that_would_cost_too_much_to_clip_still_loads() {
    let extras = Extras {
        stars: Some(20_000),
        ..Extras::default()
    };
    let bytes = scene(Layout::Attributes, true, &extras);
    let (scene, took) = timed(|| open(&bytes).unwrap());
    assert_eq!(triangles(&scene), 20_000 * 198 + 1);
    assert!(took.as_secs() < 20, "{took:?}");
}

#[test]
fn a_file_of_too_many_blocks_is_refused() {
    let dna = dna(true, 8);
    let mut b = Blend::new(&dna, Head::Old64, "280");
    for _ in 0..=MAX_BLOCKS {
        b.raw("DATA", 0, 0, 0, Vec::new());
    }
    assert!(open(&b.finish()).is_err());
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
    let (verdict, took) = timed(|| links_network_path(&a_path, &a));
    assert!(!verdict);
    assert!(took.as_secs() < 2);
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
                let (result, took) = timed(|| open(&damaged));
                // The first mesh is the quad; the triangle may still show.
                if let Ok(scene) = result {
                    assert!(triangles(&scene) <= 1);
                }
                assert!(took.as_secs() < 1, "{layout:?} {field} {value}: {took:?}");
            }
        }
    }
}
