use super::*;
use std::path::PathBuf;

#[test]
fn work_folders_of_dead_processes_are_swept_and_live_ones_stay() {
    let root = tempfile::tempdir().unwrap();
    let dead = root.path().join(".work-4000000-0");
    let alive = root.path().join(".work-77-3");
    let odd = root.path().join(".work-notes");
    for d in [&dead, &alive, &odd] {
        std::fs::create_dir(d).unwrap();
    }
    let kept: PathBuf = root.path().join("0123456789abcdef");
    std::fs::create_dir(&kept).unwrap();
    std::fs::write(kept.join("00000000.jpg"), vec![0u8; 10]).unwrap();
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
