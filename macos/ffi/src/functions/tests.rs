use super::*;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lanterna-clean-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cleaned(dir: &Path) -> bool {
    lc::Settings::load(dir).map(|s| s.credentials_cleaned).unwrap_or(false)
}

#[test]
fn the_real_cleanup_is_remembered_and_runs_only_once() {
    let dir = scratch("once");
    let real = speech::keychain::LEGACY_SERVICE;
    assert_eq!(clean_saved_keys_with(&dir, real, |_| Ok(3)), 3);
    assert!(cleaned(&dir));
    assert_eq!(clean_saved_keys_with(&dir, real, |_| panic!("must not run twice")), 0);
}

#[test]
fn a_failed_cleanup_is_not_remembered_so_it_runs_again() {
    let dir = scratch("failed");
    let real = speech::keychain::LEGACY_SERVICE;
    assert_eq!(clean_saved_keys_with(&dir, real, |_| Err("locked".into())), 0);
    assert!(!cleaned(&dir));
    assert_eq!(clean_saved_keys_with(&dir, real, |_| Ok(1)), 1);
    assert!(cleaned(&dir));
}

#[test]
fn a_test_prefix_never_marks_the_real_cleanup_as_done() {
    let dir = scratch("test-prefix");
    assert_eq!(clean_saved_keys_with(&dir, "Lanterna/test", |_| Ok(2)), 2);
    assert!(!cleaned(&dir));
}

#[test]
fn an_empty_prefix_touches_nothing() {
    let dir = scratch("empty");
    assert_eq!(clean_saved_keys_with(&dir, "", |_| panic!("must not run")), 0);
    assert!(!cleaned(&dir));
}

#[test]
fn the_bridged_rules_follow_core() {
    assert_eq!(repeat_next(Repeat::Folder), Repeat::Off);
    assert!(can_step_in_folder(2, 3, true, Repeat::Folder));
    assert!(!can_step_in_folder(2, 3, true, Repeat::Off));
    let entry = RecentEntry { path: "/v/a.mkv".into(), position: 94.99999999, duration: 100.0, opened_at: 1 };
    assert!(!recent_is_finished(entry.clone(), 0.0), "Swift compares the fraction in double precision");
    assert_eq!(recent_continue_position(entry.clone(), 0.0), Some(94.99999999));
    assert_eq!(recent_continue_entries(vec![entry.clone()], 0.0), vec![entry]);
    assert_eq!(
        prepare_open_files(vec!["/v/b.mp4".into(), "/v/notes.txt".into(), "/v/a.mkv".into()]),
        OpenSelection::Playlist { paths: vec!["/v/b.mp4".into(), "/v/a.mkv".into()] }
    );
    assert_eq!(prepare_open_files(vec!["/v/notes.txt".into()]), OpenSelection::Single { path: "/v/notes.txt".into() });
}
