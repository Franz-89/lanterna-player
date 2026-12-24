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
    let list = RecentList::load(dir.path());
    let entries = list.existing_entries();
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
fn missing_files_are_hidden_but_kept_and_clear_persists_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let mut list = RecentList::load(dir.path());
    let file = dir.path().join("exists.mkv");
    std::fs::write(&file, b"x").unwrap();
    list.touch(&file, 0.0, 0.0);
    list.touch(&dir.path().join("missing.mkv"), 0.0, 0.0);
    list.touch(dir.path(), 0.0, 0.0);
    assert_eq!(list.entries().len(), 3);
    assert_eq!(list.existing_entries().len(), 1);
    assert_eq!(
        list.entries().len(),
        3,
        "an unmounted drive keeps its history"
    );
    list.save().unwrap();
    let mut list = RecentList::load(dir.path());
    assert_eq!(list.entries.len(), 3);
    assert_eq!(list.existing_entries()[0].path, file);
    list.clear();
    list.save().unwrap();
    assert!(RecentList::load(dir.path()).entries.is_empty());
    assert!(!dir.path().join("recent.json.tmp").exists());
}

#[test]
fn clear_also_forgets_files_saved_by_the_same_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut list = RecentList::load(dir.path());
    list.touch(Path::new("/videos/a.mkv"), 1.0, 10.0);
    list.save().unwrap();
    // Another running instance adds a file of its own.
    let mut other = RecentList::load(dir.path());
    other.touch(Path::new("/videos/b.mkv"), 2.0, 10.0);
    other.save().unwrap();
    list.clear();
    list.save().unwrap();
    let left = RecentList::load(dir.path());
    assert_eq!(left.entries().len(), 1);
    assert_eq!(left.entries()[0].path, Path::new("/videos/b.mkv"));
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

#[cfg(unix)]
#[test]
fn a_file_name_that_is_not_text_does_not_stop_the_list_from_saving() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let mut list = RecentList::load(dir.path());
    list.touch(Path::new("/media/good.mkv"), 1.0, 10.0);
    list.touch(
        Path::new(std::ffi::OsStr::from_bytes(b"/media/bad-\xff.mkv")),
        2.0,
        10.0,
    );
    list.touch(Path::new("/media/other.mkv"), 3.0, 10.0);
    list.save().unwrap();
    let reloaded = RecentList::load(dir.path());
    let names: Vec<_> = reloaded.entries().iter().map(|e| e.path.clone()).collect();
    assert_eq!(
        names,
        [Path::new("/media/other.mkv"), Path::new("/media/good.mkv")]
    );
}

#[test]
fn corrupt_file_is_kept_as_bad_and_one_bad_entry_loses_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(RECENT_FILE);
    std::fs::write(&file, "[ not json").unwrap();
    let list = RecentList::load(dir.path());
    assert!(list.entries().is_empty());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("recent.json.bad")).unwrap(),
        "[ not json"
    );
    let text = r#"[{"path":"/a.mkv","position":1.0,"duration":2.0,"opened_at":5},{"path":7}]"#;
    std::fs::write(&file, text).unwrap();
    let list = RecentList::load(dir.path());
    assert_eq!(list.entries().len(), 1);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("recent.json.bad")).unwrap(),
        text
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_is_not_overwritten() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(RECENT_FILE);
    let text = r#"[{"path":"/a.mkv","position":1.0,"duration":2.0,"opened_at":5}]"#;
    std::fs::write(&file, text).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&file).is_ok() {
        return; // running as root: the file stays readable
    }
    let mut list = RecentList::load(dir.path());
    list.touch(Path::new("/b.mkv"), 0.0, 0.0);
    assert!(list.save().is_err());
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
}

#[test]
fn two_instances_keep_each_others_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut seed = RecentList::load(dir.path());
    seed.touch(Path::new("/m/old.mkv"), 1.0, 9.0);
    seed.touch(Path::new("/m/gone.mkv"), 1.0, 9.0);
    seed.save().unwrap();
    let mut a = RecentList::load(dir.path());
    let mut b = RecentList::load(dir.path());
    a.touch(Path::new("/m/a.mkv"), 2.0, 9.0);
    a.save().unwrap();
    b.touch(Path::new("/m/b.mkv"), 3.0, 9.0);
    b.save().unwrap();
    let all: Vec<_> = RecentList::load(dir.path())
        .entries()
        .iter()
        .map(|e| e.path.to_string_lossy().into_owned())
        .collect();
    assert!(all.contains(&"/m/a.mkv".to_string()), "{all:?}");
    assert!(all.contains(&"/m/b.mkv".to_string()), "{all:?}");
    assert_eq!(all.len(), 4);
    let mut c = RecentList::load(dir.path());
    c.clear();
    c.save().unwrap();
    assert!(RecentList::load(dir.path()).entries().is_empty());
}

#[test]
fn remote_recents_are_kept_without_filesystem_checks_and_compare_verbatim() {
    let dir = tempfile::tempdir().unwrap();
    let mut list = RecentList::load(dir.path());
    let upper = Path::new("https://example.test/Movie.mp4?v=Hi");
    let lower = Path::new("https://example.test/movie.mp4?v=Hi");
    list.touch(upper, 20.0, 100.0);
    list.touch(lower, 0.0, 0.0);
    list.touch(upper, 24.0, 100.0);
    list.save().unwrap();

    let entries = RecentList::load(dir.path()).existing_entries();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].path, upper);
    assert_eq!(entries[0].position, 24.0);
    assert_eq!(entries[1].path, lower);
    assert!(!same_recent_file(upper, lower));
    assert_eq!(
        continue_position(&entries[1], ContinuePolicy::default()),
        None
    );
}

#[test]
fn an_address_stored_as_a_windows_path_is_put_back_on_load() {
    let dir = tempfile::tempdir().unwrap();
    let mut list = RecentList::load(dir.path());
    list.entries = vec![
        entry(
            r"C:\Users\ann\Videos\https:\example.com\v\a.mp4",
            30.0,
            90.0,
        ),
        entry(r"D:\work\http:\user:pw@host\clip.mp4?t=1", 5.0, 60.0),
        entry(r"C:\Users\ann\Videos\movie.mkv", 1.0, 10.0),
        // The list is newest first: the first spelling of an address keeps its place and position.
        entry("https://example.com/v/a.mp4", 70.0, 90.0),
    ];
    list.save().unwrap();
    let list = RecentList::load(dir.path());
    let seen: Vec<_> = list
        .entries()
        .iter()
        .map(|e| (e.path.to_str().unwrap().to_string(), e.position))
        .collect();
    assert_eq!(
        seen,
        [
            ("https://example.com/v/a.mp4".to_string(), 30.0),
            ("http://user:pw@host/clip.mp4?t=1".to_string(), 5.0),
            (r"C:\Users\ann\Videos\movie.mkv".to_string(), 1.0),
        ]
    );
}

#[test]
fn a_mangled_address_that_is_not_an_address_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mut list = RecentList::load(dir.path());
    list.entries = vec![
        entry(r"C:\work\https:\", 1.0, 2.0),
        entry(r"C:\work\https:\ \x", 1.0, 2.0),
    ];
    list.save().unwrap();
    assert!(RecentList::load(dir.path()).entries().is_empty());
}
