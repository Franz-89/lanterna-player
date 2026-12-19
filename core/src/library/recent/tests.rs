use super::*;

#[test]
fn keeps_twenty_and_moves_matches_to_the_front_with_new_progress() {
    let dir = tempfile::tempdir().unwrap();
    let mut list = RecentList::load(dir.path());
    for i in 0..21 {
        let path = dir.path().join(format!("{i}.mkv"));
        std::fs::write(&path, b"x").unwrap();
        list.touch(&path, f64::from(i), 100.0);
    }
    let path = dir.path().join("1.mkv");
    list.touch(&path, 30.0, 120.0);
    list.save().unwrap();
    let mut list = RecentList::load(dir.path());
    let entries = list.entries_existing();
    assert_eq!(entries.len(), MAX_RECENT_ENTRIES);
    assert_eq!(entries[0].path, path);
    assert_eq!(entries[0].position, 30.0);
    assert_eq!(entries[0].duration, 120.0);
    assert!(entries[0].opened_at > 0);
    assert!(entries[1].path.ends_with("20.mkv"));
    assert!(entries[19].path.ends_with("2.mkv"));
}

#[test]
fn compares_missing_paths_using_platform_case_and_separators() {
    let dir = tempfile::tempdir().unwrap();
    let mut list = RecentList::load(dir.path());
    let native = dir.path().join("media").join("Movie.mkv");
    let alternate = dir.path().join("media/Movie.mkv");
    list.touch(&alternate, 1.0, 10.0);
    list.touch(&native, 2.0, 10.0);
    assert_eq!(list.entries().len(), 1);
    let lower = dir.path().join("media/movie.mkv");
    list.touch(&lower, 3.0, 10.0);
    assert_eq!(list.entries().len(), if cfg!(windows) { 1 } else { 2 });
    assert_eq!(list.entries()[0].path.as_os_str(), lower.as_os_str());
    assert_eq!(list.entries()[0].position, 3.0);
}

#[test]
fn canonicalizes_existing_paths_for_touch_and_load() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("movie.mkv");
    let alias = dir.path().join("sub").join("..").join("movie.mkv");
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(&file, b"x").unwrap();
    let mut list = RecentList::load(dir.path());
    list.touch(&file, 1.0, 10.0);
    let first = list.entries()[0].clone();
    list.touch(&alias, 2.0, 10.0);
    assert_eq!(list.entries().len(), 1);
    list.entries.push(first); // A legacy list could contain both spellings.
    list.save().unwrap();
    let list = RecentList::load(dir.path());
    assert_eq!(list.entries().len(), 1);
    assert_eq!(list.entries()[0].path.as_os_str(), alias.as_os_str());
    assert_eq!(list.entries()[0].position, 2.0);
}

#[test]
fn missing_files_are_pruned_and_clear_persists_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let mut list = RecentList::load(dir.path());
    let file = dir.path().join("exists.mkv");
    std::fs::write(&file, b"x").unwrap();
    list.touch(&file, 0.0, 0.0);
    list.touch(&dir.path().join("missing.mkv"), 0.0, 0.0);
    list.touch(dir.path(), 0.0, 0.0);
    assert_eq!(list.entries().len(), 3);
    assert_eq!(list.entries_existing().len(), 1);
    list.save().unwrap();
    let mut list = RecentList::load(dir.path());
    assert_eq!(list.entries.len(), 1);
    assert_eq!(list.entries[0].path, file);
    list.clear();
    list.save().unwrap();
    assert!(RecentList::load(dir.path()).entries.is_empty());
    assert!(!dir.path().join("recent.json.tmp").exists());
}

#[test]
fn corrupt_file_gives_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(RECENT_FILE), "broken!").unwrap();
    assert!(RecentList::load(dir.path()).entries.is_empty());
}
