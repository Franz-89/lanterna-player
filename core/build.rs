//! Generates the sizes of the controls over the video from the values shared by the three apps
//! (`../shared/theme/theme.toml`), for `controls::sizes`.

use std::path::PathBuf;
use std::{env, fs};

#[path = "../shared/build/theme_values.rs"]
mod theme_values;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../shared/build/theme_values.rs");
    let theme = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../shared/theme/theme.toml");
    let sizes = theme_values::generate(&theme, &["sizes"]);
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("sizes.rs");
    fs::write(&out, sizes).unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));
}
