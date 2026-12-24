//! FBX loader tests. Files are made in code: a small tree of nodes written as ASCII or as binary
//! FBX, so both readers are exercised without any file in the repository.

use super::super::scene::{AlphaMode, TextureSource, Warning};
use super::super::{ModelError, ModelFormat, Scene, load, load_bytes, sniff};

pub(in super::super) enum P {
    I(i32),
    L(i64),
    D(f64),
    S(&'static str),
    /// `Name::Class` in ASCII, `Name\0\x01Class` in binary.
    Object(&'static str, &'static str),
    Doubles(Vec<f64>),
    Ints(Vec<i32>),
}

pub(in super::super) struct N {
    name: &'static str,
    props: Vec<P>,
    kids: Vec<N>,
}

pub(in super::super) fn n(name: &'static str, props: Vec<P>, kids: Vec<N>) -> N {
    N { name, props, kids }
}

fn prop(name: &'static str, kind: &'static str, values: &[f64]) -> N {
    let mut props = vec![P::S(name), P::S(kind), P::S(""), P::S("A")];
    props.extend(values.iter().map(|&v| P::D(v)));
    n("P", props, vec![])
}

fn ascii_props(node: &N) -> String {
    node.props
        .iter()
        .map(|p| match p {
            P::I(v) => v.to_string(),
            P::L(v) => v.to_string(),
            P::D(v) => format!("{v:?}"),
            P::S(s) => format!("\"{s}\""),
            P::Object(name, class) => format!("\"{class}::{name}\""),
            P::Doubles(v) => array(v.len(), v.iter().map(|x| format!("{x:?}"))),
            P::Ints(v) => array(v.len(), v.iter().map(|x| x.to_string())),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn array(len: usize, items: impl Iterator<Item = String>) -> String {
    format!("*{len} {{ a: {} }}", items.collect::<Vec<_>>().join(","))
}

fn write_ascii(nodes: &[N], depth: usize, out: &mut String) {
    for node in nodes {
        let pad = "\t".repeat(depth);
        out.push_str(&format!("{pad}{}: {}", node.name, ascii_props(node)));
        if node.kids.is_empty() {
            out.push('\n');
        } else {
            out.push_str(" {\n");
            write_ascii(&node.kids, depth + 1, out);
            out.push_str(&format!("{pad}}}\n"));
        }
    }
}

fn write_binary(nodes: &[N], out: &mut Vec<u8>, wide: bool) {
    for node in nodes {
        let start = out.len();
        let word = if wide { 8 } else { 4 };
        out.extend(std::iter::repeat_n(0u8, 3 * word));
        out.push(node.name.len() as u8);
        out.extend_from_slice(node.name.as_bytes());
        let props_start = out.len();
        for p in &node.props {
            match p {
                P::I(v) => {
                    out.push(b'I');
                    out.extend_from_slice(&v.to_le_bytes());
                }
                P::L(v) => {
                    out.push(b'L');
                    out.extend_from_slice(&v.to_le_bytes());
                }
                P::D(v) => {
                    out.push(b'D');
                    out.extend_from_slice(&v.to_le_bytes());
                }
                P::S(s) => string(out, s.as_bytes()),
                P::Object(name, class) => {
                    string(out, format!("{name}\0\x01{class}").as_bytes());
                }
                P::Doubles(v) => {
                    out.push(b'd');
                    out.extend_from_slice(&(v.len() as u32).to_le_bytes());
                    out.extend_from_slice(&0u32.to_le_bytes());
                    out.extend_from_slice(&(v.len() as u32 * 8).to_le_bytes());
                    v.iter()
                        .for_each(|x| out.extend_from_slice(&x.to_le_bytes()));
                }
                P::Ints(v) => {
                    out.push(b'i');
                    out.extend_from_slice(&(v.len() as u32).to_le_bytes());
                    out.extend_from_slice(&0u32.to_le_bytes());
                    out.extend_from_slice(&(v.len() as u32 * 4).to_le_bytes());
                    v.iter()
                        .for_each(|x| out.extend_from_slice(&x.to_le_bytes()));
                }
            }
        }
        let props_len = out.len() - props_start;
        if !node.kids.is_empty() {
            write_binary(&node.kids, out, wide);
            out.extend(std::iter::repeat_n(0u8, 3 * word + 1));
        }
        let end = out.len() as u64;
        let head = |v: u64| {
            if wide {
                v.to_le_bytes().to_vec()
            } else {
                (v as u32).to_le_bytes().to_vec()
            }
        };
        let fields = [end, node.props.len() as u64, props_len as u64];
        for (k, v) in fields.iter().enumerate() {
            out[start + k * word..start + (k + 1) * word].copy_from_slice(&head(*v));
        }
    }
}

fn string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(b'S');
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

pub(in super::super) fn ascii(nodes: &[N]) -> Vec<u8> {
    let mut out = String::from("; FBX 7.4.0 project file\n");
    write_ascii(nodes, 0, &mut out);
    out.into_bytes()
}

pub(in super::super) fn binary(nodes: &[N]) -> Vec<u8> {
    let mut out = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    out.extend_from_slice(&7400u32.to_le_bytes());
    write_binary(nodes, &mut out, false);
    out.extend(std::iter::repeat_n(0u8, 13));
    out
}

/// Axis numbers of the file: up, front and coordinate axis with their signs.
struct Axes([i32; 6]);

const Y_UP: Axes = Axes([1, 1, 2, 1, 0, 1]);
const Z_UP: Axes = Axes([2, 1, 1, -1, 0, 1]);

fn globals(axes: &Axes) -> N {
    let names = [
        "UpAxis",
        "UpAxisSign",
        "FrontAxis",
        "FrontAxisSign",
        "CoordAxis",
        "CoordAxisSign",
    ];
    let mut props: Vec<N> = names
        .iter()
        .zip(axes.0)
        .map(|(name, v)| {
            n(
                "P",
                vec![P::S(name), P::S("int"), P::S("Integer"), P::S(""), P::I(v)],
                vec![],
            )
        })
        .collect();
    props.push(prop("UnitScaleFactor", "double", &[1.0]));
    n(
        "GlobalSettings",
        vec![],
        vec![
            n("Version", vec![P::I(1000)], vec![]),
            n("Properties70", vec![], props),
        ],
    )
}

pub(in super::super) fn mesh(
    id: i64,
    name: &'static str,
    vertices: &[[f64; 3]],
    polygons: &[&[i32]],
) -> N {
    let flat: Vec<f64> = vertices.iter().flatten().copied().collect();
    let mut indices = Vec::new();
    for poly in polygons {
        indices.extend_from_slice(&poly[..poly.len() - 1]);
        indices.push(!poly[poly.len() - 1]);
    }
    n(
        "Geometry",
        vec![P::L(id), P::Object(name, "Geometry"), P::S("Mesh")],
        vec![
            n("Vertices", vec![P::Doubles(flat)], vec![]),
            n("PolygonVertexIndex", vec![P::Ints(indices)], vec![]),
            n("GeometryVersion", vec![P::I(124)], vec![]),
        ],
    )
}

/// A normal for every polygon corner.
pub(in super::super) fn normals(per_corner: &[[f64; 3]]) -> N {
    let flat: Vec<f64> = per_corner.iter().flatten().copied().collect();
    n(
        "LayerElementNormal",
        vec![P::I(0)],
        vec![
            n("Version", vec![P::I(101)], vec![]),
            n(
                "MappingInformationType",
                vec![P::S("ByPolygonVertex")],
                vec![],
            ),
            n("ReferenceInformationType", vec![P::S("Direct")], vec![]),
            n("Normals", vec![P::Doubles(flat)], vec![]),
        ],
    )
}

fn model(id: i64, name: &'static str, props: Vec<N>) -> N {
    n(
        "Model",
        vec![P::L(id), P::Object(name, "Model"), P::S("Mesh")],
        vec![
            n("Version", vec![P::I(232)], vec![]),
            n("Properties70", vec![], props),
        ],
    )
}

fn material(id: i64, name: &'static str, shading: &'static str, props: Vec<N>) -> N {
    n(
        "Material",
        vec![P::L(id), P::Object(name, "Material"), P::S("")],
        vec![
            n("Version", vec![P::I(102)], vec![]),
            n("ShadingModel", vec![P::S(shading)], vec![]),
            n("Properties70", vec![], props),
        ],
    )
}

fn connect(child: i64, parent: i64) -> N {
    n("C", vec![P::S("OO"), P::L(child), P::L(parent)], vec![])
}

fn connect_prop(child: i64, parent: i64, property: &'static str) -> N {
    n(
        "C",
        vec![P::S("OP"), P::L(child), P::L(parent), P::S(property)],
        vec![],
    )
}

fn document(axes: &Axes, objects: Vec<N>, connections: Vec<N>) -> Vec<N> {
    vec![
        n(
            "FBXHeaderExtension",
            vec![],
            vec![n("FBXVersion", vec![P::I(7400)], vec![])],
        ),
        globals(axes),
        n("Objects", vec![], objects),
        n("Connections", vec![], connections),
    ]
}

const TRI: [[f64; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

/// One triangle on one model, with the given model properties and extra objects.
fn one_triangle(axes: &Axes, model_props: Vec<N>, extra: Vec<N>, extra_links: Vec<N>) -> Vec<N> {
    let mut objects = vec![
        mesh(100, "tri", &TRI, &[&[0, 1, 2]]),
        model(200, "tri", model_props),
    ];
    objects.extend(extra);
    let mut links = vec![connect(100, 200), connect(200, 0)];
    links.extend(extra_links);
    document(axes, objects, links)
}

/// The sample every test starts from: a quad with a material, in both encodings.
pub(in super::super) fn sample() -> Vec<N> {
    let verts = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    document(
        &Y_UP,
        vec![
            mesh(100, "quad", &verts, &[&[0, 1, 2, 3]]),
            model(200, "quad", vec![]),
            material(
                300,
                "red",
                "phong",
                vec![prop("DiffuseColor", "Color", &[1.0, 0.0, 0.0])],
            ),
        ],
        vec![connect(100, 200), connect(200, 0), connect(300, 200)],
    )
}

pub(in super::super) fn both(nodes: &[N]) -> [Vec<u8>; 2] {
    [ascii(nodes), binary(nodes)]
}

fn load_fbx(bytes: &[u8]) -> Result<Scene, ModelError> {
    load_bytes(bytes, ModelFormat::Fbx, None)
}

fn face_normal(scene: &Scene, triangle: usize) -> [f32; 3] {
    let i = &scene.indices[triangle * 3..triangle * 3 + 3];
    let p = |k: usize| scene.vertices[i[k] as usize].position;
    let (a, b, c) = (p(0), p(1), p(2));
    let (u, v) = (
        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
    );
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

#[test]
fn a_quad_becomes_two_triangles_in_both_encodings() {
    for bytes in both(&sample()) {
        let scene = load_fbx(&bytes).unwrap();
        assert_eq!(scene.format, ModelFormat::Fbx);
        assert_eq!((scene.triangle_count(), scene.vertex_count()), (2, 4));
        assert_eq!(scene.bounds.max, [1.0, 1.0, 0.0]);
        // The red material arrives as a linear colour.
        assert_eq!(scene.materials.len(), 1);
        assert_eq!(scene.materials[0].base_color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(scene.materials[0].name, "red");
        assert_eq!(scene.parts[0].material, Some(0));
        assert_eq!(scene.up, super::super::UpAxis::Y);
    }
}

#[test]
fn the_format_is_found_by_content() {
    let [text, bin] = both(&sample());
    assert_eq!(sniff(&text, None), Some(ModelFormat::Fbx));
    assert_eq!(sniff(&bin, None), Some(ModelFormat::Fbx));
    // A name that says OBJ does not turn an FBX into one.
    assert_eq!(sniff(&bin, Some(ModelFormat::Obj)), Some(ModelFormat::Fbx));
}

#[test]
fn a_z_up_file_stands_upright() {
    let nodes = one_triangle(&Z_UP, vec![], vec![], vec![]);
    let mut nodes_z = nodes;
    // Move the third corner up the file's own Z axis.
    nodes_z[2] = n(
        "Objects",
        vec![],
        vec![
            mesh(
                100,
                "tri",
                &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 2.0]],
                &[&[0, 1, 2]],
            ),
            model(200, "tri", vec![]),
        ],
    );
    for bytes in both(&nodes_z) {
        let scene = load_fbx(&bytes).unwrap();
        assert!(
            (scene.bounds.max[1] - 2.0).abs() < 1e-5,
            "{:?}",
            scene.bounds
        );
        assert!(scene.bounds.max[2].abs() < 1e-5, "{:?}", scene.bounds);
    }
}

#[test]
fn polygons_are_triangulated_and_short_faces_skipped() {
    let verts = [
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [3.0, 1.0, 0.0],
        [1.0, 2.0, 0.0],
        [-1.0, 1.0, 0.0],
    ];
    let nodes = document(
        &Y_UP,
        vec![
            mesh(100, "poly", &verts, &[&[0, 1, 2, 3, 4], &[0, 1]]),
            model(200, "poly", vec![]),
        ],
        vec![connect(100, 200), connect(200, 0)],
    );
    for bytes in both(&nodes) {
        let scene = load_fbx(&bytes).unwrap();
        assert_eq!(scene.triangle_count(), 3);
        assert!(
            scene
                .warnings
                .iter()
                .any(|w| matches!(w, Warning::Skipped { count: 1, .. }))
        );
    }
}

#[test]
fn hidden_nodes_and_their_children_are_not_drawn() {
    let hidden = prop("Visibility", "Visibility", &[0.0]);
    let tri = |id: i64| mesh(id, "tri", &TRI, &[&[0, 1, 2]]);
    let nodes = document(
        &Y_UP,
        vec![
            tri(100),
            tri(101),
            model(200, "shown", vec![]),
            model(201, "hidden", vec![hidden]),
            model(202, "child", vec![]),
        ],
        vec![
            connect(100, 200),
            connect(101, 202),
            connect(200, 0),
            connect(201, 0),
            connect(202, 201),
        ],
    );
    for bytes in both(&nodes) {
        assert_eq!(load_fbx(&bytes).unwrap().triangle_count(), 1);
    }
}

#[test]
fn a_mesh_shown_by_two_nodes_is_placed_twice() {
    let at = |x: f64| prop("Lcl Translation", "Lcl Translation", &[x, 0.0, 0.0]);
    let nodes = document(
        &Y_UP,
        vec![
            mesh(100, "tri", &TRI, &[&[0, 1, 2]]),
            model(200, "a", vec![at(0.0)]),
            model(201, "b", vec![at(10.0)]),
        ],
        vec![
            connect(100, 200),
            connect(100, 201),
            connect(200, 0),
            connect(201, 0),
        ],
    );
    for bytes in both(&nodes) {
        let scene = load_fbx(&bytes).unwrap();
        assert_eq!((scene.triangle_count(), scene.vertex_count()), (2, 6));
        assert_eq!((scene.bounds.min[0], scene.bounds.max[0]), (0.0, 11.0));
    }
}

#[test]
fn a_mirrored_node_keeps_its_triangles_facing_the_same_way() {
    let plain = one_triangle(&Y_UP, vec![], vec![], vec![]);
    let mirrored = one_triangle(
        &Y_UP,
        vec![prop("Lcl Scaling", "Lcl Scaling", &[-1.0, 1.0, 1.0])],
        vec![],
        vec![],
    );
    for (a, b) in both(&plain).into_iter().zip(both(&mirrored)) {
        let (a, b) = (load_fbx(&a).unwrap(), load_fbx(&b).unwrap());
        assert_eq!(b.bounds.min[0], -1.0);
        assert!(face_normal(&a, 0)[2] > 0.0);
        assert!(
            face_normal(&b, 0)[2] > 0.0,
            "mirroring must reverse the winding"
        );
    }
}

#[test]
fn file_normals_are_used_when_every_corner_has_one() {
    let mut nodes = one_triangle(&Y_UP, vec![], vec![], vec![]);
    let Some(geometry) = nodes[2].kids.first_mut() else {
        unreachable!()
    };
    geometry.kids.push(normals(&[[0.0, 0.0, -1.0]; 3]));
    for bytes in both(&nodes) {
        let scene = load_fbx(&bytes).unwrap();
        // The winding says +Z; the file says -Z and wins.
        assert!(scene.vertices.iter().all(|v| v.normal == [0.0, 0.0, -1.0]));
    }
    let generated = load_fbx(&ascii(&one_triangle(&Y_UP, vec![], vec![], vec![]))).unwrap();
    assert!(
        generated
            .vertices
            .iter()
            .all(|v| v.normal == [0.0, 0.0, 1.0])
    );
}

#[test]
fn phong_shininess_and_transparency_become_roughness_and_alpha() {
    let mat = material(
        300,
        "glass",
        "phong",
        vec![
            prop("ShininessExponent", "Number", &[48.0]),
            prop("TransparencyFactor", "Number", &[0.75]),
            prop("EmissiveColor", "Color", &[0.0, 0.0, 0.0]),
        ],
    );
    let nodes = one_triangle(&Y_UP, vec![], vec![mat], vec![connect(300, 200)]);
    for bytes in both(&nodes) {
        let m = &load_fbx(&bytes).unwrap().materials[0];
        assert!(
            (m.roughness - (2.0f32 / 50.0).sqrt()).abs() < 1e-5,
            "{}",
            m.roughness
        );
        assert_eq!(m.alpha, AlphaMode::Blend);
        assert!((m.base_color[3] - 0.25).abs() < 1e-5);
    }
}

fn one_material(props: Vec<N>) -> crate::model3d::Material {
    let mat = material(300, "m", "phong", props);
    let nodes = one_triangle(&Y_UP, vec![], vec![mat], vec![connect(300, 200)]);
    load_fbx(&binary(&nodes)).unwrap().materials.remove(0)
}

#[test]
fn opaque_exporter_defaults_stay_opaque_and_classic_opacity_counts() {
    // Maya: a transparency factor of 1 with a black transparent colour is an opaque surface.
    let m = one_material(vec![
        prop("TransparencyFactor", "Number", &[1.0]),
        prop("TransparentColor", "Color", &[0.0, 0.0, 0.0]),
    ]);
    assert_eq!(m.alpha, AlphaMode::Opaque);
    // A factor of 0.5 with a mid-grey transparent colour is a quarter transparent.
    let m = one_material(vec![
        prop("TransparencyFactor", "Number", &[0.5]),
        prop("TransparentColor", "Color", &[0.5, 0.5, 0.5]),
    ]);
    assert!((m.base_color[3] - 0.75).abs() < 1e-5, "{:?}", m.base_color);
    // The classic Opacity property.
    let m = one_material(vec![prop("Opacity", "Number", &[0.4])]);
    assert_eq!(m.alpha, AlphaMode::Blend);
    assert!((m.base_color[3] - 0.4).abs() < 1e-5);
}

#[test]
fn the_diffuse_factor_multiplies_the_colour_as_stored() {
    let m = one_material(vec![
        prop("DiffuseColor", "Color", &[0.5, 0.5, 0.5]),
        prop("DiffuseFactor", "Number", &[0.5]),
    ]);
    let want = crate::model3d::color::srgb_to_linear(0.25);
    assert!((m.base_color[0] - want).abs() < 1e-4, "{:?}", m.base_color);
}

#[test]
fn a_texture_name_with_a_drive_or_stream_cannot_leave_the_folders() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.png"), b"png").unwrap();
    for name in ["C:secret.png", "x.png:stream", "/etc/../secret.png"] {
        let name: &'static str = name;
        let (objects, links) = texture_objects(name);
        let nodes = one_triangle(&Y_UP, vec![], objects, links);
        let scene = load_bytes(&binary(&nodes), ModelFormat::Fbx, Some(dir.path())).unwrap();
        for t in &scene.textures {
            if let TextureSource::File(p) = &t.source {
                assert!(p.starts_with(dir.path()), "{name}: {p:?}");
            }
        }
    }
}

fn texture_objects(file: &'static str) -> (Vec<N>, Vec<N>) {
    let video = n(
        "Video",
        vec![P::L(400), P::Object("tex", "Video"), P::S("Clip")],
        vec![
            n("Type", vec![P::S("Clip")], vec![]),
            n("FileName", vec![P::S(file)], vec![]),
            n("RelativeFilename", vec![P::S(file)], vec![]),
        ],
    );
    let texture = n(
        "Texture",
        vec![P::L(401), P::Object("tex", "Texture"), P::S("")],
        vec![
            n("Type", vec![P::S("TextureVideoClip")], vec![]),
            n("FileName", vec![P::S(file)], vec![]),
            n("RelativeFilename", vec![P::S(file)], vec![]),
        ],
    );
    (
        vec![video, texture, material(300, "m", "phong", vec![])],
        vec![
            connect(400, 401),
            connect_prop(401, 300, "DiffuseColor"),
            connect(300, 200),
        ],
    )
}

#[test]
fn textures_are_looked_up_through_the_resource_rules() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("textures")).unwrap();
    std::fs::write(dir.path().join("textures").join("wood.png"), b"png").unwrap();
    // The stored name is the author's own absolute path: only the file name counts, and it is found
    // in the `textures` folder.
    let (objects, links) = texture_objects("C:\\Users\\someone\\art\\wood.png");
    let nodes = one_triangle(&Y_UP, vec![], objects, links);
    let scene = load_bytes(&binary(&nodes), ModelFormat::Fbx, Some(dir.path())).unwrap();
    assert_eq!(scene.textures.len(), 1);
    match &scene.textures[0].source {
        TextureSource::File(p) => assert_eq!(p, &dir.path().join("textures").join("wood.png")),
        other => panic!("{other:?}"),
    }
    assert!(scene.materials[0].base_color_texture.is_some());
    // A texture no folder has is a warning, and the model still loads.
    let (objects, links) = texture_objects("nothing.png");
    let nodes = one_triangle(&Y_UP, vec![], objects, links);
    let scene = load_bytes(&ascii(&nodes), ModelFormat::Fbx, Some(dir.path())).unwrap();
    assert!(scene.textures.is_empty());
    assert!(
        scene
            .warnings
            .iter()
            .any(|w| matches!(w, Warning::MissingFile(_)))
    );
}

#[test]
fn only_fbx_is_read_as_fbx() {
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    assert!(matches!(load_fbx(obj), Err(ModelError::Malformed(_))));
    assert!(matches!(
        load_fbx(b""),
        Err(ModelError::Malformed(_) | ModelError::Empty)
    ));
    // A file that is a valid FBX without a mesh has no geometry.
    let none = document(&Y_UP, vec![], vec![]);
    assert!(matches!(load_fbx(&binary(&none)), Err(ModelError::Empty)));
}

#[test]
fn load_finds_an_fbx_by_its_extension_and_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Part.FBX");
    std::fs::write(&path, binary(&sample())).unwrap();
    assert_eq!(load(&path).unwrap().format, ModelFormat::Fbx);
}

#[test]
fn a_skinned_mesh_shows_the_saved_pose() {
    let identity: Vec<f64> = (0..16)
        .map(|i| if i % 5 == 0 { 1.0 } else { 0.0 })
        .collect();
    let bone = n(
        "Model",
        vec![P::L(500), P::Object("bone", "Model"), P::S("LimbNode")],
        vec![
            n("Version", vec![P::I(232)], vec![]),
            n(
                "Properties70",
                vec![],
                vec![prop("Lcl Translation", "Lcl Translation", &[0.0, 5.0, 0.0])],
            ),
        ],
    );
    let skin = n(
        "Deformer",
        vec![P::L(600), P::Object("skin", "Deformer"), P::S("Skin")],
        vec![n("Version", vec![P::I(101)], vec![])],
    );
    let cluster = n(
        "Deformer",
        vec![
            P::L(601),
            P::Object("cluster", "SubDeformer"),
            P::S("Cluster"),
        ],
        vec![
            n("Version", vec![P::I(100)], vec![]),
            n("Indexes", vec![P::Ints(vec![0, 1, 2])], vec![]),
            n("Weights", vec![P::Doubles(vec![1.0; 3])], vec![]),
            n("Transform", vec![P::Doubles(identity.clone())], vec![]),
            n("TransformLink", vec![P::Doubles(identity)], vec![]),
        ],
    );
    let nodes = one_triangle(
        &Y_UP,
        vec![],
        vec![bone, skin, cluster],
        vec![
            connect(500, 0),
            connect(600, 100),
            connect(601, 600),
            connect(500, 601),
        ],
    );
    for bytes in both(&nodes) {
        let scene = load_fbx(&bytes).unwrap();
        // The triangle lies in y 0..1 and the bone sits five units up.
        assert!(
            (scene.bounds.min[1] - 5.0).abs() < 1e-4,
            "{:?}",
            scene.bounds
        );
        assert!(
            (scene.bounds.max[1] - 6.0).abs() < 1e-4,
            "{:?}",
            scene.bounds
        );
    }
}

fn file_texture_nodes(video: i64, texture: i64, file: &'static str) -> Vec<N> {
    let body = |id| {
        vec![
            n("Type", vec![P::S(id)], vec![]),
            n("FileName", vec![P::S(file)], vec![]),
            n("RelativeFilename", vec![P::S(file)], vec![]),
        ]
    };
    vec![
        n(
            "Video",
            vec![P::L(video), P::Object("tex", "Video"), P::S("Clip")],
            body("Clip"),
        ),
        n(
            "Texture",
            vec![P::L(texture), P::Object("tex", "Texture"), P::S("")],
            body("TextureVideoClip"),
        ),
    ]
}

/// A phong material with a texture on its shininess; ufbx reads that as the roughness map.
fn roughness_map_scene() -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let mut objects = vec![material(300, "m", "phong", vec![])];
    objects.extend(file_texture_nodes(400, 401, "rough.png"));
    let links = vec![
        connect(300, 200),
        connect(400, 401),
        connect_prop(401, 300, "ShininessExponent"),
    ];
    std::fs::write(dir.path().join("rough.png"), b"png").unwrap();
    let nodes = one_triangle(&Y_UP, vec![], objects, links);
    load_bytes(&binary(&nodes), ModelFormat::Fbx, Some(dir.path())).unwrap()
}

#[test]
fn a_roughness_map_alone_becomes_a_combined_texture_without_a_warning() {
    use crate::model3d::{Combine, Fill};
    let scene = roughness_map_scene();
    assert!(
        !scene
            .warnings
            .iter()
            .any(|w| matches!(w, Warning::Skipped { .. })),
        "{:?}",
        scene.warnings
    );
    let m = &scene.materials[0];
    let t = m.metal_texture.expect("a metal texture");
    let TextureSource::Combined(c) = &scene.textures[t.texture as usize].source else {
        panic!("{:?}", scene.textures);
    };
    let Combine { rgba } = &**c;
    assert!(
        matches!(rgba[1], Fill::Channel { channel: 0, .. }),
        "{rgba:?}"
    );
    assert!(matches!(rgba[2], Fill::Value(_)));
    assert_eq!((m.roughness, m.metallic), (1.0, 1.0));
}
