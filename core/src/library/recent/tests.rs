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

fn entry(path: &str, position: f64, duration: f64) -> RecentEntry {
    RecentEntry {
        path: PathBuf::from(path),
        position,
        duration,
        opened_at: 1,
    }
}

#[test]
fn rows_use_valid_progress() {
    let policy = ContinuePolicy::default();
    let mut e = entry("a.mkv", 15.0, 60.0);
    assert_eq!(progress(&e), 0.25);
    assert_eq!(continue_position(&e, policy), Some(15.0));
    e.position = 61.0;
    assert_eq!(progress(&e), 1.0);
    assert_eq!(continue_position(&e, policy), None);
    e.position = f64::NAN;
    assert_eq!(progress(&e), 0.0);
}

#[test]
fn finished_files_are_not_continued() {
    let policy = ContinuePolicy::default();
    let mut e = entry("a.mkv", 600.0, 3600.0);
    assert!(!is_finished(&e, policy));
    e.position = 3580.0;
    assert!(is_finished(&e, policy));
    assert_eq!(continue_position(&e, policy), None);
    e.position = 3500.0;
    e.duration = 3700.0;
    assert!(!is_finished(&e, policy));
    e.position = 0.0;
    assert!(!is_finished(&e, policy));
    assert_eq!(
        continue_position(&e, policy),
        None,
        "never started: nothing to resume"
    );
}

#[test]
fn the_end_margin_is_strict_and_comes_from_the_policy() {
    let policy = ContinuePolicy {
        end_margin: 50.0,
        wide_progress: false,
    };
    let mut e = entry("a.mkv", 50.0, 100.0);
    assert!(
        !is_finished(&e, policy),
        "exactly the margin left is not finished"
    );
    e.position = 50.5;
    assert!(is_finished(&e, policy));
}

#[test]
fn the_threshold_precision_is_a_policy() {
    // 0.9499999999 rounds up to the f32 threshold but is below it as an f64.
    let e = entry("a.mkv", 94.99999999, 100.0);
    let narrow = ContinuePolicy {
        end_margin: 0.0,
        wide_progress: false,
    };
    assert!(is_finished(&e, narrow));
    assert!(!is_finished(
        &e,
        ContinuePolicy {
            wide_progress: true,
            ..narrow
        }
    ));
}

#[test]
fn continue_watching_skips_finished_files_and_stops_at_five() {
    let mut list: Vec<RecentEntry> = (0..8)
        .map(|i| entry(&format!("{i}.mkv"), 10.0, 100.0))
        .collect();
    list[1].position = 99.0;
    let names: Vec<String> = continue_entries(&list, ContinuePolicy::default())
        .iter()
        .map(|e| e.path.to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["0.mkv", "2.mkv", "3.mkv", "4.mkv", "5.mkv"]);
}
