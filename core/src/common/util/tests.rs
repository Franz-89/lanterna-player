use super::*;

fn leftovers(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".tmp"))
        .collect()
}

#[test]
fn writers_of_one_file_never_share_a_temporary_name() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("a.srt");
    let writers: Vec<_> = (0..8)
        .map(|i| {
            let target = target.clone();
            std::thread::spawn(move || {
                for _ in 0..20 {
                    write_atomic(&target, format!("writer {i}\n").repeat(500).as_bytes()).unwrap();
                }
            })
        })
        .collect();
    for w in writers {
        w.join().unwrap();
    }
    let text = std::fs::read_to_string(&target).unwrap();
    assert!(
        text.lines().all(|l| l == text.lines().next().unwrap()) && text.lines().count() == 500,
        "a torn file"
    );
    assert!(leftovers(dir.path()).is_empty());
}

#[test]
fn a_failed_write_leaves_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("occupied");
    std::fs::create_dir(&target).unwrap();
    assert!(write_atomic(&target, b"x").is_err());
    assert!(leftovers(dir.path()).is_empty());
}

/// A player that holds the file open without `FILE_SHARE_DELETE` blocks the rename until it lets go.
#[cfg(windows)]
#[test]
fn a_busy_target_is_waited_for() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("a.srt");
    std::fs::write(&target, b"old").unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&target)
        .unwrap(); // FILE_SHARE_READ only
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        drop(held);
    });
    write_atomic(&target, b"new").unwrap();
    release.join().unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"new");
    assert!(leftovers(dir.path()).is_empty());
}

#[cfg(unix)]
#[test]
fn free_space_is_found_for_a_folder_that_does_not_exist_yet() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("a").join("b");
    let free = free_space(&missing).expect("the nearest existing parent answers");
    assert!(free > 0);
    assert!(free_space(dir.path()).is_some_and(|f| f > 0));
}
