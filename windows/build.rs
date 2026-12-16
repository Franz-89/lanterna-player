//! Embeds the application manifest and icon, and copies libmpv next to the built executable.

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=lanterna.rc");
    println!("cargo:rerun-if-changed=lanterna.manifest");
    println!("cargo:rerun-if-changed=assets/lanterna.ico");
    let rc = write_version_rc();
    embed_resource::compile(rc, embed_resource::NONE).manifest_required().unwrap();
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

/// Writes the resource script compiled into the exe: the static `lanterna.rc` (manifest, icon) plus a
/// VERSIONINFO built from the package version, so Explorer shows the same version the installer uses.
fn write_version_rc() -> PathBuf {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let mut nums = version.split(['.', '-', '+']).map(|p| p.parse::<u32>().unwrap_or(0));
    let (a, b, c) = (nums.next().unwrap_or(0), nums.next().unwrap_or(0), nums.next().unwrap_or(0));
    let base = fs::read_to_string(manifest.join("lanterna.rc")).expect("lanterna.rc");
    let dir = manifest.to_string_lossy().replace('\\', "/");
    let base = base.replace("\"lanterna.manifest\"", &format!("\"{dir}/lanterna.manifest\""));
    let base = base.replace("\"assets/lanterna.ico\"", &format!("\"{dir}/assets/lanterna.ico\""));
    let text = format!(
        r#"{base}
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEOS 0x4
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Lanterna"
      VALUE "FileDescription", "Lanterna video player"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "lanterna"
      VALUE "OriginalFilename", "lanterna.exe"
      VALUE "ProductName", "Lanterna"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("lanterna_generated.rc");
    fs::write(&out, text).expect("write generated rc");
    out
}
