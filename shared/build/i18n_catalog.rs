//! Build-script helpers for the translation catalogs (`shared/i18n/*.toml` and the per-app ones): loading,
//! validation and the generation of the Rust `Lang`/`Key` tables. Included by the build scripts of the
//! Windows kit and of the Linux app with `#[path]`, so the rules exist once. Panics with the name of the
//! file at fault, which is how a build script reports an error.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

/// Language code to (key to text).
pub type Catalog = BTreeMap<String, BTreeMap<String, String>>;

/// Loads every `<code>.toml` of `dir` as a flat table of strings and tells Cargo to watch it.
pub fn load_dir(dir: &Path) -> Catalog {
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

/// Checks every catalog of `dir` against its Italian one: the same keys, the same placeholders, no
/// encoding damage. Italian itself always gets its placeholders checked; its encoding damage is checked
/// only when `check_italian_damage` is set (the Linux build does, the Windows kit does not).
pub fn validate(dir: &Path, catalogs: &Catalog, check_italian_damage: bool) {
    let italian_path = dir.join("it.toml");
    let italian = catalogs
        .get("it")
        .unwrap_or_else(|| panic!("missing {}", italian_path.display()));
    let reference: BTreeMap<_, _> = italian
        .iter()
        .map(|(key, value)| (key, placeholders(&italian_path, key, value)))
        .collect();
    for (code, table) in catalogs {
        if code == "it" && !check_italian_damage {
            continue;
        }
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

/// The placeholder names of `text` (`{name}`), panicking on a malformed one.
pub fn placeholders<'a>(path: &Path, key: &str, mut text: &'a str) -> BTreeSet<&'a str> {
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

/// The Rust source of `Lang`, `Key` and the `TEXT` table for the merged `languages` (Italian is the
/// reference for the keys). `from_code_attrs` and `key_attrs` are attribute lines, each ending with a
/// newline, put before `Lang::from_code` and before `enum Key`.
pub fn generate(languages: &Catalog, from_code_attrs: &str, key_attrs: &str) -> String {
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
    out.push_str("        }\n    }\n\n");
    out.push_str(from_code_attrs);
    out.push_str(
        "    pub fn from_code(code: &str) -> Option<Self> {\n        Self::ALL.iter().copied().find(|lang| lang.code().eq_ignore_ascii_case(code))\n    }\n}\n\n#[derive(Clone, Copy, Debug, Eq, PartialEq)]\n",
    );
    out.push_str(key_attrs);
    out.push_str("pub enum Key {\n");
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
    out
}
