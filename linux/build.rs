//! Generates and validates the UI string tables: the texts shared with Windows
//! (`../windows-kit/i18n`) plus the Linux-only ones (`i18n`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    generate_i18n();
}

fn load_dir(dir: &Path) -> BTreeMap<String, BTreeMap<String, String>> {
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut languages = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
    {
        let path = entry.expect("read i18n directory entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        let code = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_else(|| panic!("{}: language code must be UTF-8", path.display()));
        let input = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        let table: BTreeMap<String, String> = toml::from_str(&input).unwrap_or_else(|e| {
            panic!("{}: expected a flat table of strings: {e}", path.display())
        });
        languages.insert(code.to_owned(), table);
    }
    languages
}

fn generate_i18n() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    // The Flatpak source is the whole repository, so the shared texts are always next to this crate.
    let shared_dir = root.join("../windows-kit/i18n");
    let own_dir = root.join("i18n");
    let shared = load_dir(&shared_dir);
    let own = load_dir(&own_dir);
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
    validate(&shared_dir, &shared);
    validate(&own_dir, &own);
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
    let italian = &languages["it"];

    let lang_variants = variant_names(languages.keys(), '-', "language code");
    let key_variants = variant_names(italian.keys(), '_', "translation key");
    let mut out = String::from(
        "#[derive(Clone, Copy, Debug, Eq, PartialEq)]\n#[repr(u8)]\npub enum Lang {\n",
    );
    for variant in &lang_variants {
        writeln!(out, "    {variant},").unwrap();
    }
    out.push_str("}\n\nimpl Lang {\n    pub const ALL: &[Self] = &[\n");
    for variant in &lang_variants {
        writeln!(out, "        Self::{variant},").unwrap();
    }
    out.push_str("    ];\n\n    pub fn code(self) -> &'static str {\n        match self {\n");
    for (code, variant) in languages.keys().zip(&lang_variants) {
        writeln!(out, "            Self::{variant} => {code:?},").unwrap();
    }
    out.push_str(r#"        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|lang| lang.code().eq_ignore_ascii_case(code))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code, reason = "Texts shared with Windows that Linux does not show (installer, file types, casting)")]
#[allow(clippy::enum_variant_names, reason = "The names of the keys of a keyboard (KeyEsc, KeyLeft...) are texts too")]
pub enum Key {
"#);
    for variant in &key_variants {
        writeln!(out, "    {variant},").unwrap();
    }
    writeln!(
        out,
        "}}\n\nstatic TEXT: [[&str; {}]; {}] = [",
        italian.len(),
        languages.len()
    )
    .unwrap();
    for table in languages.values() {
        out.push_str("    [\n");
        for key in italian.keys() {
            writeln!(out, "        {:?},", table[key]).unwrap();
        }
        out.push_str("    ],\n");
    }
    out.push_str("];\n");
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("i18n.rs");
    fs::write(&path, out).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}

/// Checks every catalog of `dir` against its Italian one: the same keys, the same placeholders, no
/// encoding damage. Italian itself is checked for damage and well-formed placeholders.
fn validate(dir: &Path, catalogs: &BTreeMap<String, BTreeMap<String, String>>) {
    let italian_path = dir.join("it.toml");
    let italian = catalogs
        .get("it")
        .unwrap_or_else(|| panic!("missing {}", italian_path.display()));
    let reference: BTreeMap<_, _> = italian
        .iter()
        .map(|(key, value)| (key, placeholders(&italian_path, key, value)))
        .collect();
    for (code, table) in catalogs {
        let path = dir.join(format!("{code}.toml"));
        let missing: Vec<_> = italian
            .keys()
            .filter(|key| !table.contains_key(*key))
            .collect();
        let extra: Vec<_> = table
            .keys()
            .filter(|key| !italian.contains_key(*key))
            .collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "{}: keys differ from it.toml (missing: {missing:?}; extra: {extra:?})",
            path.display()
        );
        for (key, value) in table {
            let actual = placeholders(&path, key, value);
            assert!(
                !value.contains('\u{FFFD}'),
                "{}: key {key:?} contains U+FFFD (encoding damage)",
                path.display()
            );
            let question_marks = |text: &str| text.matches('?').count();
            assert!(
                question_marks(value) <= question_marks(&italian[key]),
                "{}: key {key:?} has more '?' than it.toml (non-ASCII characters lost in encoding?)",
                path.display()
            );
            let expected = &reference[key];
            assert!(
                &actual == expected,
                "{}: key {key:?} has placeholders {actual:?}; expected {expected:?} from it.toml",
                path.display()
            );
        }
    }
}

fn placeholders<'a>(path: &Path, key: &str, mut text: &'a str) -> BTreeSet<&'a str> {
    let mut names = BTreeSet::new();
    while let Some((literal, rest)) = text.split_once('{') {
        let (name, tail) = rest.split_once('}').unwrap_or_else(|| {
            panic!(
                "{}: key {key:?} has an unclosed placeholder",
                path.display()
            )
        });
        assert!(
            !literal.contains('}')
                && valid_parts(name, '_')
                && name.starts_with(|c: char| c.is_ascii_lowercase()),
            "{}: key {key:?} has an invalid placeholder near {name:?}",
            path.display()
        );
        names.insert(name);
        text = tail;
    }
    assert!(
        !text.contains('}'),
        "{}: key {key:?} has an unmatched closing brace",
        path.display()
    );
    names
}

fn valid_parts(name: &str, separator: char) -> bool {
    name.split(separator)
        .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric()))
}

fn variant_names<'a>(
    names: impl Iterator<Item = &'a String>,
    separator: char,
    kind: &str,
) -> Vec<String> {
    let mut variants = BTreeSet::new();
    names
        .map(|name| {
            assert!(
                valid_parts(name, separator)
                    && name.starts_with(|c: char| c.is_ascii_alphabetic())
                    && (separator != '_' || !name.bytes().any(|c| c.is_ascii_uppercase())),
                "invalid {kind} {name:?}"
            );
            let variant: String = name
                .split(separator)
                .map(|part| {
                    let mut word = part.to_ascii_lowercase();
                    word[..1].make_ascii_uppercase();
                    word
                })
                .collect();
            assert!(
                variant != "Self" && variants.insert(variant.clone()),
                "{kind} {name:?} maps to a reserved or duplicate Rust variant {variant}"
            );
            variant
        })
        .collect()
}
