//! Rules about the module as a whole.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The modules of the features built on this one.
const FEATURES: [&str; 6] = [
    "subtitles",
    "transcript",
    "engine",
    "menu",
    "panels",
    "settings",
];

/// Every source file under `dir` that is not a test.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" {
                sources(&path, found);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && name != "fake.rs" {
            found.push(path);
        }
    }
}

/// The code without its line comments.
fn code(text: &str) -> String {
    text.lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn first_name(text: &str) -> &str {
    let text = text.trim_start();
    &text[..text.find(|c| !is_name(c)).unwrap_or(text.len())]
}

/// The first segment of every path in a group that follows `{`.
fn group_names(group: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let (mut depth, mut from) = (0, 0);
    for (at, c) in group.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            '}' => {
                names.push(first_name(&group[from..at]));
                break;
            }
            ',' if depth == 0 => {
                names.push(first_name(&group[from..at]));
                from = at + 1;
            }
            _ => {}
        }
    }
    names
}

/// What `code` takes from the root of the crate: the first segment after `crate::`.
fn from_the_root(code: &str) -> Vec<&str> {
    code.match_indices("crate::")
        .flat_map(|(at, found)| {
            let rest = code[at + found.len()..].trim_start();
            match rest.strip_prefix('{') {
                Some(group) => group_names(group),
                None => vec![first_name(rest)],
            }
        })
        .collect()
}

/// The names that belong to a feature: its module, and what the root of the crate re-exports from it.
fn feature_names(root: &str) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = FEATURES
        .iter()
        .chain(&["Player", "Track"])
        .map(|name| name.to_string())
        .collect();
    for export in code(root).split("pub use ").skip(1) {
        let export = export.split(';').next().unwrap_or("");
        if !FEATURES.contains(&first_name(export)) {
            continue;
        }
        let items = export.split_once('{').map_or_else(
            || export.rsplit("::").next().unwrap_or(""),
            |(_, items)| items,
        );
        let items = items.split(',').map(first_name);
        names.extend(items.filter(|n| !n.is_empty()).map(str::to_string));
    }
    names
}

#[test]
fn paths_from_the_root_are_read_also_inside_groups() {
    let text = "use crate::{a, b::{c, d}, e::f as g};\nlet x = crate::h::i(); // crate::j\n";
    assert_eq!(from_the_root(&code(text)), ["a", "b", "e", "h"]);
}

#[test]
fn speech_knows_no_feature() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let forbidden = feature_names(&std::fs::read_to_string(src.join("lib.rs")).unwrap());
    assert!(forbidden.contains("default_dirs") && forbidden.contains("Settings"));
    let mut files = Vec::new();
    sources(&src.join("speech"), &mut files);
    assert!(files.len() > 20, "{files:?}");
    let mut found = Vec::new();
    for file in files {
        let text = code(&std::fs::read_to_string(&file).unwrap());
        for name in from_the_root(&text) {
            if forbidden.contains(name) {
                found.push(format!("{}: crate::{name}", file.display()));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
