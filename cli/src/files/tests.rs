use std::fs;
use std::path::{Path, PathBuf};

use super::{Listed, expand, list};

fn folder(names: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in names {
        fs::write(dir.path().join(name), "x").unwrap();
    }
    dir
}

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn expanded(dir: &Path, pattern: &str) -> Vec<String> {
    names(&expand(&[dir.join(pattern)]))
}

#[test]
fn a_star_finds_names_in_any_case_in_name_order() {
    let dir = folder(&["b.heic", "A.HEIC", "c.jpg"]);
    assert_eq!(expanded(dir.path(), "*.heic"), ["A.HEIC", "b.heic"]);
}

#[test]
fn numbers_are_ordered_by_value_and_a_question_mark_is_one_character() {
    let dir = folder(&["a10.png", "a2.png", "a.png"]);
    assert_eq!(
        expanded(dir.path(), "a*.png"),
        ["a.png", "a2.png", "a10.png"]
    );
    assert_eq!(expanded(dir.path(), "a?.png"), ["a2.png"]);
}

#[test]
fn a_file_with_that_very_name_wins() {
    // Windows takes no `?` or `*` in a name, so brackets stand for what a shell would read.
    let dir = folder(&["a[1].jpg", "a1.jpg"]);
    assert_eq!(expanded(dir.path(), "a[1].jpg"), ["a[1].jpg"]);
}

#[cfg(unix)]
#[test]
fn a_file_really_called_with_a_star_wins() {
    let dir = folder(&["*.jpg", "a.jpg"]);
    assert_eq!(expanded(dir.path(), "*.jpg"), ["*.jpg"]);
}

#[test]
fn a_hidden_file_is_never_matched() {
    let dir = folder(&[".a.jpg", "b.jpg"]);
    assert_eq!(expanded(dir.path(), "*.jpg"), ["b.jpg"]);
    assert_eq!(expanded(dir.path(), ".*"), [".*"]);
}

#[test]
fn a_pattern_with_no_match_is_missing() {
    let dir = folder(&["b.jpg"]);
    let given = expand(&[dir.path().join("*.heic")]);
    assert_eq!(names(&given), ["*.heic"]);
    let missing = list(&given).unwrap_err();
    assert_eq!(
        missing.to_string(),
        format!("no such file: {}", given[0].display())
    );
}

#[test]
fn a_folder_lists_its_files_in_name_order() {
    let dir = folder(&["p10.jpg", "p2.jpg", ".hidden.jpg", "notes.txt", "a.mp3"]);
    fs::create_dir(dir.path().join("inner.jpg")).unwrap();
    let listed = list(&[dir.path().to_path_buf()]).unwrap();
    let found: Vec<PathBuf> = listed.iter().map(|l| l.path.clone()).collect();
    assert_eq!(names(&found), ["a.mp3", "p2.jpg", "p10.jpg"]);
    assert!(listed.iter().all(|l| !l.named));
}

#[test]
fn a_file_written_in_two_ways_is_listed_once() {
    let dir = folder(&["a.mp4"]);
    fs::create_dir(dir.path().join("sub")).unwrap();
    let written = dir.path().join("a.mp4");
    let mut given = vec![written.clone(), dir.path().join("sub/../a.mp4")];
    #[cfg(unix)]
    {
        let link = dir.path().join("sub/link.mp4");
        std::os::unix::fs::symlink(&written, &link).unwrap();
        given.push(link);
    }
    // A disk that takes either case for the same name.
    let shouted = dir.path().join("A.MP4");
    if shouted.exists() {
        given.push(shouted);
    }
    let listed = list(&given).unwrap();
    assert_eq!(
        listed,
        [Listed {
            path: written,
            named: true
        }]
    );
}

#[test]
fn a_file_given_is_named_even_when_its_folder_is_given_too() {
    let dir = folder(&["a.jpg", "b.txt"]);
    let listed = list(&[
        dir.path().to_path_buf(),
        dir.path().join("a.jpg"),
        dir.path().join("b.txt"),
    ])
    .unwrap();
    let got: Vec<(String, bool)> = listed
        .iter()
        .map(|Listed { path, named }| (names(std::slice::from_ref(path))[0].clone(), *named))
        .collect();
    assert_eq!(
        got,
        [("a.jpg".to_owned(), true), ("b.txt".to_owned(), true)]
    );
}

#[test]
fn every_missing_file_is_said() {
    let dir = folder(&["a.jpg"]);
    let missing = list(&[
        dir.path().join("x.jpg"),
        dir.path().join("a.jpg"),
        dir.path().join("y.jpg"),
    ])
    .unwrap_err();
    let said = missing.to_string();
    assert_eq!(said.lines().count(), 2, "{said}");
    assert!(said.contains("x.jpg") && said.contains("y.jpg"), "{said}");
}
