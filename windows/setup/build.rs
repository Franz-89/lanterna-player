use std::io::Write;
use std::path::PathBuf;
use std::{env, fs};

use lzma_rust2::{XzOptions, XzWriter};
use serde_json::json;
use sha2::{Digest, Sha256};

// Dependency-free source shared with the player and Setup.
#[path = "../kit/src/platform/hex.rs"]
mod hex;
#[path = "payload_format.rs"]
mod payload_format;

fn main() {
    println!("cargo:rerun-if-env-changed=LANTERNA_PAYLOAD");
    println!("cargo:rerun-if-changed=setup.manifest");
    println!("cargo:rerun-if-changed=../assets/lanterna.ico");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let fixture = out.join("fixture.payload");
    fs::write(&fixture, fixture_payload()).expect("write fixture payload");

    let payload = if let Some(path) = env::var_os("LANTERNA_PAYLOAD") {
        let path = PathBuf::from(path);
        // Cargo runs build scripts in the crate, while pack and cargo are run at the workspace root.
        let path = if path.is_absolute() {
            path
        } else {
            PathBuf::from("../..").join(path)
        };
        println!("cargo:rerun-if-changed={}", path.display());
        path.canonicalize().expect("resolve LANTERNA_PAYLOAD")
    } else {
        println!("cargo:rustc-cfg=lanterna_fixture");
        fixture
    };
    println!("cargo:rustc-check-cfg=cfg(lanterna_fixture)");
    println!(
        "cargo:rustc-env=LANTERNA_EMBEDDED_PAYLOAD={}",
        payload.display()
    );

    let root = env::current_dir().expect("crate directory");
    let manifest = root.join("setup.manifest");
    let icon = root.join("../assets/lanterna.ico");
    let resource = format!(
        "1 24 \"{}\"\n1 ICON \"{}\"\n",
        manifest.display().to_string().replace('\\', "/"),
        icon.display().to_string().replace('\\', "/")
    );
    let rc = out.join("setup.rc");
    fs::write(&rc, resource).expect("write installer resources");
    embed_resource::compile_for(
        rc,
        ["lanterna-setup", "lanterna-uninstall"],
        embed_resource::NONE,
    )
    .manifest_required()
    .expect("embed installer resources");
}

fn fixture_payload() -> Vec<u8> {
    let files: [(&str, &[u8]); 6] = [
        ("lanterna.exe", b"fixture player"),
        ("bin/lanterna.exe", b"fixture command line"),
        ("lanterna-uninstall.exe", b"fixture uninstaller"),
        ("libmpv-2.dll", b"fixture library"),
        ("licenses/nested/example.txt", b"fixture license"),
        ("THIRD-PARTY-NOTICES.txt", b"fixture notices"),
    ];
    let entries: Vec<_> = files
        .iter()
        .map(|(path, bytes)| json!({
            "path": path, "size": bytes.len(), "sha256": hex::encode_hex(&Sha256::digest(bytes)),
        }))
        .collect();
    let manifest = json!({"version": "0.0.0", "files": entries}).to_string();
    let mut payload = Vec::new();
    payload_format::write_payload_header(&mut payload, manifest.as_bytes()).unwrap();
    let mut encoder = XzWriter::new(&mut payload, XzOptions::with_preset(0)).unwrap();
    for (_, data) in files {
        encoder.write_all(data).unwrap();
    }
    encoder.finish().unwrap();
    payload
}
