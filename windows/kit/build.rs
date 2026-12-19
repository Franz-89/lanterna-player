//! Generates and validates the UI string tables.

#[path = "../../shared/build/i18n_catalog.rs"]
mod i18n_catalog;

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../shared/build/i18n_catalog.rs");
    generate_i18n();
}

fn generate_i18n() {
    let dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR")).join("../../shared/i18n");
    let languages = i18n_catalog::load_dir(&dir);
    i18n_catalog::validate(&dir, &languages, false);
    let out = i18n_catalog::generate(
        &languages,
        "    #[allow(dead_code, reason = \"Language selection is introduced in step 5\")]\n",
        "",
    );
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("i18n.rs");
    fs::write(&path, out).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}
