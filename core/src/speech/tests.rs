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

/// The code without its comments; what is inside a string or a character stays.
fn code(text: &str) -> String {
    let (mut kept, mut rest) = (String::new(), text);
    while let Some(c) = rest.chars().next() {
        let taken = if rest.starts_with("//") {
            rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
            continue;
        } else if rest.starts_with("/*") {
            rest = rest.find("*/").map_or("", |end| &rest[end + 2..]);
            continue;
        } else if c == '"' {
            string_length(&kept, rest)
        } else if c == '\'' {
            char_length(rest)
        } else {
            c.len_utf8()
        };
        kept.push_str(&rest[..taken]);
        rest = &rest[taken..];
    }
    kept
}

/// The length of the string that opens `rest`; `before` says whether it is a raw one.
fn string_length(before: &str, rest: &str) -> usize {
    let opening = before.trim_end_matches('#');
    if opening.ends_with('r') {
        let end = format!("\"{}", &before[opening.len()..]);
        return rest[1..]
            .find(&end)
            .map_or(rest.len(), |at| 1 + at + end.len());
    }
    let mut escaped = false;
    for (at, c) in rest.char_indices().skip(1) {
        if c == '"' && !escaped {
            return at + 1;
        }
        escaped = c == '\\' && !escaped;
    }
    rest.len()
}

/// The length of the character literal that opens `rest`, or of the quote of a lifetime.
fn char_length(rest: &str) -> usize {
    let mut chars = rest.char_indices().skip(1);
    match (chars.next(), chars.next()) {
        (Some((_, '\\')), Some(_)) => chars.find(|&(_, c)| c == '\'').map_or(1, |(at, _)| at + 1),
        (Some(_), Some((at, '\''))) => at + 1,
        _ => 1,
    }
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn first_name(text: &str) -> &str {
    let text = text.trim_start();
    &text[..text.find(|c| !is_name(c)).unwrap_or(text.len())]
}

/// Every path of the `use` tree (or plain path) that opens `text`, and what follows it.
fn tree(text: &str) -> (Vec<Vec<&str>>, &str) {
    let text = text.trim_start();
    if let Some(mut rest) = text.strip_prefix('{') {
        let mut paths = Vec::new();
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix('}') {
                return (paths, after);
            }
            let (found, after) = tree(rest);
            paths.extend(found);
            let after = after.trim_start();
            match after.strip_prefix(',') {
                Some(next) => rest = next,
                None => return (paths, after.strip_prefix('}').unwrap_or(after)),
            }
        }
    }
    if let Some(rest) = text.strip_prefix('*') {
        return (vec![vec!["*"]], rest);
    }
    let name = first_name(text);
    let rest = &text[name.len()..];
    if let Some(deeper) = rest.trim_start().strip_prefix("::") {
        let (mut paths, rest) = tree(deeper);
        for path in &mut paths {
            path.insert(0, name);
        }
        return (paths, rest);
    }
    let renamed = rest.trim_start().strip_prefix("as ").map(|alias| {
        let alias = alias.trim_start();
        &alias[first_name(alias).len()..]
    });
    (vec![vec![name]], renamed.unwrap_or(rest))
}

/// What follows each `word` of `code` that is a whole word.
fn after_word<'a>(code: &'a str, word: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    code.match_indices(word)
        .map(move |(at, _)| (&code[..at], &code[at + word.len()..]))
        .filter(|(before, after)| !before.ends_with(is_name) && !after.starts_with(is_name))
}

/// The paths `code` takes from the root of the crate.
fn from_the_root(code: &str) -> Vec<Vec<&str>> {
    after_word(code, "crate")
        .filter_map(|(_, after)| after.trim_start().strip_prefix("::"))
        .flat_map(|rest| tree(rest).0)
        .collect()
}

/// The paths `code` takes through a chain of `super::`: how many `super`s it has, and what follows.
fn through_super(code: &str) -> Vec<(usize, Vec<&str>)> {
    after_word(code, "super")
        .filter(|(before, _)| !before.ends_with("super::"))
        .filter_map(|(_, after)| after.strip_prefix("::"))
        .flat_map(|rest| tree(rest).0)
        .map(|path| {
            let more = path.iter().take_while(|name| **name == "super").count();
            (1 + more, path[more..].to_vec())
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

/// How many steps below the root of the crate the module of `file` is.
fn depth(src: &Path, file: &Path) -> usize {
    let path = file.strip_prefix(src).unwrap();
    path.components().count() - usize::from(path.ends_with("mod.rs"))
}

/// What `code`, of a module `depth` steps below the root, takes that it must not: one entry per
/// offending path.
fn breaches(code: &str, forbidden: &BTreeSet<String>, depth: usize) -> Vec<String> {
    // With each path, whether it starts at the root of the crate.
    let root = from_the_root(code)
        .into_iter()
        .map(|path| ("crate", true, path));
    let above = through_super(code)
        .into_iter()
        .map(|(supers, path)| ("super", supers >= depth, path));
    let mut found = Vec::new();
    for (anchor, at_root, path) in root.chain(above) {
        let breach = match path[..] {
            // The root itself, whole or under another name, brings every feature with it.
            [first @ ("*" | "self"), ..] if at_root => first.to_string(),
            [] if at_root => "self".to_string(),
            [first, ..] if forbidden.contains(first) => first.to_string(),
            ["media", "tracks", item @ ("Track" | "TrackKind" | "*"), ..] => {
                format!("media::tracks::{item}")
            }
            _ => continue,
        };
        let breach = format!("{anchor}::{breach}");
        if !found.contains(&breach) {
            found.push(breach);
        }
    }
    for (_, after) in after_word(code, "crate") {
        let after = after.trim_start();
        let after = after.strip_prefix("self ").unwrap_or(after).trim_start();
        if let Some(alias) = after.strip_prefix("as ") {
            found.push(format!("crate as {}", first_name(alias)));
        }
    }
    found
}

/// What the check says of `text`, against a short list of forbidden names.
fn said(text: &str) -> Vec<String> {
    said_at(text, 2)
}

/// The same for a file whose module is `depth` steps below the root of the crate.
fn said_at(text: &str, depth: usize) -> Vec<String> {
    let forbidden = ["menu", "settings"].map(String::from).into();
    breaches(&code(text), &forbidden, depth)
}

#[test]
fn a_glob_that_reaches_the_root_through_super_is_a_breach() {
    assert_eq!(said("use super::super::*;"), ["super::*"]);
    assert_eq!(said_at("use super::*;", 1), ["super::*"]);
    assert_eq!(said_at("use super::super::super::*;", 3), ["super::*"]);
    assert_eq!(said("use super::super as root;"), ["super::self"]);
    assert_eq!(said("use super::super::{self as root};"), ["super::self"]);
    assert_eq!(said("use super::{super::*};"), ["super::*"]);
    assert!(said("use super::*;").is_empty());
    assert!(said_at("use super::super::*;", 3).is_empty());
}

#[test]
fn another_name_for_the_root_through_extern_crate_is_a_breach() {
    assert_eq!(said("extern crate self as root;"), ["crate as root"]);
}

#[test]
fn a_glob_of_the_root_is_a_breach() {
    assert_eq!(said("use crate::*;"), ["crate::*"]);
    assert_eq!(said("use crate::{common, *};"), ["crate::*"]);
}

#[test]
fn another_name_for_the_root_is_a_breach() {
    assert_eq!(said("use crate as root;"), ["crate as root"]);
    assert_eq!(said("use crate::{self as root};"), ["crate::self"]);
}

#[test]
fn a_feature_reached_through_super_is_a_breach() {
    assert_eq!(said("use super::super::menu::Item;"), ["super::menu"]);
    assert_eq!(
        said("super::super::super::settings::load();"),
        ["super::settings"]
    );
    assert_eq!(said("use super::super::{catalog, menu};"), ["super::menu"]);
    assert_eq!(said("use super::{super::menu};"), ["super::menu"]);
    assert!(said("use super::super::catalog::Component;\nuse super::*;").is_empty());
}

#[test]
fn the_track_types_are_a_breach_under_their_own_path() {
    assert_eq!(
        said("use crate::media::tracks::Track;"),
        ["crate::media::tracks::Track"]
    );
    assert_eq!(
        said("fn f(k: crate::media::tracks::TrackKind) {}"),
        ["crate::media::tracks::TrackKind"]
    );
    assert_eq!(
        said("use crate::{common, media::{tracks::{self, Track, TrackKind as K}}};"),
        [
            "crate::media::tracks::Track",
            "crate::media::tracks::TrackKind"
        ]
    );
    assert_eq!(
        said("use crate::media::tracks::*;"),
        ["crate::media::tracks::*"]
    );
    assert!(said("crate::media::tracks::canonical_language(l)").is_empty());
}

#[test]
fn a_comment_sign_inside_a_string_does_not_hide_the_rest_of_the_line() {
    let after = ["crate::menu"];
    assert_eq!(said(r#"let u = "http://a"; crate::menu::open();"#), after);
    assert_eq!(
        said(r##"let u = r#"a "//" b"#; crate::menu::open();"##),
        after
    );
    assert_eq!(
        said(r#"let q = ('"', "\"//"); crate::menu::open();"#),
        after
    );
    assert!(said("let a = 1; // crate::menu\n/* crate::settings \" */").is_empty());
}

#[test]
fn paths_from_the_root_are_read_also_inside_groups() {
    let text = "use crate::{a, b::{c, d}, e::f as g};\nlet x = crate::h::i(); // crate::j\n";
    let text = code(text);
    let paths: Vec<String> = from_the_root(&text)
        .iter()
        .map(|path| path.join("::"))
        .collect();
    assert_eq!(paths, ["a", "b::c", "b::d", "e::f", "h::i"]);
}

#[test]
fn the_depth_of_a_module_follows_its_file() {
    let of = |file: &str| depth(Path::new("src"), &Path::new("src").join(file));
    assert_eq!(of("speech/mod.rs"), 1);
    assert_eq!(of("speech/whisper.rs"), 2);
    assert_eq!(of("speech/whisper/wrap.rs"), 3);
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
        for breach in breaches(&text, &forbidden, depth(&src, &file)) {
            found.push(format!("{}: {breach}", file.display()));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
