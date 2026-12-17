//! Generates the UI string tables, embeds Windows resources, and stages libmpv and its licences.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=lanterna.rc");
    println!("cargo:rerun-if-changed=lanterna.manifest");
    println!("cargo:rerun-if-changed=assets/lanterna.ico");
    generate_i18n();
    let rc = write_version_rc();
    embed_resource::compile(rc, embed_resource::NONE).manifest_required().unwrap();
    copy_libmpv();
    copy_licences();
}

fn generate_i18n() {
    let dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR")).join("i18n");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut languages = BTreeMap::new();
    for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display())) {
        let path = entry.expect("read i18n directory entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        let code = path.file_stem().and_then(|stem| stem.to_str())
            .unwrap_or_else(|| panic!("{}: language code must be UTF-8", path.display()));
        let input = fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        let table: BTreeMap<String, String> = toml::from_str(&input)
            .unwrap_or_else(|e| panic!("{}: expected a flat table of strings: {e}", path.display()));
        languages.insert(code.to_owned(), table);
    }
    let italian = languages.get("it").unwrap_or_else(|| panic!("missing {}", dir.join("it.toml").display()));
    let italian_path = dir.join("it.toml");
    let reference: BTreeMap<_, _> = italian.iter()
        .map(|(key, value)| (key, placeholders(&italian_path, key, value)))
        .collect();

    for (code, table) in &languages {
        if code == "it" {
            continue;
        }
        let path = dir.join(format!("{code}.toml"));
        let missing: Vec<_> = italian.keys().filter(|key| !table.contains_key(*key)).collect();
        let extra: Vec<_> = table.keys().filter(|key| !italian.contains_key(*key)).collect();
        assert!(missing.is_empty() && extra.is_empty(),
            "{}: keys differ from it.toml (missing: {missing:?}; extra: {extra:?})", path.display());
        for (key, value) in table {
            let actual = placeholders(&path, key, value);
            assert!(!value.contains('\u{FFFD}'),
                "{}: key {key:?} contains U+FFFD (encoding damage)", path.display());
            let question_marks = |text: &str| text.matches('?').count();
            assert!(question_marks(value) <= question_marks(&italian[key]),
                "{}: key {key:?} has more '?' than it.toml (non-ASCII characters lost in encoding?)", path.display());
            let expected = &reference[key];
            assert!(&actual == expected,
                "{}: key {key:?} has placeholders {actual:?}; expected {expected:?} from it.toml", path.display());
        }
    }

    let lang_variants = variant_names(languages.keys(), '-', "language code");
    let key_variants = variant_names(italian.keys(), '_', "translation key");
    let mut out = String::from("#[derive(Clone, Copy, Debug, Eq, PartialEq)]\n#[repr(u8)]\npub enum Lang {\n");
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

    #[allow(dead_code, reason = "Language selection is introduced in step 5")]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|lang| lang.code().eq_ignore_ascii_case(code))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
"#);
    for variant in &key_variants {
        writeln!(out, "    {variant},").unwrap();
    }
    writeln!(out, "}}\n\nstatic TEXT: [[&str; {}]; {}] = [", italian.len(), languages.len()).unwrap();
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

fn placeholders<'a>(path: &Path, key: &str, mut text: &'a str) -> BTreeSet<&'a str> {
    let mut names = BTreeSet::new();
    while let Some((literal, rest)) = text.split_once('{') {
        let (name, tail) = rest.split_once('}')
            .unwrap_or_else(|| panic!("{}: key {key:?} has an unclosed placeholder", path.display()));
        assert!(!literal.contains('}') && valid_parts(name, '_') && name.starts_with(|c: char| c.is_ascii_lowercase()),
            "{}: key {key:?} has an invalid placeholder near {name:?}", path.display());
        names.insert(name);
        text = tail;
    }
    assert!(!text.contains('}'), "{}: key {key:?} has an unmatched closing brace", path.display());
    names
}

fn valid_parts(name: &str, separator: char) -> bool {
    name.split(separator).all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric()))
}

fn variant_names<'a>(names: impl Iterator<Item = &'a String>, separator: char, kind: &str) -> Vec<String> {
    let mut variants = BTreeSet::new();
    names.map(|name| {
        assert!(valid_parts(name, separator) && name.starts_with(|c: char| c.is_ascii_alphabetic())
            && (separator != '_' || !name.bytes().any(|c| c.is_ascii_uppercase())), "invalid {kind} {name:?}");
        let variant: String = name.split(separator).map(|part| {
            let mut word = part.to_ascii_lowercase();
            word[..1].make_ascii_uppercase();
            word
        }).collect();
        assert!(variant != "Self" && variants.insert(variant.clone()),
            "{kind} {name:?} maps to a reserved or duplicate Rust variant {variant}");
        variant
    }).collect()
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

/// Copies `vendor/libmpv/licenses/` and `installer/THIRD-PARTY-NOTICES.txt` next to the executable, the
/// layout the installer produces, so the About panel finds them in development builds too.
fn copy_licences() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let licences = manifest.join("../vendor/libmpv/licenses");
    let notices = manifest.join("../installer/THIRD-PARTY-NOTICES.txt");
    println!("cargo:rerun-if-changed={}", licences.display());
    println!("cargo:rerun-if-changed={}", notices.display());
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let Some(profile_dir) = out.ancestors().find(|p| p.file_name().is_some_and(|n| n == "build")).and_then(|p| p.parent()) else {
        return;
    };
    if licences.is_dir() && let Err(e) = copy_dir(&licences, &profile_dir.join("licenses")) {
        println!("cargo:warning=cannot copy the licences to {}: {e}", profile_dir.display());
    }
    if notices.is_file() && let Err(e) = fs::copy(&notices, profile_dir.join("THIRD-PARTY-NOTICES.txt")) {
        println!("cargo:warning=cannot copy THIRD-PARTY-NOTICES.txt to {}: {e}", profile_dir.display());
    }
}

fn copy_dir(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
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
