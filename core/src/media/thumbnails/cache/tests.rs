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
    File::open(&dir).unwrap().set_modified(when).unwrap();
    dir
}

#[test]
fn work_folders_of_dead_processes_are_swept_and_live_ones_stay() {
    let root = tempfile::tempdir().unwrap();
    let dead = root.path().join(".work-4000000-0");
    let alive = root.path().join(".work-77-3");
    let odd = root.path().join(".work-notes");
    for d in [&dead, &alive, &odd] {
        std::fs::create_dir(d).unwrap();
    }
    let kept = folder(root.path(), "0123456789abcdef", 10, 0);
    let removed = sweep_stale_work(root.path(), &|pid, _| pid == 77);
    assert_eq!(removed, 1);
    assert!(!dead.exists() && alive.exists() && odd.exists() && kept.exists());
}

#[cfg(unix)]
#[test]
fn this_process_is_running_and_an_impossible_pid_is_not() {
    assert!(process_is_running(std::process::id(), Path::new(".")));
    assert!(!process_is_running(4_000_000, Path::new(".")));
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
        prune(root.path(), u64::MAX, MAX_FOLDER_AGE, SystemTime::now()),
        1
    );
    assert!(!stale.exists() && fresh.exists());
}
