use super::*;

#[derive(Clone, Copy)]
enum V {
    U8(u8),
    I16(i16),
    U16(u16),
    I32(i32),
    F32(f32),
    F64(f64),
}

fn write_row(enc: Encoding, row: &[V], out: &mut Vec<u8>) {
    let mut words = Vec::new();
    for v in row {
        macro_rules! put {
            ($x:expr) => {
                match enc {
                    Encoding::Ascii => words.push($x.to_string()),
                    Encoding::Little => out.extend_from_slice(&$x.to_le_bytes()),
                    Encoding::Big => out.extend_from_slice(&$x.to_be_bytes()),
                }
            };
        }
        match *v {
            V::U8(x) => put!(x),
            V::I16(x) => put!(x),
            V::U16(x) => put!(x),
            V::I32(x) => put!(x),
            V::F32(x) => put!(x),
            V::F64(x) => put!(x),
        }
    }
    if enc == Encoding::Ascii {
        out.extend_from_slice(words.join(" ").as_bytes());
        out.push(b'\n');
    }
}

/// A PLY file: header lines, then rows of values per element.
fn ply(enc: Encoding, header: &str, rows: &[&[V]]) -> Vec<u8> {
    let format = match enc {
        Encoding::Ascii => "ascii",
        Encoding::Little => "binary_little_endian",
        Encoding::Big => "binary_big_endian",
    };
    let mut out = format!("ply\nformat {format} 1.0\ncomment made by a test\n{header}end_header\n")
        .into_bytes();
    for row in rows {
        write_row(enc, row, &mut out);
    }
    out
}

const ENCODINGS: [Encoding; 3] = [Encoding::Ascii, Encoding::Little, Encoding::Big];

/// A quad with colours and uvs, with unknown elements (one with a list) before and after `vertex`.
fn quad_file(enc: Encoding) -> Vec<u8> {
    let header = "element extra_before 2\nproperty list uchar int items\nproperty float w\n\
        element vertex 4\nproperty float x\nproperty float y\nproperty float z\n\
        property uchar red\nproperty uchar green\nproperty uchar blue\nproperty float s\nproperty float t\n\
        element extra_after 1\nproperty list ushort short items\nproperty double d\n\
        element face 1\nproperty list uchar int vertex_indices\nproperty uchar flags\n";
    use V::*;
    ply(
        enc,
        header,
        &[
            &[U8(2), I32(7), I32(8), F32(1.5)],
            &[U8(0), F32(2.5)],
            &[
                F32(0.),
                F32(0.),
                F32(0.),
                U8(255),
                U8(0),
                U8(0),
                F32(0.),
                F32(0.),
            ],
            &[
                F32(1.),
                F32(0.),
                F32(0.),
                U8(0),
                U8(255),
                U8(0),
                F32(1.),
                F32(0.),
            ],
            &[
                F32(1.),
                F32(1.),
                F32(0.),
                U8(0),
                U8(0),
                U8(255),
                F32(1.),
                F32(1.),
            ],
            &[
                F32(0.),
                F32(1.),
                F32(0.),
                U8(9),
                U8(9),
                U8(9),
                F32(0.),
                F32(1.),
            ],
            &[U16(3), I16(1), I16(2), I16(3), F64(4.5)],
            &[U8(4), I32(0), I32(1), I32(2), I32(3), U8(1)],
        ],
    )
}

#[test]
fn quad_in_every_encoding_with_unknown_elements_around_the_vertices() {
    for enc in ENCODINGS {
        let scene = load(&quad_file(enc)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(scene.format, ModelFormat::Ply);
        assert_eq!(scene.up, UpAxis::Y);
        assert_eq!(scene.triangle_count(), 2, "a quad is two triangles");
        assert_eq!(scene.vertex_count(), 4);
        let green = scene
            .vertices
            .iter()
            .find(|v| v.position == [1., 0., 0.])
            .unwrap();
        assert_eq!(green.color, [0, 255, 0, 255]);
        // The file has t = 0 at the bottom; the scene has the origin at the top.
        assert_eq!(green.uv, [1., 1.]);
        assert!(scene.vertices.iter().all(|v| v.normal == [0., 0., 1.]));
        let first: Vec<_> = scene.indices[..3]
            .iter()
            .map(|&i| scene.vertices[i as usize].position)
            .collect();
        assert_eq!(
            first,
            [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.]],
            "fan from the first vertex"
        );
        assert_eq!(scene.bounds.max, [1., 1., 0.]);
    }
}

#[test]
fn normals_in_the_file_are_kept_and_float_colours_are_scaled() {
    use V::*;
    let header = "element vertex 3\nproperty double x\nproperty double y\nproperty double z\n\
        property float nx\nproperty float ny\nproperty float nz\n\
        property float red\nproperty float green\nproperty float blue\nproperty float alpha\n\
        element face 1\nproperty list uchar uint vertex_index\n";
    for enc in ENCODINGS {
        let v = |x: f64, y: f64| {
            vec![
                F64(x),
                F64(y),
                F64(0.),
                F32(0.),
                F32(1.),
                F32(0.),
                F32(1.),
                F32(0.5),
                F32(0.),
                F32(1.),
            ]
        };
        let (a, b, c) = (v(0., 0.), v(1., 0.), v(0., 1.));
        let scene = load(&ply(
            enc,
            header,
            &[&a, &b, &c, &[U8(3), V::I32(0), V::I32(1), V::I32(2)]],
        ))
        .unwrap();
        // The normal is the one stored (+Y), not the face normal (+Z).
        assert!(scene.vertices.iter().all(|v| v.normal == [0., 1., 0.]));
        assert!(scene.vertices.iter().all(|v| v.color == [255, 128, 0, 255]));
    }
}

#[test]
fn polygons_are_fans_and_short_faces_are_counted() {
    use V::*;
    let header = "element vertex 5\nproperty float x\nproperty float y\nproperty float z\n\
        element face 2\nproperty list uchar int vertex_indices\n";
    let p = |x: f32, y: f32| [F32(x), F32(y), F32(0.)];
    let rows: Vec<Vec<V>> = vec![
        p(0., 0.).to_vec(),
        p(2., 0.).to_vec(),
        p(3., 1.).to_vec(),
        p(1., 2.).to_vec(),
        p(-1., 1.).to_vec(),
        vec![U8(5), I32(0), I32(1), I32(2), I32(3), I32(4)],
        vec![U8(2), I32(0), I32(1)],
    ];
    let refs: Vec<&[V]> = rows.iter().map(Vec::as_slice).collect();
    for enc in ENCODINGS {
        let scene = load(&ply(enc, header, &refs)).unwrap();
        assert_eq!(scene.triangle_count(), 3);
        assert_eq!(
            scene.warnings,
            [Warning::Skipped {
                what: "faces with fewer than three vertices".into(),
                count: 1
            }]
        );
    }
}

#[test]
fn a_file_without_faces_is_a_cloud_in_every_encoding() {
    use V::*;
    let plain = "element vertex 2\nproperty float x\nproperty float y\nproperty float z\n";
    let empty_faces = format!("{plain}element face 0\nproperty list uchar int vertex_indices\n");
    for enc in ENCODINGS {
        let rows: [&[V]; 2] = [&[F32(0.), F32(0.), F32(0.)], &[F32(1.), F32(2.), F32(3.)]];
        for header in [plain, empty_faces.as_str()] {
            let scene = load(&ply(enc, header, &rows)).unwrap();
            assert!(!scene.has_triangles());
            assert_eq!(scene.points.len(), 2);
            assert_eq!(scene.points[1].position, [1.0, 2.0, 3.0]);
            assert_eq!(scene.bounds.max, [1.0, 2.0, 3.0]);
            // Nothing to show the shape: the grey ramp along the up axis (Y), not a file colour.
            assert!(!scene.cloud.colors && !scene.points[1].has_normal());
            assert!(scene.points[0].color[0] < scene.points[1].color[0]);
        }
    }
}

#[test]
fn a_cloud_keeps_its_colours_and_normals() {
    use V::*;
    let header = "element vertex 2\nproperty float x\nproperty float y\nproperty float z\n\
        property float nx\nproperty float ny\nproperty float nz\n\
        property uchar red\nproperty uchar green\nproperty uchar blue\n";
    for enc in ENCODINGS {
        let rows: [&[V]; 2] = [
            &[
                F32(0.),
                F32(0.),
                F32(0.),
                F32(0.),
                F32(0.),
                F32(2.),
                U8(10),
                U8(20),
                U8(30),
            ],
            &[
                F32(1.),
                F32(1.),
                F32(1.),
                F32(0.),
                F32(0.),
                F32(0.),
                U8(1),
                U8(2),
                U8(3),
            ],
        ];
        let scene = load(&ply(enc, header, &rows)).unwrap();
        assert!(scene.cloud.colors);
        assert_eq!(scene.points[0].color, [10, 20, 30, 255]);
        assert_eq!(scene.points[0].normal, [0, 0, 127, 127]);
        // A normal with no length is no normal.
        assert!(!scene.points[1].has_normal());
    }
}

#[test]
fn a_gaussian_splat_is_a_plain_point_and_faint_ones_are_dropped() {
    use V::*;
    let header = "element vertex 3\nproperty float x\nproperty float y\nproperty float z\n\
        property float f_dc_0\nproperty float f_dc_1\nproperty float f_dc_2\n\
        property float opacity\nproperty float scale_0\nproperty float rot_0\n";
    for enc in ENCODINGS {
        let rows: [&[V]; 3] = [
            &[
                F32(0.),
                F32(0.),
                F32(0.),
                F32(0.),
                F32(1.0),
                F32(-1.0),
                F32(4.),
                F32(0.),
                F32(1.),
            ],
            &[
                F32(1.),
                F32(0.),
                F32(0.),
                F32(0.),
                F32(0.),
                F32(0.),
                F32(-5.),
                F32(0.),
                F32(1.),
            ],
            &[
                F32(2.),
                F32(0.),
                F32(0.),
                F32(0.),
                F32(0.),
                F32(0.),
                F32(0.),
                F32(0.),
                F32(1.),
            ],
        ];
        let scene = load(&ply(enc, header, &rows)).unwrap();
        // sigmoid(-5) is below 0.1: the second splat is gone.
        assert_eq!(scene.points.len(), 2);
        assert_eq!(scene.points[1].position[0], 2.0);
        // 0.5 + 0.2820948 * f_dc, as a byte.
        assert_eq!(scene.points[0].color, [128, 199, 56, 255]);
        assert!(scene.cloud.colors && !scene.points[0].has_normal());
    }
}

#[test]
fn points_that_are_not_finite_are_dropped() {
    use V::*;
    let header = "element vertex 2\nproperty float x\nproperty float y\nproperty float z\n";
    let rows: [&[V]; 2] = [
        &[F32(f32::NAN), F32(0.), F32(0.)],
        &[F32(1.), F32(1.), F32(1.)],
    ];
    let scene = load(&ply(Encoding::Little, header, &rows)).unwrap();
    assert_eq!(scene.points.len(), 1);
}

#[test]
fn damaged_files_are_reported() {
    for enc in ENCODINGS {
        let file = quad_file(enc);
        assert!(
            matches!(load(&file[..file.len() - 6]), Err(ModelError::Malformed(_))),
            "{}",
            file.len()
        );
    }
    assert!(matches!(
        load(b"ply\nformat ascii 1.0\nelement vertex 1\n"),
        Err(ModelError::Malformed(_))
    ));
    assert!(matches!(
        load(b"not a ply\n"),
        Err(ModelError::Malformed(_))
    ));
    let bad_index = ply(
        Encoding::Ascii,
        "element vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\n",
        &[
            &[V::F32(0.), V::F32(0.), V::F32(0.)],
            &[V::F32(1.), V::F32(0.), V::F32(0.)],
            &[V::F32(0.), V::F32(1.), V::F32(0.)],
            &[V::U8(3), V::I32(0), V::I32(1), V::I32(9)],
        ],
    );
    assert!(matches!(load(&bad_index), Err(ModelError::Malformed(_))));
    let no_xyz = ply(
        Encoding::Ascii,
        "element vertex 1\nproperty float x\nelement face 1\nproperty list uchar int vertex_indices\n",
        &[&[V::F32(0.)], &[V::U8(3), V::I32(0), V::I32(0), V::I32(0)]],
    );
    assert!(matches!(load(&no_xyz), Err(ModelError::Malformed(_))));
}

#[test]
fn a_large_ascii_file_parses_in_parallel_in_order() {
    // A strip of 40 000 quads: more elements than the parallel threshold.
    let quads = 40_000usize;
    let mut text = format!(
        "ply\nformat ascii 1.0\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\n\
         element face {quads}\nproperty list uchar int vertex_indices\nend_header\n",
        2 * (quads + 1)
    );
    for i in 0..=quads {
        text.push_str(&format!("{i} 0 0\n{i} 1 0\n"));
    }
    for i in 0..quads {
        let a = 2 * i;
        text.push_str(&format!("4 {a} {} {} {}\n", a + 2, a + 3, a + 1));
    }
    let scene = load(text.as_bytes()).unwrap();
    assert_eq!(scene.triangle_count(), 2 * quads);
    assert_eq!(scene.vertex_count(), 2 * (quads + 1));
    assert_eq!(scene.bounds.max, [quads as f32, 1., 0.]);
    let last = &scene.indices[scene.indices.len() - 3..];
    assert!(
        last.iter()
            .all(|&i| scene.vertices[i as usize].position[0] >= (quads - 1) as f32)
    );
}

#[test]
fn header_counts_that_the_file_cannot_hold_are_errors_not_allocations() {
    let huge = usize::MAX / 2;
    for enc in ["ascii", "binary_little_endian"] {
        for body in [
            // The vertex element promises more vertices than there are bytes.
            format!(
                "element vertex {huge}\nproperty float x\nproperty float y\nproperty float z\n"
            ),
            // The same for faces (the `count * 3` of the reserve would overflow).
            format!(
                "element vertex 1\nproperty float x\nproperty float y\nproperty float z\n\
                 element face {huge}\nproperty list uchar int vertex_indices\n"
            ),
            // An unused element with a count, with and without lists.
            format!(
                "element vertex 1\nproperty float x\nproperty float y\nproperty float z\n\
                 element junk {huge}\nproperty list uchar int items\n\
                 element face 1\nproperty list uchar int vertex_indices\n"
            ),
            format!(
                "element vertex 1\nproperty float x\nproperty float y\nproperty float z\n\
                 element junk {huge}\nproperty int a\nproperty float b\n"
            ),
            // A vertex with list properties reads one by one: the count must still be bounded.
            format!(
                "element vertex {huge}\nproperty float x\nproperty float y\nproperty float z\n\
                 property list uchar int more\n"
            ),
        ] {
            let text = format!("ply\nformat {enc} 1.0\n{body}end_header\n0 0 0\n");
            assert!(
                matches!(load(text.as_bytes()), Err(ModelError::Malformed(_))),
                "{enc}: {body}"
            );
        }
    }
    // An element without properties takes no bytes, whatever its count.
    let text = format!(
        "ply\nformat binary_little_endian 1.0\nelement nothing {}\nend_header\n",
        usize::MAX
    );
    assert!(matches!(
        load(text.as_bytes()),
        Err(ModelError::Malformed(_))
    ));
}

#[test]
fn a_hostile_header_is_refused_quickly() {
    // Hundreds of thousands of lines: bounded by the header size, and no line is counted twice.
    let mut text = String::from("ply\nformat ascii 1.0\n");
    let started = std::time::Instant::now();
    for _ in 0..200_000 {
        text.push_str("comment filler filler filler\n");
    }
    text.push_str("end_header\n");
    assert!(matches!(
        load(text.as_bytes()),
        Err(ModelError::Malformed(m)) if m.contains("header")
    ));
    let mut text = String::from("ply\nformat ascii 1.0\n");
    for i in 0..100 {
        text.push_str(&format!("element e{i} 1\nproperty float a\n"));
    }
    text.push_str("end_header\n");
    assert!(matches!(
        load(text.as_bytes()),
        Err(ModelError::Malformed(_))
    ));
    let mut text = String::from("ply\nformat ascii 1.0\nelement vertex 1\n");
    for i in 0..300 {
        text.push_str(&format!("property float p{i}\n"));
    }
    text.push_str("end_header\n");
    assert!(matches!(
        load(text.as_bytes()),
        Err(ModelError::Malformed(_))
    ));
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn texture_v_is_flipped_to_the_top_left_origin() {
    use V::*;
    let header = "element vertex 3\nproperty float x\nproperty float y\nproperty float z\n\
        property float u\nproperty float v\nelement face 1\nproperty list uchar int vertex_indices\n";
    let rows: [&[V]; 4] = [
        &[F32(0.), F32(0.), F32(0.), F32(0.25), F32(0.)],
        &[F32(1.), F32(0.), F32(0.), F32(0.5), F32(1.)],
        &[F32(0.), F32(1.), F32(0.), F32(0.75), F32(0.25)],
        &[U8(3), I32(0), I32(1), I32(2)],
    ];
    let scene = load(&ply(Encoding::Ascii, header, &rows)).unwrap();
    let mut uvs: Vec<[f32; 2]> = scene.vertices.iter().map(|v| v.uv).collect();
    uvs.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(uvs, [[0.25, 1.0], [0.5, 0.0], [0.75, 0.75]]);
}

#[test]
fn unused_ascii_elements_are_skipped_without_collecting_their_lines() {
    // A million lines of an element nobody reads, then the mesh.
    let junk = 1_000_000usize;
    let mut text = format!(
        "ply\nformat ascii 1.0\nelement junk {junk}\nproperty int a\n\
         element vertex 3\nproperty float x\nproperty float y\nproperty float z\n\
         element face 1\nproperty list uchar int vertex_indices\nend_header\n"
    );
    for _ in 0..junk {
        text.push_str("7\n");
    }
    text.push_str("0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n");
    assert_eq!(load(text.as_bytes()).unwrap().triangle_count(), 1);
}

#[test]
fn zero_normals_in_the_file_are_no_normals() {
    use V::*;
    let header = "element vertex 2\nproperty float x\nproperty float y\nproperty float z\n\
        property float nx\nproperty float ny\nproperty float nz\n";
    let rows: [&[V]; 2] = [
        &[F32(0.), F32(0.), F32(0.), F32(0.), F32(0.), F32(0.)],
        &[F32(0.), F32(2.), F32(0.), F32(0.), F32(0.), F32(0.)],
    ];
    let scene = load(&ply(Encoding::Little, header, &rows)).unwrap();
    assert!(scene.points.iter().all(|p| !p.has_normal()));
    // With nothing to show the shape, the ramp does: the upper point is lighter.
    assert!(scene.points[1].color[0] > scene.points[0].color[0]);
}

#[test]
fn splat_columns_in_a_file_with_faces_do_not_make_it_a_cloud() {
    use V::*;
    let header = "element vertex 3\nproperty float x\nproperty float y\nproperty float z\n\
        property float f_dc_0\nproperty float f_dc_1\nproperty float f_dc_2\nproperty float opacity\n\
        element face 1\nproperty list uchar int vertex_indices\n";
    let row = |x: f32, y: f32| [F32(x), F32(y), F32(0.), F32(0.), F32(0.), F32(0.), F32(-9.)];
    let (a, b, c) = (row(0., 0.), row(1., 0.), row(0., 1.));
    let face = [U8(3), I32(0), I32(1), I32(2)];
    let rows: [&[V]; 4] = [&a, &b, &c, &face];
    let scene = load(&ply(Encoding::Little, header, &rows)).unwrap();
    assert_eq!(scene.triangle_count(), 1);
    assert!(
        scene.points.is_empty(),
        "the faint splat rule is not applied to a mesh"
    );
}

#[test]
fn a_header_that_claims_too_many_points_is_refused_before_anything_is_allocated() {
    let header =
        "element vertex 4000000000\nproperty float x\nproperty float y\nproperty float z\n";
    let rows: [&[V]; 1] = [&[V::F32(0.), V::F32(0.), V::F32(0.)]];
    assert!(load(&ply(Encoding::Little, header, &rows)).is_err());
}
