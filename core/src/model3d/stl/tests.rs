use super::*;
use crate::model3d::scene::Bounds;
use crate::model3d::testing::{ascii_stl, binary_stl, cube};

fn check_cube(scene: &Scene) {
    assert_eq!(scene.format, ModelFormat::Stl);
    assert_eq!(scene.up, UpAxis::Z);
    assert_eq!(scene.triangle_count(), 12);
    assert_eq!(
        scene.vertex_count(),
        24,
        "sharp cube: three normals per corner"
    );
    assert_eq!(scene.parts.len(), 1);
    assert_eq!(scene.parts[0].index_count, 36);
    assert_eq!(scene.parts[0].material, None);
    assert_eq!(
        scene.bounds,
        Bounds {
            min: [-1.0; 3],
            max: [1.0; 3]
        }
    );
    assert!((scene.bounds.radius() - 3f32.sqrt()).abs() < 1e-5);
    assert!(scene.vertices.iter().all(|v| v.color == [255; 4]));
}

#[test]
fn binary_file_whose_header_starts_with_solid_is_binary() {
    let bytes = binary_stl(b"solid exported by a tool", &cube());
    assert!(is_exact_binary(&bytes));
    check_cube(&load(&bytes).unwrap());
}

#[test]
fn binary_file_with_padding_still_loads() {
    let mut bytes = binary_stl(b"", &cube());
    bytes.extend_from_slice(&[0; 7]);
    check_cube(&load(&bytes).unwrap());
}

#[test]
fn ascii_file_loads() {
    let text = ascii_stl(&cube());
    assert!(!is_exact_binary(text.as_bytes()));
    check_cube(&load(text.as_bytes()).unwrap());
}

#[test]
fn ascii_file_with_several_solids_and_crlf() {
    let text =
        format!("{}{}", ascii_stl(&cube()[..6]), ascii_stl(&cube()[6..])).replace('\n', "\r\n");
    check_cube(&load(text.as_bytes()).unwrap());
}

#[test]
fn facet_normals_in_the_file_are_ignored() {
    let mut bytes = binary_stl(b"", &cube());
    for facet in bytes[84..].as_chunks_mut::<50>().0 {
        facet[..12].copy_from_slice(&[0xFF; 12]);
    }
    let scene = load(&bytes).unwrap();
    assert!(
        scene
            .vertices
            .iter()
            .all(|v| v.normal.iter().all(|c| c.is_finite()))
    );
    check_cube(&scene);
}

#[test]
fn damaged_files_are_reported() {
    let bytes = binary_stl(b"", &cube());
    assert!(matches!(
        load(&bytes[..bytes.len() - 60]),
        Err(ModelError::Malformed(_))
    ));
    assert!(matches!(
        load(b"solid x\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 1 0 zero\n"),
        Err(ModelError::Malformed(m)) if m.contains("line 5")
    ));
    assert!(matches!(
        load(b"solid x\nvertex 0 0 0\nvertex 1 0 0\nendsolid"),
        Err(ModelError::Malformed(_))
    ));
    assert!(matches!(
        load(&binary_stl(b"", &[])),
        Err(ModelError::Empty)
    ));
    assert!(matches!(load(b""), Err(ModelError::Empty)));
}

#[test]
fn a_large_binary_file_decodes_in_parallel_in_order() {
    let tris: Vec<_> = (0..70_000)
        .map(|i| {
            let x = i as f32;
            [[x, 0., 0.], [x, 1., 0.], [x + 0.5, 0., 1.]]
        })
        .collect();
    let scene = load(&binary_stl(b"", &tris)).unwrap();
    assert_eq!(scene.triangle_count(), 70_000);
    assert_eq!(scene.bounds.max[0], 69_999.5);
    for (t, tri) in scene.indices.chunks(3).zip(&tris).step_by(997) {
        for (&i, p) in t.iter().zip(tri) {
            assert_eq!(&scene.vertices[i as usize].position, p);
        }
    }
}

#[test]
fn binary_file_with_a_solid_header_and_trailing_bytes_is_binary() {
    let mut bytes = binary_stl(b"solid exported by a tool", &cube());
    bytes.extend_from_slice(&[0; 7]);
    assert!(!is_exact_binary(&bytes));
    check_cube(&load(&bytes).unwrap());
}

#[test]
fn ascii_file_with_a_count_like_header_stays_ascii() {
    // Text whose bytes 80..84 happen to state zero triangles still has its facets.
    let mut text = ascii_stl(&cube());
    text.insert_str(6, &" ".repeat(90));
    check_cube(&load(text.as_bytes()).unwrap());
}
