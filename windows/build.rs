//! Embeds the application manifest and icon, and copies libmpv next to the built executable.

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=lanterna.rc");
    println!("cargo:rerun-if-changed=lanterna.manifest");
    println!("cargo:rerun-if-changed=assets/lanterna.ico");
    embed_resource::compile("lanterna.rc", embed_resource::NONE).manifest_required().unwrap();
    copy_libmpv();
}

/// Copies `vendor/libmpv/libmpv-2.dll` into `target/<profile>/` (and `deps/` so `cargo test` finds it too).
fn copy_libmpv() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let src = manifest.join("../vendor/libmpv/libmpv-2.dll");
    println!("cargo:rerun-if-changed={}", src.display());
    if !src.is_file() {
        println!("cargo:warning=libmpv-2.dll not found at {}; the player will not start", src.display());
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    // OUT_DIR = target/<profile>/build/<package>-<hash>/out
    let Some(profile_dir) = out.ancestors().find(|p| p.file_name().is_some_and(|n| n == "build")).and_then(|p| p.parent()) else {
        println!("cargo:warning=cannot locate the target directory from {}", out.display());
        return;
    };
    let dst = profile_dir.join("libmpv-2.dll");
    let up_to_date = match (fs::metadata(&dst), fs::metadata(&src)) {
        (Ok(a), Ok(b)) => a.len() == b.len() && a.modified().ok() >= b.modified().ok(),
        _ => false,
    };
    if !up_to_date && let Err(e) = fs::copy(&src, &dst) {
        println!("cargo:warning=cannot copy libmpv-2.dll to {}: {e}", dst.display());
    }
}
