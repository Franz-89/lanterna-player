use super::*;
use crate::model3d::scene::{AlphaMode, TextureRole, TextureSource, Wrap};

fn load_text(text: &str) -> Scene {
    load(text.as_bytes(), None).unwrap()
}

fn load_in(text: &str, dir: &Path) -> Scene {
    load(text.as_bytes(), Some(dir)).unwrap()
}

const QUAD: &str = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n";

fn positions_of(scene: &Scene) -> Vec<[f32; 3]> {
    scene
        .indices
        .iter()
        .map(|&i| scene.vertices[i as usize].position)
        .collect()
}

#[test]
fn every_face_syntax_loads() {
    let header = format!("{QUAD}vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 0 0 1\n");
    for face in [
        "f 1 2 3",
        "f 1/1 2/2 3/3",
        "f 1//1 2//1 3//1",
        "f 1/1/1 2/2/1 3/3/1",
    ] {
        let scene = load_text(&format!("{header}{face}\n"));
        assert_eq!(scene.triangle_count(), 1, "{face}");
        assert_eq!(scene.up, UpAxis::Y);
    }
    let scene = load_text(&format!("{header}f 1/1/1 2/2/1 3/3/1\n"));
    let v = scene.vertices[scene.indices[2] as usize];
    assert_eq!(v.position, [1.0, 1.0, 0.0]);
    // v is flipped to the top-left origin.
    assert_eq!(v.uv, [1.0, 0.0]);
    assert_eq!(v.normal, [0.0, 0.0, 1.0]);
}

#[test]
fn quads_and_polygons_are_fans() {
    let scene = load_text(&format!("{QUAD}v 0.5 1.5 0\nf 1 2 3 4\nf 1 2 3 4 5\n"));
    assert_eq!(scene.triangle_count(), 2 + 3);
    let p = positions_of(&scene);
    assert_eq!(
        &p[..6],
        &[
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
        ]
    );
}

#[test]
fn negative_indices_are_relative_to_the_vertices_read_so_far() {
    let scene = load_text("v 0 0 0\nv 1 0 0\nv 0 1 0\nf -3 -2 -1\nv 5 5 5\nf -1 -2 -3\n");
    let p = positions_of(&scene);
    assert_eq!(p[0], [0., 0., 0.]);
    assert_eq!(p[2], [0., 1., 0.]);
    assert_eq!(p[3], [5., 5., 5.]);
    assert_eq!(p[5], [1., 0., 0.]);
}

#[test]
fn bad_indices_are_errors() {
    for text in [
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 4\n",
        "v 0 0 0\nf 1 2 -5\n",
        "v 0 0 0\nf 0 1 1\n",
        "v 0 0 0\nf 1 x 1\n",
    ] {
        assert!(
            matches!(load(text.as_bytes(), None), Err(ModelError::Malformed(_))),
            "{text}"
        );
    }
    assert!(matches!(load(b"# nothing\n", None), Err(ModelError::Empty)));
}

#[test]
fn vertices_without_faces_are_a_cloud() {
    let scene = load_text("v 0 0 0 1 0 0\nv 1 0 0 0 1 0\nv 0 1 0\n");
    assert!(!scene.has_triangles());
    assert_eq!(scene.points.len(), 3);
    assert!(scene.cloud.colors);
    assert_eq!(scene.points[0].color, [255, 0, 0, 255]);
    assert_eq!(scene.bounds.max, [1.0, 1.0, 0.0]);
}

#[test]
fn point_elements_name_the_points_of_a_mesh() {
    // With faces, only the vertices a `p` names are points; the others are just corners.
    let scene = load_text("v 0 0 0\nv 1 0 0\nv 0 1 0\nv 5 5 5\nf 1 2 3\np 4\n");
    assert_eq!(scene.triangle_count(), 1);
    assert_eq!(scene.points.len(), 1);
    assert_eq!(scene.points[0].position, [5.0, 5.0, 5.0]);
    assert_eq!(scene.bounds.max, [5.0, 5.0, 5.0]);
}

#[test]
fn vertices_are_deduplicated_by_triple() {
    let scene = load_text(&format!(
        "{QUAD}vt 0 0\nvt 1 0\nvn 0 0 1\nvn 0 0 -1\nf 1/1/1 2/2/1 3/1/1\nf 1/1/1 3/1/1 4/2/2\n"
    ));
    // (1,1,1) and (3,1,1) are shared by both faces.
    assert_eq!(scene.vertex_count(), 4);
    assert_eq!(scene.indices[0], scene.indices[3]);
    assert_eq!(scene.indices[2], scene.indices[4]);
}

#[test]
fn partial_normals_are_all_generated() {
    let scene = load_text(&format!("{QUAD}vn 1 0 0\nf 1//1 2//1 3//1\nf 1 3 4\n"));
    for v in &scene.vertices {
        assert!((v.normal[2] - 1.0).abs() < 1e-5, "{:?}", v.normal);
    }
}

#[test]
fn vertex_colours_are_read() {
    let scene = load_text("v 0 0 0 1 0 0\nv 1 0 0 0 1 0\nv 0 1 0 0 0 0.5\nf 1 2 3\n");
    let colors: Vec<_> = scene
        .indices
        .iter()
        .map(|&i| scene.vertices[i as usize].color)
        .collect();
    assert_eq!(
        colors,
        [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 128, 255]]
    );
    // A vertex without colour is white, and a lone `w` is not a colour.
    let scene = load_text("v 0 0 0\nv 1 0 0 1\nv 0 1 0 0 0 0\nf 1 2 3\n");
    let c = |k: usize| scene.vertices[scene.indices[k] as usize].color;
    assert_eq!((c(0), c(1), c(2)), ([255; 4], [255; 4], [0, 0, 0, 255]));
}

#[test]
fn comments_crlf_continuations_and_ignored_statements() {
    let text = "# comment\r\no thing\r\ng group\r\ns off\r\nv 0 0 0\r\nv 1 0 0 \\\r\n\r\nv 0 1 0\r\nl 1 2\r\np 1\r\nf 1 \\\r\n 2 \\\r\n 3\r\nf 1 2\r\n";
    let scene = load_text(text);
    assert_eq!(scene.triangle_count(), 1);
    // The continued `v 1 0 0 \` line joins the empty line after it: still a valid vertex.
    assert_eq!(scene.bounds.max, [1.0, 1.0, 0.0]);
    assert!(scene.warnings.contains(&Warning::Skipped {
        what: "lines".into(),
        count: 1
    }));
    assert!(scene.warnings.iter().any(
        |w| matches!(w, Warning::Skipped { what, count: 1 } if what.contains("fewer than three"))
    ));
}

fn write_cube_files(dir: &Path) {
    std::fs::write(
        dir.join("lib.mtl"),
        "# comment\nnewmtl red\nKd 1 0 0\nNs 0\nillum 2\n\nnewmtl glass\nKd 0.5 0.5 0.5\nd 0.25\nKe 0.1 0.2 0.3\nNs 998\n\
         newmtl wood\nmap_Kd -s 1 1 1 -bm 0.5 -clamp on my tex.png\nTr 0.5\n\
         newmtl same\nmap_Kd wood\\other.png\n\
         newmtl twin\nmap_Kd -clamp on my tex.png\nnewmtl flat\nillum 0\n",
    )
    .unwrap();
    std::fs::write(dir.join("my tex.png"), b"x").unwrap();
}

#[test]
fn materials_become_parts() {
    let dir = tempfile::tempdir().unwrap();
    write_cube_files(dir.path());
    let text = format!(
        "mtllib lib.mtl\n{QUAD}f 1 2 3\nusemtl red\nf 1 3 4\nusemtl red\nf 1 2 3\nusemtl glass\nf 1 2 4\nusemtl unknown\nf 2 3 4\n"
    );
    let scene = load_in(&text, dir.path());
    let names: Vec<_> = scene.materials.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["red", "glass", "wood", "same", "twin", "flat"]);
    // None for the first face, then red (two runs merged), glass, and an unknown material.
    assert_eq!(
        scene.parts,
        [
            Part {
                first_index: 0,
                index_count: 3,
                material: None
            },
            Part {
                first_index: 3,
                index_count: 6,
                material: Some(0)
            },
            Part {
                first_index: 9,
                index_count: 3,
                material: Some(1)
            },
            Part {
                first_index: 12,
                index_count: 3,
                material: None
            },
        ]
    );
    let red = &scene.materials[0];
    assert_eq!(red.base_color, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(red.roughness, 1.0);
    let glass = &scene.materials[1];
    assert_eq!((glass.alpha, glass.base_color[3]), (AlphaMode::Blend, 0.25));
    // Colours are sRGB in the file and linear in the material.
    let linear = |c: f32| crate::model3d::color::srgb_to_linear(c);
    assert_eq!(glass.emissive, [linear(0.1), linear(0.2), linear(0.3)]);
    assert!((glass.base_color[0] - 0.214_041).abs() < 1e-5);
    assert!((glass.roughness - (2.0f32 / 1000.0).sqrt()).abs() < 1e-6);
    assert!(scene.materials[5].unlit);
}

#[test]
fn textures_skip_options_keep_spaces_and_are_shared() {
    let dir = tempfile::tempdir().unwrap();
    write_cube_files(dir.path());
    let scene = load_in(
        &format!("mtllib lib.mtl\n{QUAD}usemtl wood\nf 1 2 3\n"),
        dir.path(),
    );
    let wood = &scene.materials[2];
    assert_eq!(wood.alpha, AlphaMode::Blend);
    assert_eq!(wood.base_color[3], 0.5);
    let tex = wood.base_color_texture.unwrap();
    let t = &scene.textures[tex.texture as usize];
    assert_eq!(t.source, TextureSource::File(dir.path().join("my tex.png")));
    assert_eq!((t.wrap_s, t.wrap_t), (Wrap::Clamp, Wrap::Clamp));
    // The same file with the same wrap is one texture: "twin" shares it.
    assert_eq!(
        scene.materials[4].base_color_texture,
        wood.base_color_texture
    );
    // "wood\other.png" does not exist: a warning, and the model still loads.
    assert_eq!(scene.textures.len(), 2);
    assert_eq!(
        scene.warnings,
        [Warning::MissingFile(dir.path().join("wood/other.png"))]
    );
}

#[test]
fn missing_library_is_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("b b.mtl"), "newmtl a\nKd 0 1 0\n").unwrap();
    let text = format!("mtllib nope.mtl b b.mtl\n{QUAD}usemtl a\nf 1 2 3\n");
    let scene = load_in(&text, dir.path());
    assert_eq!(
        scene.warnings,
        [Warning::MissingFile(dir.path().join("nope.mtl"))]
    );
    assert_eq!(scene.materials[0].base_color, [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(scene.parts[0].material, Some(0));
}

#[test]
fn library_names_split_on_mtl() {
    assert_eq!(mtl::library_names("a.mtl b.mtl"), ["a.mtl", "b.mtl"]);
    assert_eq!(mtl::library_names("my materials.mtl"), ["my materials.mtl"]);
    assert_eq!(mtl::library_names("odd"), ["odd"]);
}

/// A large mesh with every feature: colours, uvs, normals, relative indices, materials, continuations.
fn big_file() -> String {
    use std::fmt::Write;
    let mut s = String::from("mtllib big.mtl\r\n");
    let (rings, segments) = (60usize, 80usize);
    let (positions, indices) = crate::model3d::testing::sphere(rings, segments);
    for (i, p) in positions.iter().enumerate() {
        if i % 3 == 0 {
            writeln!(s, "v {} {} {} 0.{} 0.5 0.25", p[0], p[1], p[2], i % 10).unwrap();
        } else {
            writeln!(s, "v {} {} {}", p[0], p[1], p[2]).unwrap();
        }
        writeln!(s, "vt {} {}", p[0] * 0.5 + 0.5, p[1] * 0.5 + 0.5).unwrap();
        writeln!(s, "vn {} {} {}", p[0], p[1], p[2]).unwrap();
    }
    let n = positions.len();
    for (k, t) in indices.chunks(3).enumerate() {
        if k % 50 == 0 {
            writeln!(s, "usemtl m{}", (k / 50) % 3).unwrap();
        }
        let c = |i: u32| {
            let i = i as usize;
            if k % 7 == 0 {
                let r = -((n - i) as i64);
                format!("{r}/{r}/{r}")
            } else {
                format!("{}/{}/{}", i + 1, i + 1, i + 1)
            }
        };
        if k % 11 == 0 {
            write!(s, "f {} \\\r\n  {} {}\r\n", c(t[0]), c(t[1]), c(t[2])).unwrap();
        } else {
            writeln!(s, "f {} {} {}", c(t[0]), c(t[1]), c(t[2])).unwrap();
        }
        if k % 97 == 0 {
            s.push_str("# note\nl 1 2\n");
        }
    }
    s
}

#[test]
fn parallel_parsing_equals_serial_parsing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("big.mtl"),
        "newmtl m0\nKd 1 0 0\nnewmtl m1\nKd 0 1 0\nnewmtl m2\nKd 0 0 1\n",
    )
    .unwrap();
    let text = big_file();
    let serial = load_chunked(text.as_bytes(), Some(dir.path()), usize::MAX, usize::MAX).unwrap();
    assert!(serial.triangle_count() > 5000);
    assert!(serial.parts.len() > 10);
    for chunk_bytes in [97, 1000, 4099, 60_000] {
        let parallel = load_chunked(text.as_bytes(), Some(dir.path()), 0, chunk_bytes).unwrap();
        assert_eq!(parallel, serial, "chunks of {chunk_bytes} bytes");
    }
    // Chunk ranges never split a continued line.
    let ranges = plan(text.as_bytes(), 0, 50);
    for &(_, end) in &ranges[..ranges.len() - 1] {
        let before = &text.as_bytes()[..end - 1];
        let trimmed = before.strip_suffix(b"\r").unwrap_or(before);
        assert!(!trimmed.ends_with(b"\\"));
    }
}

#[test]
fn errors_name_the_line_even_in_a_later_chunk() {
    let mut text = String::new();
    for _ in 0..200 {
        text.push_str("v 0 0 0\n");
    }
    text.push_str("f 1 2 oops\n");
    let err = load_chunked(text.as_bytes(), None, 0, 100).unwrap_err();
    assert!(err.to_string().contains("line 201"), "{err}");
}

#[test]
fn absolute_paths_in_a_library_stay_beside_the_model() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("lib.mtl"),
        "newmtl a\nmap_Kd C:\\Users\\author\\textures\\wood.png\n\
         newmtl b\nmap_Kd //server/share/b.png\nnewmtl c\nmap_Kd /home/author/c.png\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("wood.png"), b"x").unwrap();
    let text = format!(
        "mtllib C:\\Users\\author\\lib.mtl\\..\\lib.mtl //server/share/lib.mtl\n{QUAD}usemtl a\nf 1 2 3\n"
    );
    let scene = load_in(&text, dir.path());
    let sources: Vec<_> = scene.textures.iter().map(|t| t.source.clone()).collect();
    assert_eq!(
        sources,
        [
            TextureSource::File(dir.path().join("wood.png")),
            TextureSource::File(dir.path().join("b.png")),
            TextureSource::File(dir.path().join("c.png")),
        ]
    );
    // `lib.mtl` is found beside the model although the file names the author's folder.
    assert_eq!(scene.materials.len(), 3);
    // Only the two textures that are not there are warnings, each once.
    assert_eq!(
        scene.warnings,
        [
            Warning::MissingFile(dir.path().join("b.png")),
            Warning::MissingFile(dir.path().join("c.png")),
        ]
    );
}

#[test]
fn libraries_textures_and_materials_have_limits() {
    let dir = tempfile::tempdir().unwrap();
    let mut mtllib = String::new();
    for i in 0..20 {
        std::fs::write(
            dir.path().join(format!("l{i}.mtl")),
            format!("newmtl m{i}\n"),
        )
        .unwrap();
        mtllib.push_str(&format!("l{i}.mtl "));
    }
    let scene = load_in(&format!("mtllib {mtllib}\n{QUAD}f 1 2 3\n"), dir.path());
    assert_eq!(scene.materials.len(), 16);
    assert!(scene.warnings.contains(&Warning::Skipped {
        what: "material libraries over the limit".into(),
        count: 4
    }));

    let mut lib = String::new();
    for i in 0..1100 {
        lib.push_str(&format!("newmtl t{i}\nmap_Kd tex{i}.png\n"));
    }
    std::fs::write(dir.path().join("big.mtl"), lib).unwrap();
    let scene = load_in(&format!("mtllib big.mtl\n{QUAD}f 1 2 3\n"), dir.path());
    assert_eq!(scene.textures.len(), 1024);
    assert!(scene.warnings.contains(&Warning::Skipped {
        what: "textures over the limit".into(),
        count: 76
    }));
    // A missing file is one warning, not one per use.
    assert_eq!(
        scene
            .warnings
            .iter()
            .filter(|w| matches!(w, Warning::MissingFile(_)))
            .count(),
        1024
    );
}

#[test]
fn colour_and_shininess_values_are_clamped_and_finite() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("lib.mtl"),
        "newmtl a\nKd 5 -3 nan\nNs inf\nd nan\nKe 2 0 0\n\
         newmtl b\nKd 0.5 0.5 0.5\nNs nan\nd 0.5\nTr inf\n",
    )
    .unwrap();
    let scene = load_in(&format!("mtllib lib.mtl\n{QUAD}f 1 2 3\n"), dir.path());
    let (a, b) = (&scene.materials[0], &scene.materials[1]);
    // `Kd` with a NaN is ignored as a whole; the default grey stays.
    assert_eq!(a.base_color, [0.8, 0.8, 0.8, 1.0]);
    assert_eq!((a.roughness, a.base_color[3]), (1.0, 1.0));
    assert_eq!(a.emissive, [1.0, 0.0, 0.0]);
    for m in [a, b] {
        assert!(
            m.base_color
                .iter()
                .chain(&m.emissive)
                .all(|c| c.is_finite())
        );
        assert!(m.roughness.is_finite());
    }
    assert_eq!(b.base_color[3], 0.5);
}

#[test]
fn a_library_that_is_not_a_regular_file_is_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("lib.mtl")).unwrap();
    let scene = load_in(&format!("mtllib lib.mtl\n{QUAD}f 1 2 3\n"), dir.path());
    assert_eq!(
        scene.warnings,
        [Warning::MissingFile(dir.path().join("lib.mtl"))]
    );
}

#[test]
fn norm_bump_and_glow_maps_become_relief_and_glow() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["n.png", "b.png", "b2.png", "e.png", "k.png"] {
        std::fs::write(dir.path().join(name), b"x").unwrap();
    }
    std::fs::write(
        dir.path().join("lib.mtl"),
        "newmtl normal\nmap_Kd k.png\nnorm n.png\nmap_Ke e.png\n\
         newmtl bump\nmap_Bump -bm 0.5 -clamp on b.png\n\
         newmtl bump_short\nbump b.png\n\
         newmtl both\nmap_bump b2.png\nnorm n.png\n\
         newmtl glow_factor\nKe 0.2 0.2 0.2\nmap_Ke e.png\n\
         newmtl same_file_as_colour\nmap_Kd b.png\nmap_Bump b.png\n",
    )
    .unwrap();
    let scene = load_in(&format!("mtllib lib.mtl\n{QUAD}f 1 2 3\n"), dir.path());
    let by_name = |name: &str| scene.materials.iter().find(|m| m.name == name).unwrap();
    let role_of = |t: crate::model3d::scene::TextureRef| scene.textures[t.texture as usize].role;

    let m = by_name("normal");
    let relief = m.relief.unwrap();
    assert_eq!(role_of(relief.texture), TextureRole::Normal);
    assert_eq!(relief.scale, 1.0);
    assert_eq!(role_of(m.glow_texture.unwrap()), TextureRole::Glow);
    assert_eq!(role_of(m.base_color_texture.unwrap()), TextureRole::Color);
    assert_eq!(
        m.emissive, [1.0; 3],
        "a glow map without Ke is the map alone"
    );

    // `-bm` is the strength of the bump map; the options still skip around the name.
    let m = by_name("bump");
    let t = m.relief.unwrap().texture;
    assert_eq!(role_of(t), TextureRole::Bump { strength: 0.5 });
    let texture = &scene.textures[t.texture as usize];
    assert_eq!((texture.wrap_s, texture.wrap_t), (Wrap::Clamp, Wrap::Clamp));
    assert_eq!(
        texture.source,
        TextureSource::File(dir.path().join("b.png"))
    );
    assert_eq!(
        role_of(by_name("bump_short").relief.unwrap().texture),
        TextureRole::Bump { strength: 1.0 }
    );

    // A normal map wins over a bump map, whichever comes first.
    assert_eq!(
        role_of(by_name("both").relief.unwrap().texture),
        TextureRole::Normal
    );
    // A given Ke is kept.
    assert_eq!(
        by_name("glow_factor").emissive[0],
        crate::model3d::color::srgb_to_linear(0.2)
    );
    // The same image as colour and as relief is two textures.
    let m = by_name("same_file_as_colour");
    assert_ne!(
        m.base_color_texture.unwrap().texture,
        m.relief.unwrap().texture.texture
    );
    assert!(scene.warnings.is_empty());
}

#[test]
fn colour_textures_and_the_others_have_caps_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut lib = String::new();
    for i in 0..1100 {
        lib.push_str(&format!("newmtl c{i}\nmap_Kd c{i}.png\n"));
    }
    for i in 0..30 {
        lib.push_str(&format!("newmtl n{i}\nnorm n{i}.png\nmap_Ke e{i}.png\n"));
    }
    std::fs::write(dir.path().join("big.mtl"), lib).unwrap();
    let scene = load_in(&format!("mtllib big.mtl\n{QUAD}f 1 2 3\n"), dir.path());
    let count = |f: fn(&TextureRole) -> bool| scene.textures.iter().filter(|t| f(&t.role)).count();
    assert_eq!(count(|r| *r == TextureRole::Color), 1024);
    assert_eq!(
        count(|r| *r != TextureRole::Color),
        60,
        "relief and glow are not crowded out"
    );
}

#[test]
fn an_unlit_material_keeps_its_glow() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("e.png"), b"x").unwrap();
    std::fs::write(
        dir.path().join("lamp.mtl"),
        "newmtl lamp\nillum 0\nKd 0 0 0\nKe 1 1 1\nmap_Ke e.png\n",
    )
    .unwrap();
    let scene = load_in(
        &format!("mtllib lamp.mtl\nusemtl lamp\n{QUAD}f 1 2 3\n"),
        dir.path(),
    );
    let m = &scene.materials[0];
    assert!(m.unlit && m.glow_texture.is_some() && m.emissive == [1.0; 3]);
    assert!(scene.layers().contains(crate::model3d::ModelLayer::Glow));
    let needs = scene.texture_needs();
    assert!(needs[0].layers.contains(crate::model3d::ModelLayer::Glow));
}

#[test]
fn normals_of_the_corners_are_not_the_normals_of_the_points() {
    // Four `vn`, four `v` (a coincidence of counts), faces, and one point: the point has no normal.
    let scene = load_text(
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 5 5 5\nvn 0 0 1\nvn 0 0 1\nvn 0 0 1\nvn 1 0 0\n\
         f 1//1 2//2 3//3\np 4\n",
    );
    assert_eq!(scene.points.len(), 1);
    assert!(!scene.points[0].has_normal());
}

#[test]
fn a_point_list_longer_than_the_most_points_is_refused() {
    let refs = " 1".repeat(crate::model3d::MAX_POINTS + 1);
    let text = format!("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\np{refs}\n");
    assert!(load(text.as_bytes(), None).is_err());
}
