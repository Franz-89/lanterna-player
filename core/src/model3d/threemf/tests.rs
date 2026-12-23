//! 3MF loader tests. Packages are built in code: a small ZIP writer (stored or deflated entries)
//! and model text, so no file in the repository is needed.

use std::io::Write;

use flate2::Compression;
use flate2::write::DeflateEncoder;

use super::super::scene::{Scene, TextureSource, UpAxis, Warning};
use super::super::{ModelError, ModelFormat, load, load_bytes, sniff};
use super::zip::Package;

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                crc >> 1 ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A ZIP file of (name, bytes, deflated) entries.
pub(in super::super) fn zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, data, deflated) in entries {
        let packed = if *deflated {
            let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        } else {
            data.to_vec()
        };
        let method: u16 = if *deflated { 8 } else { 0 };
        let offset = out.len() as u32;
        let head = |out: &mut Vec<u8>, sig: [u8; 4], central: bool| {
            out.extend_from_slice(&sig);
            if central {
                out.extend_from_slice(&20u16.to_le_bytes());
            }
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&crc32(data).to_le_bytes());
            out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
        };
        head(&mut out, [b'P', b'K', 3, 4], false);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);
        head(&mut central, [b'P', b'K', 1, 2], true);
        central.extend_from_slice(&[0; 10]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&[b'P', b'K', 5, 6, 0, 0, 0, 0]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

const CORE: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";
const MATERIAL: &str = "http://schemas.microsoft.com/3dmanufacturing/material/2015/02";
const PRODUCTION: &str = "http://schemas.microsoft.com/3dmanufacturing/production/2015/06";
const BEAM: &str = "http://schemas.microsoft.com/3dmanufacturing/beamlattice/2017/02";

const TYPES: &str = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#;
const RELS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"#;

pub(in super::super) fn model(resources: &str, build: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><model unit="millimeter" xmlns="{CORE}" xmlns:m="{MATERIAL}" xmlns:p="{PRODUCTION}" xmlns:b="{BEAM}"><resources>{resources}</resources><build>{build}</build></model>"#
    )
}

pub(in super::super) fn package(model: &str, deflated: bool) -> Vec<u8> {
    zip(&[
        ("[Content_Types].xml", TYPES.as_bytes(), deflated),
        ("_rels/.rels", RELS.as_bytes(), deflated),
        ("3D/3dmodel.model", model.as_bytes(), deflated),
    ])
}

const QUAD: &str = r#"<mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="2" y="0" z="0"/><vertex x="2" y="3" z="0"/><vertex x="0" y="3" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/><triangle v1="0" v2="2" v3="3"/></triangles></mesh>"#;

fn object(id: u32, extra: &str, body: &str) -> String {
    format!(r#"<object id="{id}" type="model"{extra}>{body}</object>"#)
}

pub(in super::super) fn sample() -> Vec<u8> {
    let resources = object(1, "", QUAD);
    package(&model(&resources, r#"<item objectid="1"/>"#), true)
}

fn load_3mf(bytes: &[u8]) -> Result<Scene, ModelError> {
    load_bytes(bytes, ModelFormat::ThreeMf, None)
}

fn from_model(resources: &str, build: &str) -> Result<Scene, ModelError> {
    load_3mf(&package(&model(resources, build), false))
}

#[test]
fn a_mesh_loads_from_stored_and_deflated_packages() {
    for deflated in [false, true] {
        let m = model(&object(1, "", QUAD), r#"<item objectid="1"/>"#);
        let scene = load_3mf(&package(&m, deflated)).unwrap();
        assert_eq!(scene.format, ModelFormat::ThreeMf);
        assert_eq!(scene.up, UpAxis::Z);
        assert_eq!((scene.triangle_count(), scene.vertex_count()), (2, 4));
        assert_eq!(scene.bounds.max, [2.0, 3.0, 0.0]);
        // No colour in the file: the default material and no vertex colours.
        assert!(scene.materials.is_empty() && !scene.vertex_colors);
        assert!(scene.vertices.iter().all(|v| v.normal == [0.0, 0.0, 1.0]));
    }
}

#[test]
fn the_format_is_found_by_content_and_other_zips_are_not_3mf() {
    let bytes = sample();
    assert_eq!(sniff(&bytes, None), Some(ModelFormat::ThreeMf));
    assert_eq!(
        sniff(&bytes, Some(ModelFormat::Obj)),
        Some(ModelFormat::ThreeMf)
    );
    let other = zip(&[
        ("word/document.xml", b"<w/>", true),
        ("[Content_Types].xml", b"<Types/>", false),
    ]);
    assert_eq!(sniff(&other, None), None);
    // By its name a damaged `.3mf` is still read as one, and refused.
    assert_eq!(
        sniff(&other, Some(ModelFormat::ThreeMf)),
        Some(ModelFormat::ThreeMf)
    );
    assert!(load_3mf(&other).is_err());
}

#[test]
fn load_reads_a_file_by_its_extension_and_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Part.3MF");
    std::fs::write(&path, sample()).unwrap();
    assert_eq!(load(&path).unwrap().format, ModelFormat::ThreeMf);
}

#[test]
fn components_and_build_items_move_meshes_and_flip_mirrored_ones() {
    // A transform is the 12 numbers of a row-vector matrix: three rows of rotation and scale, then
    // the offset.
    let resources = format!(
        "{}{}{}",
        object(1, "", QUAD),
        object(
            2,
            "",
            r#"<components><component objectid="1" transform="1 0 0 0 1 0 0 0 1 10 0 0"/><component objectid="1" transform="-1 0 0 0 1 0 0 0 1 0 0 0"/></components>"#
        ),
        object(
            3,
            "",
            r#"<components><component objectid="2" transform="1 0 0 0 1 0 0 0 1 0 0 5"/></components>"#
        ),
    );
    let scene = from_model(
        &resources,
        r#"<item objectid="3" transform="1 0 0 0 1 0 0 0 1 0 100 0"/>"#,
    )
    .unwrap();
    assert_eq!(scene.triangle_count(), 4);
    assert_eq!(scene.bounds.min, [-2.0, 100.0, 5.0]);
    assert_eq!(scene.bounds.max, [12.0, 103.0, 5.0]);
    // The mirrored copy still faces up (+Z): its winding was reversed.
    let facing: Vec<f32> = (0..4)
        .map(|t| {
            let p = |k: usize| scene.vertices[scene.indices[t * 3 + k] as usize].position;
            let (a, b, c) = (p(0), p(1), p(2));
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        })
        .collect();
    assert!(facing.iter().all(|&f| f > 0.0), "{facing:?}");
}

#[test]
fn components_that_contain_themselves_are_refused() {
    let cycle = format!(
        "{}{}",
        object(
            1,
            "",
            r#"<components><component objectid="2"/></components>"#
        ),
        object(
            2,
            "",
            r#"<components><component objectid="1"/></components>"#
        ),
    );
    assert!(matches!(
        from_model(&cycle, r#"<item objectid="1"/>"#),
        Err(ModelError::Malformed(_))
    ));
    // A chain deeper than the limit is refused too.
    let mut deep = object(0, "", QUAD);
    for i in 1..=40 {
        deep.push_str(&object(
            i,
            "",
            &format!(
                r#"<components><component objectid="{}"/></components>"#,
                i - 1
            ),
        ));
    }
    assert!(matches!(
        from_model(&deep, r#"<item objectid="40"/>"#),
        Err(ModelError::Malformed(_))
    ));
}

#[test]
fn a_tree_that_repeats_a_mesh_exponentially_is_refused_before_it_is_built() {
    let mut r = object(0, "", QUAD);
    for i in 1..=25u32 {
        let c = format!(r#"<component objectid="{}"/>"#, i - 1);
        r.push_str(&object(i, "", &format!("<components>{c}{c}</components>")));
    }
    // 2^25 copies of a quad: far over the limit.
    assert!(matches!(
        from_model(&r, r#"<item objectid="25"/>"#),
        Err(ModelError::Malformed(_))
    ));
}

#[test]
fn other_and_support_objects_are_not_drawn_and_unprintable_items_are() {
    let r = format!(
        "{}{}{}{}",
        object(1, "", QUAD),
        r#"<object id="2" type="support"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object>"#,
        r#"<object id="3" type="other"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object>"#,
        r#"<object id="4" type="surface"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="1" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2"/></triangles></mesh></object>"#,
    );
    let build = r#"<item objectid="1" printable="0"/><item objectid="2"/><item objectid="3"/><item objectid="4"/>"#;
    assert_eq!(from_model(&r, build).unwrap().triangle_count(), 3);
}

#[test]
fn base_materials_and_colour_groups_become_vertex_colours() {
    let resources = format!(
        r##"<basematerials id="10"><base name="red" displaycolor="#FF0000"/><base name="blue" displaycolor="#0000FF80"/></basematerials><m:colorgroup id="11"><m:color color="#00FF00"/><m:color color="#FFFF00"/><m:color color="#FF00FF"/></m:colorgroup>{}"##,
        object(
            1,
            "",
            r#"<mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="1" y="1" z="0"/><vertex x="0" y="1" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2" pid="10" p1="1"/><triangle v1="0" v2="2" v3="3" pid="11" p1="0" p2="1" p3="2"/></triangles></mesh>"#
        )
    );
    let scene = from_model(&resources, r#"<item objectid="1"/>"#).unwrap();
    assert!(scene.vertex_colors);
    let colors: Vec<[u8; 4]> = scene
        .indices
        .iter()
        .map(|&i| scene.vertices[i as usize].color)
        .collect();
    // The base material colours its whole triangle; the colour group colours the corners.
    assert_eq!(&colors[..3], &[[0, 0, 255, 128]; 3]);
    assert_eq!(
        &colors[3..],
        &[[0, 255, 0, 255], [255, 255, 0, 255], [255, 0, 255, 255]]
    );
}

#[test]
fn a_texture_group_makes_a_textured_material_with_flipped_v() {
    let png: &[u8] = b"\x89PNG fake";
    let resources = format!(
        r#"<m:texture2d id="20" path="/3D/Texture/a.png" contenttype="image/png" tilestyleu="clamp"/><m:texture2dgroup id="21" texid="20"><m:tex2coord u="0" v="0"/><m:tex2coord u="1" v="0"/><m:tex2coord u="1" v="0.25"/></m:texture2dgroup>{}"#,
        object(
            1,
            r#" pid="21" pindex="0""#,
            r#"<mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="1" y="1" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2" p1="0" p2="1" p3="2"/></triangles></mesh>"#
        )
    );
    let m = model(&resources, r#"<item objectid="1"/>"#);
    let bytes = zip(&[
        ("[Content_Types].xml", TYPES.as_bytes(), true),
        ("_rels/.rels", RELS.as_bytes(), true),
        ("3D/3dmodel.model", m.as_bytes(), true),
        ("3D/Texture/a.png", png, false),
    ]);
    let scene = load_3mf(&bytes).unwrap();
    assert_eq!((scene.materials.len(), scene.textures.len()), (1, 1));
    assert!(scene.materials[0].base_color_texture.is_some());
    assert_eq!(scene.parts[0].material, Some(0));
    match &scene.textures[0].source {
        TextureSource::Embedded { bytes, mime } => {
            assert_eq!(&bytes[..], png);
            assert_eq!(mime.as_deref(), Some("image/png"));
        }
        other => panic!("{other:?}"),
    }
    let mut uvs: Vec<[f32; 2]> = scene.vertices.iter().map(|v| v.uv).collect();
    uvs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(uvs, [[0.0, 1.0], [1.0, 0.75], [1.0, 1.0]]);
}

#[test]
fn production_parts_are_read_from_their_own_files() {
    let part = model(&object(5, "", QUAD), "");
    let root = model(
        &object(
            1,
            "",
            r#"<components><component p:path="/3D/Objects/o.model" objectid="5" transform="1 0 0 0 1 0 0 0 1 0 0 7"/></components>"#,
        ),
        r#"<item objectid="1"/>"#,
    );
    let bytes = zip(&[
        ("[Content_Types].xml", TYPES.as_bytes(), true),
        ("_rels/.rels", RELS.as_bytes(), true),
        ("3D/3dmodel.model", root.as_bytes(), true),
        ("3D/Objects/o.model", part.as_bytes(), true),
    ]);
    let scene = load_3mf(&bytes).unwrap();
    assert_eq!(scene.triangle_count(), 2);
    assert_eq!(scene.bounds.max[2], 7.0);
}

#[test]
fn a_slicer_project_colours_parts_with_their_filament() {
    let resources = format!(
        "{}{}",
        object(1, "", QUAD),
        object(
            2,
            "",
            r#"<components><component objectid="1"/></components>"#
        )
    );
    let m = model(&resources, r#"<item objectid="2"/>"#);
    let settings = r#"<config><object id="2"><metadata key="name" value="x"/><metadata key="extruder" value="1"/><part id="1" subtype="normal_part"><metadata key="extruder" value="2"/></part></object></config>"#;
    let project = r##"{"filament_colour":["#FF0000","#00FF00"],"other":[1,2]}"##;
    let bytes = zip(&[
        ("[Content_Types].xml", TYPES.as_bytes(), true),
        ("_rels/.rels", RELS.as_bytes(), true),
        ("3D/3dmodel.model", m.as_bytes(), true),
        ("Metadata/model_settings.config", settings.as_bytes(), true),
        ("Metadata/project_settings.config", project.as_bytes(), true),
    ]);
    let scene = load_3mf(&bytes).unwrap();
    assert!(scene.vertex_colors);
    assert!(scene.vertices.iter().all(|v| v.color == [0, 255, 0, 255]));
}

#[test]
fn lattices_are_ignored_with_a_warning_and_alone_they_are_unsupported() {
    let lattice = r#"<b:beamlattice minlength="1" radius="1"><b:beams><b:beam v1="0" v2="1"/></b:beams></b:beamlattice>"#;
    let with = QUAD.replace("</mesh>", &format!("{lattice}</mesh>"));
    let scene = from_model(&object(1, "", &with), r#"<item objectid="1"/>"#).unwrap();
    assert_eq!(scene.triangle_count(), 2);
    assert!(
        scene
            .warnings
            .iter()
            .any(|w| matches!(w, Warning::IgnoredExtension(_)))
    );
    let only = r#"<mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/></vertices><triangles/>"#.to_string() + lattice + "</mesh>";
    assert!(matches!(
        from_model(&object(1, "", &only), r#"<item objectid="1"/>"#),
        Err(ModelError::Unsupported(_))
    ));
}

#[test]
fn encrypted_and_zip64_packages_are_unsupported() {
    let m = model(&object(1, "", QUAD), r#"<item objectid="1"/>"#);
    let secure = zip(&[
        ("[Content_Types].xml", TYPES.as_bytes(), true),
        ("_rels/.rels", RELS.as_bytes(), true),
        ("3D/3dmodel.model", m.as_bytes(), true),
        ("Secure/keystore.xml", b"<keystore/>", false),
    ]);
    assert!(matches!(load_3mf(&secure), Err(ModelError::Unsupported(_))));
    let mut z = sample();
    // Mark the first directory record as ZIP64 (size 0xFFFFFFFF).
    let at = z.windows(4).position(|w| w == [b'P', b'K', 1, 2]).unwrap();
    z[at + 24..at + 28].copy_from_slice(&[0xFF; 4]);
    assert!(matches!(load_3mf(&z), Err(ModelError::Unsupported(_))));
}

#[test]
fn a_zip_bomb_is_stopped_by_what_it_really_unpacks() {
    // 8 MiB of zeros deflate to a few KiB, while the entry declares 10 bytes.
    let zeros = vec![0u8; 8 << 20];
    let mut z = zip(&[("big.bin", &zeros, true)]);
    let at = z.windows(4).position(|w| w == [b'P', b'K', 1, 2]).unwrap();
    z[at + 24..at + 28].copy_from_slice(&10u32.to_le_bytes());
    let package = Package::open(&z).unwrap();
    let started = std::time::Instant::now();
    assert!(package.read("big.bin", 1 << 20).is_err());
    assert!(started.elapsed().as_secs() < 5);
    // An honest entry over the limit is refused without inflating it.
    let honest = zip(&[("big.bin", &zeros, true)]);
    assert!(
        Package::open(&honest)
            .unwrap()
            .read("big.bin", 1 << 20)
            .is_err()
    );
    assert!(
        Package::open(&honest)
            .unwrap()
            .read("BIG.bin", 16 << 20)
            .unwrap()
            .is_some()
    );
}

#[test]
fn a_tree_that_repeats_an_empty_object_is_not_walked() {
    // Depth 31 of two components each ends in an object with no triangles: 2^31 visits if walked.
    let mut r = object(0, "", "<mesh><vertices/><triangles/></mesh>");
    for i in 1..=31u32 {
        let c = format!(r#"<component objectid="{}"/>"#, i - 1);
        r.push_str(&object(i, "", &format!("<components>{c}{c}</components>")));
    }
    r.push_str(&object(40, "", QUAD));
    let started = std::time::Instant::now();
    let scene = from_model(&r, r#"<item objectid="31"/><item objectid="40"/>"#).unwrap();
    assert_eq!(scene.triangle_count(), 2);
    assert!(started.elapsed().as_secs() < 5);
}

#[test]
fn corners_that_share_a_vertex_and_a_property_are_one_vertex() {
    let m = model(
        &format!(
            r##"<colorgroup xmlns="{MATERIAL}" id="5"><color color="#FF0000"/><color color="#00FF00"/></colorgroup>{}"##,
            object(
                1,
                "",
                r#"<mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="1" y="1" z="0"/><vertex x="0" y="1" z="0"/></vertices><triangles><triangle v1="0" v2="1" v3="2" pid="5" p1="0" p2="1" p3="0"/><triangle v1="0" v2="2" v3="3" pid="5" p1="0" p2="0" p3="1"/></triangles></mesh>"#
            )
        ),
        r#"<item objectid="1"/>"#,
    );
    let parsed = super::model::parse(m.as_bytes()).unwrap();
    let built = super::shape::build(&parsed, &parsed.objects[&1], None).unwrap();
    // Six corners, two of them repeats of (vertex 0, red) and (vertex 2, red): four vertices.
    assert_eq!(built.shape.indices.len(), 6);
    assert_eq!(built.shape.vertices.len(), 4);
}

#[test]
fn a_big_mesh_is_read_in_chunks_and_comments_fall_back_to_reading_tags() {
    let n = 12_000;
    let mut vertices = String::new();
    for i in 0..n {
        vertices.push_str(&format!(r#"<vertex x="{i}" y="{}" z="0.5"/>"#, i % 7));
    }
    let mut triangles = String::new();
    for i in 0..n - 2 {
        triangles.push_str(&format!(
            r#"<triangle v1="{i}" v2="{}" v3="{}"/>"#,
            i + 1,
            i + 2
        ));
    }
    let body = |v: &str, t: &str| {
        object(
            1,
            "",
            &format!("<mesh><vertices>{v}</vertices><triangles>{t}</triangles></mesh>"),
        )
    };
    let plain = from_model(&body(&vertices, &triangles), r#"<item objectid="1"/>"#).unwrap();
    assert_eq!(plain.triangle_count(), n - 2);
    assert_eq!(plain.bounds.max, [(n - 1) as f32, 6.0, 0.5]);
    // The same mesh with comments, one holding an end tag, reads the same.
    let v = format!("<!-- </vertices> -->{vertices}");
    let t = format!("{triangles}<!-- c -->");
    let commented = from_model(&body(&v, &t), r#"<item objectid="1"/>"#).unwrap();
    assert_eq!(commented.triangle_count(), plain.triangle_count());
    assert_eq!(commented.bounds.max, plain.bounds.max);
}
