//! `KHR_texture_basisu`: the texture names a KTX2 image; a plain `source` or another extension
//! image is only the fallback.

use serde_json::json;

use super::super::super::texture::decode_texture;
use super::{Doc, TRI, base64, embedded, parse};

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
    let images = embedded(&scene.textures[0].source);
    assert_eq!(images, [KTX2.to_vec(), WEBP.to_vec(), b"plain".to_vec()]);
}

fn tiny_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[1, 2, 3, 4, 5, 6])
        .unwrap();
    out
}

#[test]
fn an_extension_image_that_cannot_be_decoded_leaves_the_plain_one() {
    // A KTX2 cut after its header, and a WebP that is not one: the PNG next to them is used.
    let broken_ktx2 = KTX2[..100].to_vec();
    for (mime, bytes, extension) in [
        ("image/ktx2", broken_ktx2, "KHR_texture_basisu"),
        (
            "image/webp",
            b"RIFF\x20\0\0\0WEBPVP8 ".to_vec(),
            "EXT_texture_webp",
        ),
    ] {
        let scene = parse(&scene_with(
            json!([{"uri": uri("image/png", &tiny_png())}, {"uri": uri(mime, &bytes)}]),
            json!({"source": 0, "extensions": {extension: {"source": 1}}}),
        ))
        .unwrap();
        assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
        let decoded = crate::model3d::decode_scene_texture(&scene.textures[0]).unwrap();
        assert_eq!(decoded.rgba, [1, 2, 3, 255, 4, 5, 6, 255], "{extension}");
        assert_eq!(crate::model3d::decode_all(&scene.textures).len(), 1);
    }
}
