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
