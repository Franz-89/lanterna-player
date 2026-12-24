use super::encoder::{self, Val, attr, prim};
use super::layer::{Kind, Layer, Value};
use super::{coding, crate_file, load};
use crate::model3d::scene::{Scene, UpAxis, Warning};
use crate::model3d::threemf::tests::zip;

const QUAD_BODY: &str = r#"
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [0, 1, 2, 3]
    point3f[] points = [(0, 0, 0), (2, 0, 0), (2, 1, 0), (0, 1, 0)]
"#;

fn quad(name: &str, extra: &str) -> String {
    format!("def Mesh \"{name}\" {{ {QUAD_BODY} {extra} }}\n")
}

fn open(body: &str) -> Scene {
    let src = format!("#usda 1.0\n(\n upAxis = \"Y\"\n)\n{body}");
    load(src.as_bytes(), None).unwrap_or_else(|e| panic!("{e}\n{src}"))
}

fn extent(s: &Scene) -> [f32; 3] {
    std::array::from_fn(|k| s.bounds.max[k] - s.bounds.min[k])
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn a_quad_of_text_is_two_triangles() {
    let s = open(&quad("Q", ""));
    assert_eq!(s.triangle_count(), 2);
    let e = extent(&s);
    assert!(
        near(e[0], 2.0) && near(e[1], 1.0) && near(e[2], 0.0),
        "{e:?}"
    );
    assert_eq!(s.up, UpAxis::Y);
}

#[test]
fn polygons_become_fans_and_left_handed_meshes_flip() {
    let s = open(
        "def Mesh \"P\" { int[] faceVertexCounts = [5, 3]
          int[] faceVertexIndices = [0, 1, 2, 3, 4, 0, 2, 4]
          point3f[] points = [(0,0,0), (1,0,0), (2,1,0), (1,2,0), (0,1,0)]
          uniform token orientation = \"leftHanded\" }",
    );
    assert_eq!(s.triangle_count(), 4);
}

#[test]
fn transforms_stack_from_the_parents_down() {
    let s = open(&format!(
        "def Xform \"A\" {{ double3 xformOp:translate = (10, 0, 0)
           uniform token[] xformOpOrder = [\"xformOp:translate\"]
           def Xform \"B\" {{ double3 xformOp:scale = (3, 3, 3)
             uniform token[] xformOpOrder = [\"xformOp:scale\"] {} }} }}",
        quad("Q", "")
    ));
    assert!(near(s.bounds.min[0], 10.0), "{:?}", s.bounds);
    assert!(near(extent(&s)[0], 6.0));
}

#[test]
fn references_inherits_and_variants_compose() {
    let s = open(&format!(
        "class Xform \"Proto\" {{ {} }}
         def Xform \"One\" (references = </Proto>) {{ }}
         def Xform \"Two\" (references = </Proto>) {{ double3 xformOp:translate = (5, 0, 0)
           uniform token[] xformOpOrder = [\"xformOp:translate\"] }}",
        quad("Q", "")
    ));
    assert_eq!(s.triangle_count(), 4);
    assert!(near(extent(&s)[0], 7.0));

    let s = open(&format!(
        "class Xform \"_Cls\" {{ double3 xformOp:translate = (7, 0, 0)
           uniform token[] xformOpOrder = [\"xformOp:translate\"] }}
         def Xform \"X\" (inherits = </_Cls>) {{ {} }}",
        quad("Q", "")
    ));
    assert!(near(s.bounds.min[0], 7.0));

    let s = open(&format!(
        "def Xform \"V\" (prepend variantSets = \"size\" variants = {{string size = \"big\"}}) {{
           variantSet \"size\" = {{
             \"small\" {{ double3 xformOp:scale = (1, 1, 1) }}
             \"big\" {{ double3 xformOp:scale = (3, 3, 3) }}
           }}
           uniform token[] xformOpOrder = [\"xformOp:scale\"]
           {} }}",
        quad("Q", "")
    ));
    assert!(near(extent(&s)[0], 6.0), "{:?}", extent(&s));
}

#[test]
fn hidden_guide_and_inactive_prims_are_not_drawn() {
    let s = open(&format!(
        "{}{}{}{}",
        quad("Shown", ""),
        quad("Hidden", "token visibility = \"invisible\""),
        quad("Guide", "uniform token purpose = \"guide\""),
        "def Xform \"Off\" (active = false) { }"
    ));
    assert_eq!(s.triangle_count(), 2);
}

#[test]
fn implicit_shapes_instancers_and_points() {
    let s = open("def Cube \"C\" { double size = 4 }");
    assert_eq!(s.triangle_count(), 12);
    assert!(near(extent(&s)[0], 4.0));

    let s = open(&format!(
        "def PointInstancer \"I\" {{ rel prototypes = [</I/Protos/P>]
           int[] protoIndices = [0, 0, 0]
           point3f[] positions = [(0,0,0), (5,0,0), (10,0,0)]
           def Scope \"Protos\" {{ {} }} }}",
        quad("P", "")
    ));
    assert_eq!(s.triangle_count(), 6);
    assert!(near(extent(&s)[0], 12.0));

    let s = open("def Points \"P\" { point3f[] points = [(0,0,0), (1,2,3)] }");
    assert_eq!(s.points.len(), 2);
}

#[test]
fn subsets_get_their_own_materials_and_colours() {
    let s = open(
        "def Scope \"Looks\" {
           def Material \"Red\" { token outputs:surface.connect = </Looks/Red/S.outputs:surface>
             def Shader \"S\" { uniform token info:id = \"UsdPreviewSurface\"
               color3f inputs:diffuseColor = (1, 0, 0) token outputs:surface } }
           def Material \"Blue\" { token outputs:surface.connect = </Looks/Blue/S.outputs:surface>
             def Shader \"S\" { uniform token info:id = \"UsdPreviewSurface\"
               color3f inputs:diffuseColor = (0, 0, 1) float inputs:opacity = 0.5 token outputs:surface } }
         }
         def Mesh \"M\" { int[] faceVertexCounts = [4, 4]
           int[] faceVertexIndices = [0, 1, 2, 3, 1, 4, 5, 2]
           point3f[] points = [(0,0,0), (1,0,0), (1,1,0), (0,1,0), (2,0,0), (2,1,0)]
           def GeomSubset \"A\" { uniform token elementType = \"face\" int[] indices = [0]
             rel material:binding = </Looks/Red> }
           def GeomSubset \"B\" { uniform token elementType = \"face\" int[] indices = [1]
             rel material:binding = </Looks/Blue> } }",
    );
    assert_eq!(s.triangle_count(), 4);
    assert_eq!(s.materials.len(), 2);
    assert_eq!(s.parts.len(), 2);
    let colors: Vec<[f32; 4]> = s.materials.iter().map(|m| m.base_color).collect();
    assert!(
        colors.iter().any(|c| near(c[0], 1.0) && near(c[3], 1.0)),
        "{colors:?}"
    );
    assert!(
        colors.iter().any(|c| near(c[2], 1.0) && near(c[3], 0.5)),
        "{colors:?}"
    );
}

#[test]
fn a_joint_moved_from_its_bind_pose_moves_its_vertices() {
    let identity = "((1,0,0,0), (0,1,0,0), (0,0,1,0), (0,0,0,1))";
    let up = "((1,0,0,0), (0,1,0,0), (0,0,1,0), (0,1,0,1))";
    let moved = "((1,0,0,0), (0,1,0,0), (0,0,1,0), (0,1,5,1))";
    let s = open(&format!(
        "def SkelRoot \"R\" {{
           def Skeleton \"Sk\" {{ uniform token[] joints = [\"a\", \"a/b\"]
             uniform matrix4d[] bindTransforms = [{identity}, {up}]
             uniform matrix4d[] restTransforms = [{identity}, {moved}] }}
           def Mesh \"M\" (prepend apiSchemas = [\"SkelBindingAPI\"]) {{ {QUAD_BODY}
             rel skel:skeleton = </R/Sk>
             int[] primvars:skel:jointIndices = [0, 0, 1, 1]
             float[] primvars:skel:jointWeights = [1, 1, 1, 1]
             matrix4d primvars:skel:geomBindTransform = {identity} }} }}"
    ));
    let e = extent(&s);
    assert!(near(e[2], 5.0), "{e:?}");
}

#[test]
fn time_samples_give_the_first_sample() {
    let s = open(
        "def Mesh \"M\" { int[] faceVertexCounts = [3] int[] faceVertexIndices = [0, 1, 2]
           point3f[] points.timeSamples = { 4: [(0,0,0), (9,0,0), (0,9,0)], 2: [(0,0,0), (1,0,0), (0,1,0)] } }",
    );
    assert!(near(extent(&s)[0], 1.0), "{:?}", extent(&s));
}

fn crate_quad() -> Vec<u8> {
    let points = [0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 2.0, 1.0, 0.0, 0.0, 1.0, 0.0];
    encoder::write(vec![prim(
        "M",
        "Mesh",
        vec![],
        vec![
            attr("faceVertexCounts", "int[]", Val::IntsCoded(&[4])),
            attr("faceVertexIndices", "int[]", Val::IntsCoded(&[0, 1, 2, 3])),
            attr("points", "point3f[]", Val::Vec3Floats(&points)),
        ],
    )])
}

#[test]
fn a_binary_quad_is_the_same_as_a_text_quad() {
    let bytes = crate_quad();
    let s = load(&bytes, None).unwrap();
    assert_eq!(s.triangle_count(), 2);
    assert!(near(extent(&s)[0], 2.0) && near(extent(&s)[1], 1.0));
}

fn value_of(layer: &Layer, prim: &str, name: &str) -> Option<Value> {
    let p = layer.find_prim(prim)?;
    let a = layer.find(p, Kind::Prop, name)?;
    layer.value(a)
}

#[test]
fn every_array_coding_comes_back() {
    let ints: Vec<i32> = vec![0, 1, 2, 300, -70000, 5, 5, 5, i32::MAX, i32::MIN, 0, 0, 7];
    let longs: Vec<i64> = vec![0, 9, -40000, 1 << 40, i64::MIN, i64::MAX, 3];
    let floats: Vec<f32> = vec![1.0, 2.0, -3.0, 40000.0, 0.0];
    let table: Vec<f32> = vec![0.5, 0.25, 0.5, 0.5, 1.5, 0.25];
    let bytes = encoder::write(vec![prim(
        "P",
        "",
        vec![],
        vec![
            attr("a", "int[]", Val::IntsCoded(&ints)),
            attr("b", "int64[]", Val::Ints64Coded(&longs)),
            attr("c", "float[]", Val::FloatsCoded(&floats)),
            attr("d", "float[]", Val::FloatsTable(&table)),
            attr("e", "token[]", Val::Tokens(&["x", "y"])),
            attr("f", "int[]", Val::Ints(&[])),
        ],
    )]);
    let l = crate_file::parse(bytes).unwrap();
    assert!(matches!(value_of(&l, "/P", "a"), Some(Value::Is(v)) if v == ints));
    assert!(matches!(value_of(&l, "/P", "b"), Some(Value::Ls(v)) if v == longs));
    assert!(matches!(value_of(&l, "/P", "c"), Some(Value::Fs(1, v)) if v == floats));
    assert!(matches!(value_of(&l, "/P", "d"), Some(Value::Fs(1, v)) if v == table));
    assert!(matches!(value_of(&l, "/P", "e"), Some(Value::Ss(v)) if v == ["x", "y"]));
}

#[test]
fn lz4_blocks_with_matches_and_the_limits_on_them() {
    // Three literals, then six bytes copied from three back: "abcabcabc".
    let ok = [0u8, 0x32, b'a', b'b', b'c', 3, 0];
    assert_eq!(
        coding::decompress(&ok, 100).as_deref(),
        Some(&b"abcabcabc"[..])
    );
    assert!(coding::decompress(&ok, 8).is_none());
    assert!(coding::decompress(&[0u8, 0x32, b'a', b'b', b'c', 0, 0], 100).is_none());
    assert!(coding::decompress(&[0u8, 0x32, b'a', b'b', b'c', 9, 0], 100).is_none());
    assert!(coding::decompress(&ok[..6], 100).is_none());
    // A byte repeated over and over: one literal and a match of a million bytes.
    let mut bomb = vec![0u8, 0x1F, b'x', 1, 0];
    bomb.extend(std::iter::repeat_n(255u8, 5000));
    bomb.push(0);
    assert!(coding::decompress(&bomb, 1 << 20).is_none());
    assert_eq!(
        coding::decompress(&bomb, 1 << 30).map(|v| v.len()),
        Some(1 + 19 + 5000 * 255)
    );
}

#[test]
fn integers_keep_every_width() {
    let v: Vec<i32> = vec![
        0,
        100,
        -100,
        30000,
        -30000,
        2_000_000_000,
        -2_000_000_000,
        0,
        1,
    ];
    assert_eq!(coding::ints32(&encoder::code_ints(&v), v.len()), Some(v));
    let w: Vec<i64> = vec![0, 100, -40000, 1 << 50, -(1 << 50), 8, 8, 9];
    assert_eq!(coding::ints64(&encoder::code_ints64(&w), w.len()), Some(w));
    assert!(coding::ints32(&encoder::code_ints(&[1, 2, 3]), 5000).is_none());
}

fn textured_package() -> Vec<u8> {
    let layer = format!(
        "#usda 1.0\n{}{}",
        "def Material \"M\" { token outputs:surface.connect = </M/S.outputs:surface>
           def Shader \"S\" { uniform token info:id = \"UsdPreviewSurface\"
             color3f inputs:diffuseColor.connect = </M/T.outputs:rgb> token outputs:surface }
           def Shader \"T\" { uniform token info:id = \"UsdUVTexture\" asset inputs:file = @tex/a.png@
             float2 inputs:st.connect = </M/R.outputs:result> float3 outputs:rgb }
           def Shader \"R\" { uniform token info:id = \"UsdPrimvarReader_float2\"
             string inputs:varname = \"st\" float2 outputs:result } }\n",
        quad("Q", "rel material:binding = </M>")
    );
    zip(&[
        ("model.usda", layer.as_bytes(), false),
        ("tex/a.png", b"\x89PNG not really", false),
    ])
}

#[test]
fn a_package_brings_its_own_textures() {
    let s = load(&textured_package(), None).unwrap();
    assert_eq!(s.textures.len(), 1);
    assert!(s.materials[0].base_color_texture.is_some());
}

#[test]
fn damaged_files_never_panic() {
    let mut files: Vec<(Vec<u8>, bool)> = vec![(crate_quad(), true), (textured_package(), false)];
    files.push((format!("#usda 1.0\n{}", quad("Q", "")).into_bytes(), false));
    for (bytes, _) in &files {
        for cut in 0..bytes.len() {
            let _ = load(&bytes[..cut], None);
        }
        for at in 0..bytes.len() {
            for v in [0u8, 0xFF, 0x80] {
                let mut copy = bytes.clone();
                copy[at] = v;
                let _ = load(&copy, None);
            }
        }
    }
}

#[test]
fn crafted_files_cost_little() {
    // Nesting without end.
    let deep = format!("#usda 1.0\n{}", "def Xform \"a\" {".repeat(20000));
    assert!(load(deep.as_bytes(), None).is_err());
    // References in a circle, and to themselves.
    let circle = format!(
        "#usda 1.0\ndef Xform \"A\" (references = </B>) {{ }}\ndef Xform \"B\" (references = </A>) {{ {} }}\ndef Xform \"C\" (references = </C>) {{ }}",
        quad("Q", "")
    );
    let _ = load(circle.as_bytes(), None);
    // Far more instances than there is room for.
    let many = "(0,0,0),".repeat(400_000);
    let big = format!(
        "#usda 1.0\ndef PointInstancer \"I\" {{ rel prototypes = [</I/P>] int[] protoIndices = [{}0]
           point3f[] positions = [{many}(0,0,0)] def Mesh \"P\" {{ {QUAD_BODY} }} }}",
        "0,".repeat(400_000)
    );
    if let Ok(s) = load(big.as_bytes(), None) {
        assert!(s.triangle_count() <= 2 * (1 << 18));
        assert!(
            s.warnings
                .iter()
                .any(|w| matches!(w, Warning::Skipped { .. }))
        );
    }
    // A path table that loops, repeats or jumps out of its bounds.
    let spec = || {
        vec![prim(
            "M",
            "Xform",
            vec![],
            vec![prim("N", "Xform", vec![], vec![])],
        )]
    };
    for hit in [
        |e: &mut [(i32, i32, i32)]| e.iter_mut().for_each(|x| x.0 = 0),
        |e: &mut [(i32, i32, i32)]| e.iter_mut().for_each(|x| x.2 = 1),
        |e: &mut [(i32, i32, i32)]| e.iter_mut().for_each(|x| x.2 = i32::MAX),
        |e: &mut [(i32, i32, i32)]| e.iter_mut().for_each(|x| x.2 = i32::MIN),
        |e: &mut [(i32, i32, i32)]| e.iter_mut().for_each(|x| x.1 = i32::MIN),
    ] {
        let bytes = encoder::write_with(spec(), hit);
        let _ = crate_file::parse(bytes);
    }
    // Arrays that claim more than the file holds.
    let lie = Val::Raw(1 << 63 | 24 << 48 | 0xFFFF_FFFF);
    let bytes = encoder::write(vec![prim(
        "M",
        "Mesh",
        vec![],
        vec![attr("points", "point3f[]", lie)],
    )]);
    assert!(load(&bytes, None).is_err());
}

/// Loads every file of a list (`USD_LIST`, one path per line) and writes one JSON line each to `USD_OUT`.
#[test]
#[ignore]
fn load_list() {
    use std::fmt::Write;
    let list = std::fs::read_to_string(std::env::var("USD_LIST").unwrap()).unwrap();
    let mut out = String::new();
    for path in list.lines().filter(|l| !l.is_empty()) {
        let p = std::path::Path::new(path);
        let bytes = std::fs::read(p).unwrap();
        let mut best = f64::MAX;
        let mut scene = None;
        let runs: usize = std::env::var("USD_RUNS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        for _ in 0..runs {
            let t = std::time::Instant::now();
            let r = super::load(&bytes, p.parent());
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
            scene = Some(r);
        }
        match scene.unwrap() {
            Ok(s) => {
                let e = [0, 1, 2].map(|k| s.bounds.max[k] - s.bounds.min[k]);
                let _ = writeln!(
                    out,
                    "{{\"file\":{path:?},\"ok\":true,\"tris\":{},\"extent\":[{},{},{}],\"points\":{},\"mats\":{},\"tex\":{},\"ms\":{best:.2},\"warn\":{:?}}}",
                    s.triangle_count(),
                    e[0],
                    e[1],
                    e[2],
                    s.points.len(),
                    s.materials.len(),
                    s.textures.len(),
                    format!("{:?}", s.warnings)
                );
            }
            Err(e) => {
                let _ = writeln!(
                    out,
                    "{{\"file\":{path:?},\"ok\":false,\"error\":{:?},\"ms\":{best:.2}}}",
                    e.to_string()
                );
            }
        }
    }
    std::fs::write(std::env::var("USD_OUT").unwrap(), out).unwrap();
}

/// Draws every file of a list (`USD_LIST`) with the CPU still renderer into the folder `USD_PNG`.
#[test]
#[ignore]
fn render_list() {
    let list = std::fs::read_to_string(std::env::var("USD_LIST").unwrap()).unwrap();
    let out = std::path::PathBuf::from(std::env::var("USD_PNG").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    for path in list.lines().filter(|l| !l.is_empty()) {
        let p = std::path::Path::new(path);
        let bytes = std::fs::read(p).unwrap();
        let Ok(scene) = super::load(&bytes, p.parent()) else {
            eprintln!("{path}: does not load");
            continue;
        };
        let t = std::time::Instant::now();
        let still = crate::model3d::render_still(&scene, 480, 360);
        let name = p.file_stem().unwrap().to_string_lossy().into_owned();
        let file = std::fs::File::create(out.join(format!("{name}.png"))).unwrap();
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), still.width, still.height);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .unwrap()
            .write_image_data(&still.rgb)
            .unwrap();
        eprintln!("{name}: {:?}", t.elapsed());
    }
}

/// Cuts and mutates every file of a list (`USD_LIST`): no panic, and the slowest load is printed.
#[test]
#[ignore]
fn damage_list() {
    let list = std::fs::read_to_string(std::env::var("USD_LIST").unwrap()).unwrap();
    let mut seed = 0x2545F4914F6CDD1Du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let (mut worst, mut loads, mut accepted) = (0.0f64, 0usize, 0usize);
    for path in list.lines().filter(|l| !l.is_empty()) {
        let p = std::path::Path::new(path);
        let bytes = std::fs::read(p).unwrap();
        let mut copy;
        for k in 0..220 {
            copy = bytes.clone();
            if k < 60 {
                copy.truncate(next() as usize % bytes.len());
            } else {
                for _ in 0..1 + k % 4 {
                    let at = next() as usize % copy.len();
                    copy[at] = next() as u8;
                }
            }
            let t = std::time::Instant::now();
            accepted += usize::from(super::load(&copy, p.parent()).is_ok());
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            if ms > worst {
                worst = ms;
                eprintln!("slowest so far: {ms:.0} ms on {path} (variant {k})");
            }
            loads += 1;
        }
    }
    eprintln!("{loads} damaged loads, {accepted} still loaded, slowest {worst:.0} ms");
}

const TRI: &str = "int[] faceVertexCounts=[3] int[] faceVertexIndices=[0,1,2] point3f[] points=[(0,0,0),(1,0,0),(0,1,0)]";

#[test]
fn time_samples_that_hold_time_samples_end() {
    let rep = 46u64 << 48 | 24;
    let mut bytes = encoder::write(vec![prim(
        "M",
        "Mesh",
        vec![],
        vec![attr("points", "point3f[]", Val::Raw(rep))],
    )]);
    bytes[24..32].copy_from_slice(&8u64.to_le_bytes());
    bytes[32..40].copy_from_slice(&rep.to_le_bytes());
    let _ = load(&bytes, None);
}

#[test]
fn a_long_chain_of_classes_ends() {
    let n = 1000;
    let mut s = String::from("#usda 1.0\n");
    for i in 0..n {
        s.push_str(&format!(
            "class Xform \"c{i}\" (inherits = </c{}>) {{ }}\n",
            i + 1
        ));
    }
    s.push_str(&format!("class Xform \"c{n}\" {{ }}\n"));
    s.push_str(&format!(
        "def Xform \"X\" (inherits = </c0>) {{ def Mesh \"Q\" {{ {TRI} }} }}\n"
    ));
    let scene = load(s.as_bytes(), None).unwrap();
    assert_eq!(scene.triangle_count(), 1);
}

#[test]
fn only_the_six_orders_of_euler_angles_are_rotations() {
    for op in ["rotateQWE", "rotate", "rotateXY", "rotateXYZW", "rotateXXX"] {
        let s = format!(
            "#usda 1.0\ndef Xform \"X\" {{ double3 xformOp:{op} = (1,2,3)
             uniform token[] xformOpOrder = [\"xformOp:{op}\"]
             def Mesh \"Q\" {{ {TRI} }} }}\n"
        );
        let scene = load(s.as_bytes(), None).unwrap();
        assert_eq!(scene.triangle_count(), 1, "{op}");
    }
}

#[test]
fn many_prims_with_one_name_do_not_cost_more_than_their_number() {
    let kids: Vec<_> = (0..20_000)
        .map(|_| prim("N", "Xform", vec![], vec![]))
        .collect();
    let bytes = encoder::write(vec![prim("M", "Xform", vec![], kids)]);
    let _ = crate_file::parse(bytes);
}

#[test]
fn an_instancer_that_holds_itself_adds_nothing() {
    let s = "#usda 1.0\ndef PointInstancer \"I\" { rel prototypes = [</I>, </I>]
        int[] protoIndices = [0,1,0,1] point3f[] positions = [(0,0,0),(1,0,0),(2,0,0),(3,0,0)] }\n";
    if let Ok(scene) = load(s.as_bytes(), None) {
        assert_eq!(scene.triangle_count(), 0);
    }
    // Instancers nested in a chain of prototypes: each prototype is made once.
    let mut s = String::from("#usda 1.0\n");
    let depth = 12;
    for d in 0..depth {
        s.push_str(&format!(
            "def PointInstancer \"I{d}\" {{ rel prototypes = [</I{}>] int[] protoIndices = [0,0,0,0]
             point3f[] positions = [(0,0,0),(1,0,0),(2,0,0),(3,0,0)] }}\n",
            d + 1
        ));
    }
    s.push_str(&format!("def Mesh \"I{depth}\" {{ {TRI} }}\n"));
    let scene = load(s.as_bytes(), None).unwrap();
    assert!(scene.triangle_count() <= 1 << 19);
}

#[test]
fn hidden_instances_are_left_out() {
    let s = format!(
        "#usda 1.0\ndef PointInstancer \"I\" {{ rel prototypes = [</I/P>] int[] protoIndices = [0,0,0]
          point3f[] positions = [(0,0,0),(1,0,0),(2,0,0)] int64[] invisibleIds = [1]
          def Mesh \"P\" {{ {TRI} }} }}\n"
    );
    assert_eq!(load(s.as_bytes(), None).unwrap().triangle_count(), 2);
}

#[test]
fn a_set_of_variants_nobody_selected_adds_no_variant() {
    let body = format!(
        "def Xform \"V\" (prepend variantSets = \"size\") {{
           variantSet \"size\" = {{ \"big\" {{ double3 xformOp:scale = (3, 3, 3) }} }}
           uniform token[] xformOpOrder = [\"xformOp:scale\"]
           def Mesh \"Q\" {{ {TRI} }} }}"
    );
    // The scale op has no value without the variant: the mesh keeps its size.
    let s = open(&body);
    assert!(near(extent(&s)[0], 1.0), "{:?}", extent(&s));
    // A scene with nothing in it but a variant's content shows that variant.
    let s = open(&format!(
        "def Xform \"V\" (prepend variantSets = \"look\") {{
           variantSet \"look\" = {{ \"a\" {{ def Mesh \"Q\" {{ {TRI} }} }} }} }}"
    ));
    assert_eq!(s.triangle_count(), 1);
}

#[test]
fn the_local_opinions_of_every_layer_come_before_any_reference() {
    let strong = String::from(
        "#usda 1.0\nover \"X\" (references = </P>) { }\ndef Xform \"P\" { double3 xformOp:translate = (9, 0, 0)
           uniform token[] xformOpOrder = [\"xformOp:translate\"] }\n"
    );
    let weak = format!(
        "#usda 1.0\ndef Xform \"X\" {{ double3 xformOp:translate = (1, 0, 0)
           uniform token[] xformOpOrder = [\"xformOp:translate\"] def Mesh \"Q\" {{ {TRI} }} }}\n"
    );
    let root = "#usda 1.0\n(\n subLayers = [@strong.usda@, @weak.usda@]\n)\n";
    let bytes = zip(&[
        ("root.usda", root.as_bytes(), false),
        ("strong.usda", strong.as_bytes(), false),
        ("weak.usda", weak.as_bytes(), false),
    ]);
    let s = load(&bytes, None).unwrap();
    assert!(near(s.bounds.min[0], 1.0), "{:?}", s.bounds);
}

#[test]
fn names_that_leave_the_package_are_not_found() {
    let layer = format!(
        "#usda 1.0\n(\n subLayers = [@../outside.usda@, @/etc/x.usda@, @C:/x.usda@, @//host/share/x.usda@]\n)\n{}",
        quad("Q", "")
    );
    let bytes = zip(&[("sub/root.usda", layer.as_bytes(), false)]);
    let s = load(&bytes, None).unwrap();
    assert_eq!(s.triangle_count(), 2);
}

#[test]
fn a_transform2d_turns_the_coordinates() {
    let layer = format!(
        "#usda 1.0\n{}{}",
        "def Material \"M\" { token outputs:surface.connect = </M/S.outputs:surface>
           def Shader \"S\" { uniform token info:id = \"UsdPreviewSurface\"
             color3f inputs:diffuseColor.connect = </M/T.outputs:rgb> token outputs:surface }
           def Shader \"T\" { uniform token info:id = \"UsdUVTexture\" asset inputs:file = @a.png@
             float2 inputs:st.connect = </M/X.outputs:result> float3 outputs:rgb }
           def Shader \"X\" { uniform token info:id = \"UsdTransform2d\" float inputs:rotation = 90
             float2 inputs:scale = (2, 3) float2 inputs:translation = (0.25, 0.5)
             float2 inputs:in.connect = </M/R.outputs:result> float2 outputs:result }
           def Shader \"R\" { uniform token info:id = \"UsdPrimvarReader_float2\"
             string inputs:varname = \"st\" float2 outputs:result } }\n",
        quad("Q", "rel material:binding = </M>")
    );
    let bytes = zip(&[
        ("model.usda", layer.as_bytes(), false),
        ("a.png", b"\x89PNG not really", false),
    ]);
    let s = load(&bytes, None).unwrap();
    let t = s.materials[0]
        .base_color_texture
        .unwrap()
        .transform
        .unwrap();
    assert!(near(t.rotation, std::f32::consts::FRAC_PI_2), "{t:?}");
    assert!(near(t.scale[0], 2.0) && near(t.scale[1], 3.0));
    // A point of the quad at (u, v) in USD space ends at rotate(scale * (u, v)) + translation;
    // the scene's coordinates have v flipped on both sides.
    let (u, v) = (0.3f32, 0.6f32);
    let (su, sv) = (u, 1.0 - v);
    let (x, y) = (t.scale[0] * su, t.scale[1] * sv);
    let (sin, cos) = t.rotation.sin_cos();
    let got = [
        t.offset[0] + cos * x + sin * y, // the same turn as `MaterialUniforms`
        t.offset[1] - sin * x + cos * y,
    ];
    let (qx, qy) = (2.0 * u, 3.0 * v);
    let want = [0.0 * qx - qy + 0.25, qx + 0.5];
    assert!(
        near(got[0], want[0]) && near(got[1], 1.0 - want[1]),
        "{got:?} {want:?}"
    );
}

/// A class, and a reference without a file, keep the targets outside of them.
#[test]
fn a_material_outside_an_inherited_class_is_kept() {
    for arc in ["inherits", "specializes", "references"] {
        let layer = format!(
            "#usda 1.0
             def \"Looks\" {{ def Material \"Red\" {{ token outputs:surface.connect = </Looks/Red/S.outputs:surface>
               def Shader \"S\" {{ uniform token info:id = \"UsdPreviewSurface\"
                 color3f inputs:diffuseColor = (1, 0, 0) token outputs:surface }} }} }}
             class \"_C\" {{ rel material:binding = </Looks/Red> }}
             def Mesh \"X\" ({arc} = </_C>) {{ {TRI} }}\n"
        );
        let s = load(layer.as_bytes(), None).unwrap();
        assert_eq!(s.materials.len(), 1, "{arc}");
        assert!(near(s.materials[0].base_color[0], 1.0), "{arc}");
    }
}
