//! Generates the interface values shared by the three apps (`../shared/theme/theme.toml`) for the `theme` module.

use std::path::PathBuf;
use std::{env, fs};

#[path = "../shared/build/theme_values.rs"]
mod theme_values;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../shared/build/theme_values.rs");
    let theme = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../shared/theme/theme.toml");
    let values = theme_values::generate(&theme);
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("theme.rs");
    fs::write(&out, values).unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));
}
