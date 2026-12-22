use super::*;
use std::fs::File;

fn folder(root: &Path, key: &str, bytes: usize, age_days: u64) -> PathBuf {
    let dir = root.join(key);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("00000000.jpg");
    std::fs::write(&file, vec![0u8; bytes]).unwrap();
    let when = SystemTime::now() - Duration::from_secs(age_days * 24 * 3600);
    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(when)
        .unwrap();
    dir
}

#[test]
fn the_oldest_folders_go_when_the_cache_is_over_its_cap() {
    let root = tempfile::tempdir().unwrap();
    let old = folder(root.path(), "00000000000000a1", 400, 3);
    let mid = folder(root.path(), "00000000000000a2", 400, 2);
    let new = folder(root.path(), "00000000000000a3", 400, 1);
    let stranger = root.path().join("keep-me");
    std::fs::create_dir(&stranger).unwrap();
    std::fs::write(stranger.join("x"), vec![0u8; 5000]).unwrap();
    let removed = prune(
        root.path(),
        900,
        Duration::from_secs(90 * 24 * 3600),
        SystemTime::now(),
        None,
    );
    assert_eq!(removed, 1);
    assert!(!old.exists() && mid.exists() && new.exists());
    assert!(
        stranger.exists(),
        "only folders named like a file key are ours"
    );
}

#[test]
fn folders_untouched_for_too_long_go_whatever_the_size() {
    let root = tempfile::tempdir().unwrap();
    let stale = folder(root.path(), "00000000000000b1", 10, 100);
    let fresh = folder(root.path(), "00000000000000b2", 10, 1);
    assert_eq!(
        prune(
            root.path(),
            u64::MAX,
            Duration::from_secs(90 * 24 * 3600),
            SystemTime::now(),
            None,
        ),
        1
    );
    assert!(!stale.exists() && fresh.exists());
}

#[test]
fn kept_folder_survives_even_when_alone_over_the_cap() {
    let root = tempfile::tempdir().unwrap();
    let other = folder(root.path(), "00000000000000c1", 200, 5);
    let current = folder(root.path(), "00000000000000c2", 1000, 100);
    let removed = prune(
        root.path(),
        500,
        Duration::from_secs(30 * 24 * 3600),
        SystemTime::now(),
        Some("00000000000000c2"),
    );
    assert_eq!(removed, 1);
    assert!(!other.exists());
    assert!(current.exists());
}
