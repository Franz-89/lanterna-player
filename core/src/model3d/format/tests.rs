use std::path::Path;

use super::*;
use crate::model3d::testing::{binary_stl, cube};

#[test]
fn extensions_are_lowercase_and_match_the_formats() {
    assert_eq!(
        EXTENSIONS,
        [
            "obj", "stl", "ply", "gltf", "glb", "fbx", "3mf", "blend", "usd", "usda", "usdc",
            "usdz"
        ]
    );
    for ext in EXTENSIONS {
        assert!(
            format_of_path(Path::new(&format!("a.{ext}"))).is_some(),
            "{ext}"
        );
    }
}

#[test]
fn extension_is_case_insensitive() {
    assert_eq!(
        format_of_path(Path::new("Model.OBJ")),
        Some(ModelFormat::Obj)
    );
    assert_eq!(
        format_of_path(Path::new("dir/x.StL")),
        Some(ModelFormat::Stl)
    );
    assert_eq!(format_of_path(Path::new("x.GLB")), Some(ModelFormat::Glb));
    assert_eq!(format_of_path(Path::new("x.png")), None);
    assert_eq!(format_of_path(Path::new("noext")), None);
}

#[test]
fn sniff_finds_binary_markers_before_the_extension() {
    assert_eq!(
        sniff(b"glTF\x02\0\0\0", Some(ModelFormat::Gltf)),
        Some(ModelFormat::Glb)
    );
    assert_eq!(
        sniff(b"ply\nformat ascii 1.0\n", None),
        Some(ModelFormat::Ply)
    );
    assert_eq!(
        sniff(b"ply\r\nformat ascii 1.0\r\n", Some(ModelFormat::Obj)),
        Some(ModelFormat::Ply)
    );
    assert_eq!(sniff(b"  \n{\"asset\":{}}", None), Some(ModelFormat::Gltf));
    assert_eq!(
        sniff(b"\xEF\xBB\xBF{\"asset\":{}}", Some(ModelFormat::Glb)),
        Some(ModelFormat::Gltf)
    );
}

#[test]
fn sniff_finds_fbx_by_its_header_and_3mf_by_its_package() {
    assert_eq!(
        sniff(b"Kaydara FBX Binary  \0\x1a\0", Some(ModelFormat::Obj)),
        Some(ModelFormat::Fbx)
    );
    assert_eq!(
        sniff(b"\n; FBX 7.4.0 project file\n", None),
        Some(ModelFormat::Fbx)
    );
    assert_eq!(sniff(b"; just a comment\n", None), None);
    assert_eq!(sniff(b"PK\x03\x04 not a package", None), None);
    assert_eq!(
        format_of_path(Path::new("a.3MF")),
        Some(ModelFormat::ThreeMf)
    );
    assert_eq!(format_of_path(Path::new("a.fbx")), Some(ModelFormat::Fbx));
}

#[test]
fn sniff_finds_usd_layers_and_usdz_packages_by_content() {
    assert_eq!(
        sniff(b"PXR-USDC\x00\x08\0\0", Some(ModelFormat::Obj)),
        Some(ModelFormat::Usd)
    );
    assert_eq!(sniff(b"#usda 1.0\n(\n)\n", None), Some(ModelFormat::Usd));
    assert_eq!(
        sniff(b"\xEF\xBB\xBF  #usda 1.0\n", Some(ModelFormat::Stl)),
        Some(ModelFormat::Usd)
    );
    assert_eq!(sniff(b"PK\x03\x04 not a package", None), None);
    for (name, format) in [
        ("a.usd", ModelFormat::Usd),
        ("a.USDA", ModelFormat::Usd),
        ("a.usdc", ModelFormat::Usd),
        ("a.usdz", ModelFormat::Usdz),
    ] {
        assert_eq!(format_of_path(Path::new(name)), Some(format), "{name}");
    }
}

#[test]
fn sniff_finds_a_blend_file_by_its_header_and_its_extension_names_it() {
    assert_eq!(
        sniff(b"BLENDER-v280REND", Some(ModelFormat::Obj)),
        Some(ModelFormat::Blend)
    );
    assert_eq!(sniff(b"BLENDER17-01v0500", None), Some(ModelFormat::Blend));
    assert_eq!(
        format_of_path(Path::new("scene.BLEND")),
        Some(ModelFormat::Blend)
    );
    // A compressed file has no header to look at: the extension decides.
    assert_eq!(
        sniff(&[0x1f, 0x8b, 8, 0], Some(ModelFormat::Blend)),
        Some(ModelFormat::Blend)
    );
}

#[test]
fn sniff_uses_the_extension_for_text_formats() {
    assert_eq!(
        sniff(b"v 0 0 0\n", Some(ModelFormat::Obj)),
        Some(ModelFormat::Obj)
    );
    assert_eq!(
        sniff(b"solid x\n", Some(ModelFormat::Stl)),
        Some(ModelFormat::Stl)
    );
    assert_eq!(sniff(b"v 0 0 0\n", None), None);
}

#[test]
fn sniff_without_extension_knows_stl() {
    assert_eq!(sniff(b"solid cube\nfacet", None), Some(ModelFormat::Stl));
    assert_eq!(
        sniff(&binary_stl(b"solid", &cube()), None),
        Some(ModelFormat::Stl)
    );
    assert_eq!(
        sniff(&binary_stl(b"binary", &cube()), None),
        Some(ModelFormat::Stl)
    );
}
