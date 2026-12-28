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

#[test]
fn free_space_is_found_for_a_folder_that_does_not_exist_yet() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("a").join("b");
    let free = free_space(&missing).expect("the nearest existing parent answers");
    assert!(free > 0);
    assert!(free_space(dir.path()).is_some_and(|f| f > 0));
}

#[test]
fn a_hex_digest_takes_hex_digits_only() {
    let ok = "0f".repeat(32);
    assert_eq!(decode_hex_32(&ok), Some([0x0f; 32]));
    let plus = format!("+f{}", "0f".repeat(31));
    assert_eq!(plus.len(), 64);
    assert_eq!(decode_hex_32(&plus), None);
    assert_eq!(decode_hex_32(&format!("-f{}", "0f".repeat(31))), None);
    assert_eq!(decode_hex_32(&"0f".repeat(31)), None);
}

#[test]
fn old_temporary_files_of_an_interrupted_write_are_swept() {
    let dir = tempfile::tempdir().unwrap();
    let tmp = dir.path().join("settings.toml.4242-7.tmp");
    let other = dir.path().join("notes.tmp");
    let keep = dir.path().join("settings.toml");
    for f in [&tmp, &other, &keep] {
        std::fs::write(f, b"x").unwrap();
    }
    // Fresh files stay (a writer may be at work).
    assert_eq!(sweep_stale_tmp(dir.path(), Duration::from_secs(3600)), 0);
    assert!(tmp.exists());
    // Old ones go, but only the ones with the name `write_atomic` gives.
    assert_eq!(sweep_stale_tmp(dir.path(), Duration::ZERO), 1);
    assert!(!tmp.exists() && other.exists() && keep.exists());
}

#[test]
fn square_pixels_keep_the_encoded_size() {
    assert_eq!(display_size(1920, 1080, Some(1.0)), (1920, 1080));
}

#[test]
fn dvd_16_9_widens_to_1024x576() {
    assert_eq!(display_size(720, 576, Some(64.0 / 45.0)), (1024, 576));
}

#[test]
fn hdv_widens_to_1920x1080() {
    assert_eq!(display_size(1440, 1080, Some(4.0 / 3.0)), (1920, 1080));
}

#[test]
fn missing_or_invalid_par_falls_back_to_square_pixels() {
    for par in [
        None,
        Some(0.0),
        Some(-1.0),
        Some(f64::NAN),
        Some(f64::INFINITY),
    ] {
        assert_eq!(display_size(720, 576, par), (720, 576), "{par:?}");
    }
}

#[test]
fn a_ratio_of_whole_numbers_rounds_a_half_up() {
    // 1000 * 0.5005 is 500.5, which the ratio as one float falls short of.
    assert_eq!(stretched(1000, 10, 5005.0, 10_000.0), (501, 10));
}
