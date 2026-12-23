//! `KHR_texture_basisu`: the texture names a KTX2 image; a plain `source` or another extension
//! image is only the fallback.

use serde_json::json;

use super::super::super::scene::TextureSource;
use super::super::super::texture::decode_texture;
use super::{Doc, TRI, base64, parse};

const KTX2: &[u8] = include_bytes!("../../../../tests/fixtures/model3d/etc1s-128.ktx2");
const WEBP: &[u8] = include_bytes!("../../../../tests/fixtures/model3d/lossless-alpha.webp");

fn uri(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64(bytes))
}

fn scene_with(images: serde_json::Value, texture: serde_json::Value) -> Vec<u8> {
    let mut d = Doc::default();
    let p = d.floats(&TRI, "VEC3");
    d.gltf(json!({
        "extensionsUsed": ["KHR_texture_basisu"],
        "extensionsRequired": ["KHR_texture_basisu"],
        "meshes": [{"primitives": [{"attributes": {"POSITION": p}, "material": 0}]}],
        "nodes": [{"mesh": 0}],
        "images": images,
        "textures": [texture],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
    }))
}

#[test]
fn a_texture_with_only_a_ktx2_image_loads_and_decodes() {
    let bytes = scene_with(
        json!([{"uri": uri("image/ktx2", KTX2), "mimeType": "image/ktx2"}]),
        json!({"extensions": {"KHR_texture_basisu": {"source": 0}}}),
    );
    let scene = parse(&bytes).unwrap();
    assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
    let decoded = decode_texture(&scene.textures[0].source).unwrap();
    assert_eq!((decoded.width, decoded.height), (128, 128));
}

#[test]
fn the_ktx2_image_wins_over_webp_and_the_plain_source() {
    let bytes = scene_with(
        json!([
            {"uri": uri("image/png", b"plain")},
            {"uri": uri("image/webp", WEBP)},
            {"uri": uri("image/ktx2", KTX2)},
        ]),
        json!({"source": 0, "extensions": {
            "EXT_texture_webp": {"source": 1},
            "KHR_texture_basisu": {"source": 2},
        }}),
    );
    let scene = parse(&bytes).unwrap();
    assert!(matches!(
        &scene.textures[0].source,
        TextureSource::Embedded { bytes, .. } if bytes[..] == *KTX2
    ));
}
