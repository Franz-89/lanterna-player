//! `EXT_texture_webp`: the texture names a WebP image, the plain `source` is the fallback.

use serde_json::json;

use super::super::super::scene::TextureSource;
use super::super::super::texture::decode_texture;
use super::{Doc, TRI, base64, parse};

const WEBP: &[u8] = include_bytes!("../../../../tests/fixtures/model3d/lossless-alpha.webp");

fn uri(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64(bytes))
}

fn scene_with(images: serde_json::Value, textures: serde_json::Value) -> Vec<u8> {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    d.gltf(json!({
        "extensionsUsed": ["EXT_texture_webp"],
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}, "material": 0}]}],
        "nodes": [{"mesh": 0}],
        "images": images,
        "textures": textures,
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
    }))
}

#[test]
fn the_webp_image_wins_over_the_fallback_and_decodes() {
    let bytes = scene_with(
        json!([{"uri": uri("image/png", b"fallback")}, {"uri": uri("image/webp", WEBP)}]),
        json!([{"source": 0, "extensions": {"EXT_texture_webp": {"source": 1}}}]),
    );
    let scene = parse(&bytes).unwrap();
    assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
    assert!(matches!(
        &scene.textures[0].source,
        TextureSource::Embedded { bytes, .. } if bytes[..] == *WEBP
    ));
    let decoded = decode_texture(&scene.textures[0].source).unwrap();
    assert_eq!((decoded.width, decoded.height), (16, 16));
    assert_eq!(decoded.rgba[..4], [220, 30, 30, 255]);
}

#[test]
fn a_texture_may_have_only_the_extension_image() {
    let bytes = scene_with(
        json!([{"uri": uri("image/webp", WEBP)}]),
        json!([{"extensions": {"EXT_texture_webp": {"source": 0}}}]),
    );
    let scene = parse(&bytes).unwrap();
    assert_eq!(scene.textures.len(), 1);
    assert!(decode_texture(&scene.textures[0].source).is_ok());
}

#[test]
fn an_unreadable_extension_image_falls_back_to_the_plain_one() {
    let bytes = scene_with(
        json!([{"uri": uri("image/png", b"plain")}, {"uri": "missing.webp"}]),
        json!([{"source": 0, "extensions": {"EXT_texture_webp": {"source": 1}}}]),
    );
    let dir = tempfile::tempdir().unwrap();
    let scene = super::super::super::load_bytes(
        &bytes,
        super::super::super::ModelFormat::Gltf,
        Some(dir.path()),
    )
    .unwrap();
    assert!(matches!(
        &scene.textures[0].source,
        TextureSource::Embedded { bytes, .. } if bytes[..] == *b"plain"
    ));
}

#[test]
fn an_extension_image_that_does_not_exist_loses_the_texture_without_failing_the_load() {
    let bytes = scene_with(
        json!([{"uri": uri("image/png", b"plain")}]),
        json!([{"extensions": {"EXT_texture_webp": {"source": 7}}}]),
    );
    let scene = parse(&bytes).unwrap();
    assert!(scene.textures.is_empty());
    assert!(scene.materials[0].base_color_texture.is_none());
}
