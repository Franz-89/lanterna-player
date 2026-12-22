use super::testing::{ascii_stl, binary_stl, cube};
use super::*;

#[test]
fn load_reads_a_file_and_finds_its_format_by_content() {
    let dir = tempfile::tempdir().unwrap();
    // The extension is upper case and says nothing about the binary or ASCII form.
    let binary = dir.path().join("Cube.STL");
    std::fs::write(&binary, binary_stl(b"solid", &cube())).unwrap();
    let scene = load(&binary).unwrap();
    assert_eq!(
        (scene.format, scene.triangle_count()),
        (ModelFormat::Stl, 12)
    );

    let ascii = dir.path().join("cube.stl");
    std::fs::write(&ascii, ascii_stl(&cube())).unwrap();
    assert_eq!(load(&ascii).unwrap().vertex_count(), 24);

    // A `.obj` holding a PLY is a PLY.
    let ply = dir.path().join("mesh.obj");
    std::fs::write(
        &ply,
        "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\n\
         element face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n",
    )
    .unwrap();
    assert_eq!(load(&ply).unwrap().format, ModelFormat::Ply);
}

#[test]
fn load_reports_what_went_wrong() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        load(&dir.path().join("none.stl")),
        Err(ModelError::Io(_))
    ));
    let empty = dir.path().join("empty.stl");
    std::fs::write(&empty, b"").unwrap();
    assert!(matches!(load(&empty), Err(ModelError::Empty)));
    let unknown = dir.path().join("data.bin");
    std::fs::write(&unknown, b"\x00\x01\x02 not a model").unwrap();
    assert!(matches!(load(&unknown), Err(ModelError::Unsupported(_))));
}

#[test]
fn load_bytes_dispatches_on_the_given_format() {
    let scene = load_bytes(&binary_stl(b"", &cube()), ModelFormat::Stl, None).unwrap();
    assert_eq!(scene.up, UpAxis::Z);
    assert!(matches!(
        load_bytes(b"", ModelFormat::Obj, None),
        Err(ModelError::Empty)
    ));
}

#[test]
fn bounds_survive_coordinates_at_the_edge_of_f32() {
    let b = Bounds {
        min: [-f32::MAX; 3],
        max: [f32::MAX; 3],
    };
    assert_eq!(b.center(), [0.0; 3]);
    assert_eq!(b.radius(), f32::MAX);
    let b = Bounds {
        min: [f32::MAX / 2.0; 3],
        max: [f32::MAX; 3],
    };
    assert!(b.center().iter().all(|c| c.is_finite() && *c > 0.0));
    assert!(b.radius().is_finite());
    let b = Bounds {
        min: [1.0, 2.0, 3.0],
        max: [3.0, 6.0, 9.0],
    };
    assert_eq!(b.center(), [2.0, 4.0, 6.0]);
    assert!((b.radius() - 0.5 * 56.0f32.sqrt()).abs() < 1e-6);
}
