// Copies libmpv-2.dll from the vendor folder next to the built exe (target/<profile>/).
use std::{env, fs, path::PathBuf};
fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = manifest.join("../../vendor/libmpv/libmpv-2.dll");
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    // OUT_DIR = target/<profile>/build/<pkg>-<hash>/out
    let profile_dir = out.ancestors().find(|p| p.file_name().map_or(false, |n| n == "build")).unwrap().parent().unwrap().to_path_buf();
    let dst = profile_dir.join("libmpv-2.dll");
    let same = fs::metadata(&dst).map(|m| m.len()).ok() == fs::metadata(&src).map(|m| m.len()).ok();
    if !same {
        fs::copy(&src, &dst).expect("copy libmpv-2.dll");
    }
}
