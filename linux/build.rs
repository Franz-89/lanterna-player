//! Generates and validates the UI string tables: the texts shared with Windows
//! (`../shared/i18n`) plus the Linux-only ones (`i18n`), and the theme constants shared by the three apps
//! (`../shared/theme/theme.toml`).

#[path = "../shared/build/i18n_catalog.rs"]
mod i18n_catalog;
#[path = "../shared/build/icons.rs"]
#[allow(
    dead_code,
    reason = "The generator also loads and renders parts Linux does not call separately"
)]
mod icons;
#[path = "../shared/build/theme_values.rs"]
mod theme_values;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../shared/build/i18n_catalog.rs");
    println!("cargo:rerun-if-changed=../shared/build/icons.rs");
    println!("cargo:rerun-if-changed=../shared/build/theme_values.rs");
    generate_i18n();
    generate_theme();
    generate_icons();
}

/// The Material Symbols Rounded icons of `shared/icons/material`, as path tables the app draws with
/// Cairo.
fn generate_icons() {
    // The Flatpak source is the whole repository, so the shared icons are always next to this crate.
    let dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../shared/icons/material");
    println!("cargo:rerun-if-changed={}", dir.display());
    let icons = icons::load_svg_icons(&dir).unwrap_or_else(|e| panic!("icons: {e}"));
    let out = icons::render_rust(&icons);
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("icons.rs");
    fs::write(&path, out).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}

fn generate_theme() {
    // The Flatpak source is the whole repository, so the shared values are always next to this crate.
    let path = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../shared/theme/theme.toml");
    let out = theme_values::generate(&path, &theme_values::SECTIONS);
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("theme.rs");
    fs::write(&path, out).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}

fn generate_i18n() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    // The Flatpak source is the whole repository, so the shared texts are always next to this crate.
    let shared_dir = root.join("../shared/i18n");
    let own_dir = root.join("i18n");
    let shared = i18n_catalog::load_dir(&shared_dir);
    let own = i18n_catalog::load_dir(&own_dir);
    assert!(
        shared.keys().eq(own.keys()),
        "{} and {} must have the same languages ({:?} vs {:?})",
        shared_dir.display(),
        own_dir.display(),
        shared.keys().collect::<Vec<_>>(),
        own.keys().collect::<Vec<_>>()
    );
    // Each directory is checked against its own Italian file, so an error names the file that
    // holds the problem.
    i18n_catalog::validate(&shared_dir, &shared);
    i18n_catalog::validate(&own_dir, &own);
    let mut languages = BTreeMap::new();
    for (code, mut table) in shared {
        for (key, value) in &own[&code] {
            assert!(
                table.insert(key.clone(), value.clone()).is_none(),
                "{}: key {key:?} already exists in the shared texts of {}",
                own_dir.join(format!("{code}.toml")).display(),
                shared_dir.display()
            );
        }
        languages.insert(code, table);
    }
    let mut out = i18n_catalog::generate(
        &languages,
        "",
        "#[allow(dead_code, reason = \"Texts shared with Windows that Linux does not show (installer, file types, casting)\")]\n#[allow(clippy::enum_variant_names, reason = \"The names of the keys of a keyboard (KeyEsc, KeyLeft...) are texts too\")]\n",
    );
    // The names of the keys in the order of `Key` and of the rows of `TEXT`, so that a text can be found
    // by the name a core table gives it.
    let names: String = languages["it"]
        .keys()
        .map(|key| format!("    {key:?},\n"))
        .collect();
    out.push_str(&format!(
        "\nstatic KEY_NAMES: [&str; {}] = [\n{names}];\n",
        languages["it"].len()
    ));
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("i18n.rs");
    fs::write(&path, out).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}
