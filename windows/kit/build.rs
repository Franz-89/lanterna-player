//! Generates and validates the UI string tables, and generates the theme constants shared by the three apps.

#[path = "../../shared/build/i18n_catalog.rs"]
mod i18n_catalog;
#[path = "../../shared/build/icons.rs"]
#[allow(
    dead_code,
    reason = "Windows combines the shared and Windows icon sets before rendering"
)]
mod icons;
#[path = "../../shared/build/theme_values.rs"]
mod theme_values;

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../shared/build/i18n_catalog.rs");
    println!("cargo:rerun-if-changed=../../shared/build/icons.rs");
    println!("cargo:rerun-if-changed=../../shared/build/theme_values.rs");
    generate_i18n();
    generate_theme();
    generate_icons();
}

fn generate_theme() {
    let path = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../../shared/theme/theme.toml");
    let out = theme_values::generate(&path, &theme_values::SECTIONS);
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("theme.rs");
    fs::write(&path, out).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}

fn generate_icons() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let icons_dir = manifest.join("../../shared/icons/material");
    println!("cargo:rerun-if-changed={}", icons_dir.display());
    let symbols = icons::load_svg_icons(&icons_dir).unwrap_or_else(|e| panic!("icons: {e}"));
    let out = icons::render_rust(&symbols);
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("icons.rs");
    fs::write(&path, out).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}

fn generate_i18n() {
    let dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../../shared/i18n");
    let languages = i18n_catalog::load_dir(&dir);
    i18n_catalog::validate(&dir, &languages);
    let mut out = i18n_catalog::generate(
        &languages,
        "    #[allow(dead_code, reason = \"Language selection is introduced in step 5\")]\n",
        "",
    );
    // The catalog id of every key, in the order of `Key`, for the texts a core table names by id.
    let ids: Vec<String> = languages["it"].keys().map(|id| format!("{id:?}")).collect();
    out.push_str(&format!(
        "\nstatic KEY_IDS: [&str; {}] = [{}];\n",
        ids.len(),
        ids.join(", ")
    ));
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("i18n.rs");
    fs::write(&path, out).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}
