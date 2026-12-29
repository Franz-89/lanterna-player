use super::*;

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("Film.2020.mkv");
    std::fs::write(&media, b"video").unwrap();
    let srt = dir.path().join("entry.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nCiao\n\n").unwrap();
    (dir, media, srt)
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn a_complete_entry_is_written_as_name_language_srt() {
    let (dir, media, srt) = setup();
    let placed = write_next_to(&srt, &media, "it").unwrap();
    let expected = dir.path().join("Film.2020.it.srt");
    assert_eq!(placed, Placed::Written(expected.clone()));
    assert_eq!(
        std::fs::read(&expected).unwrap(),
        std::fs::read(&srt).unwrap()
    );
    assert!(!names(dir.path()).iter().any(|n| n.ends_with(".tmp")));
}

#[test]
fn a_taken_name_gets_ai_then_numbered_names_and_the_file_is_untouched() {
    let (dir, media, srt) = setup();
    let first = dir.path().join("Film.2020.it.srt");
    std::fs::write(&first, "mine").unwrap();
    let placed = write_next_to(&srt, &media, "it").unwrap();
    assert_eq!(
        placed,
        Placed::Written(dir.path().join("Film.2020.it.ai.srt"))
    );
    assert_eq!(std::fs::read(&first).unwrap(), b"mine");
    std::fs::write(dir.path().join("entry2.srt"), "other").unwrap();
    let again = write_next_to(&dir.path().join("entry2.srt"), &media, "it").unwrap();
    assert_eq!(
        again,
        Placed::Written(dir.path().join("Film.2020.it.ai2.srt"))
    );
}

#[test]
fn an_identical_file_is_reused_and_nothing_new_appears() {
    let (dir, media, srt) = setup();
    write_next_to(&srt, &media, "it").unwrap();
    let before = names(dir.path());
    let placed = write_next_to(&srt, &media, "it").unwrap();
    assert_eq!(placed, Placed::Reused(dir.path().join("Film.2020.it.srt")));
    assert_eq!(names(dir.path()), before);
    // An identical file under the fallback name is found too.
    let (dir, media, srt) = setup();
    std::fs::write(dir.path().join("Film.2020.it.srt"), "mine").unwrap();
    std::fs::copy(&srt, dir.path().join("Film.2020.it.ai.srt")).unwrap();
    assert_eq!(
        write_next_to(&srt, &media, "it").unwrap(),
        Placed::Reused(dir.path().join("Film.2020.it.ai.srt"))
    );
}

#[test]
fn a_folder_that_is_gone_or_a_missing_video_is_an_error_not_a_panic() {
    let (dir, media, srt) = setup();
    std::fs::remove_file(&media).unwrap();
    assert!(write_next_to(&srt, &media, "it").is_err());
    let gone = dir.path().join("gone").join("Film.mkv");
    assert!(write_next_to(&srt, &gone, "it").is_err());
    // The public entry point returns quietly.
    save_complete(true, &srt, &gone, Some("it"));
    assert_eq!(names(dir.path()), vec!["entry.srt"]);
}

#[cfg(unix)]
#[test]
fn a_read_only_folder_keeps_only_the_cache_copy() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, media, srt) = setup();
    let mut perms = std::fs::metadata(dir.path()).unwrap().permissions();
    perms.set_mode(0o555);
    std::fs::set_permissions(dir.path(), perms.clone()).unwrap();
    let result = write_next_to(&srt, &media, "it");
    perms.set_mode(0o755);
    std::fs::set_permissions(dir.path(), perms).unwrap();
    // A superuser can still write; anyone else gets an error.
    if result.is_ok() {
        return;
    }
    assert!(!dir.path().join("Film.2020.it.srt").exists());
}

#[test]
fn nothing_is_written_when_the_setting_is_off() {
    let (dir, media, srt) = setup();
    save_complete(false, &srt, &media, Some("it"));
    assert_eq!(names(dir.path()).len(), 2);
    save_complete(true, &srt, &media, Some("it"));
    assert!(dir.path().join("Film.2020.it.srt").exists());
    let (dir, media, srt) = setup();
    save_complete(false, &srt, &media, Some("it"));
    assert!(!dir.path().join("Film.2020.it.srt").exists());
}

#[test]
fn the_language_in_the_name_is_iso_639_1_when_there_is_one() {
    assert_eq!(file_language("ita").as_deref(), Some("it"));
    assert_eq!(file_language("pt-BR").as_deref(), Some("pt"));
    assert_eq!(file_language("zh-Hans").as_deref(), Some("zh"));
    assert_eq!(file_language("English").as_deref(), Some("en"));
    assert_eq!(file_language("haw").as_deref(), Some("haw"));
    assert_eq!(file_language(""), None);
    assert_eq!(file_language("a/b"), None);
}

#[test]
fn only_files_with_the_same_bytes_count_as_copies() {
    let (dir, _media, srt) = setup();
    let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
    std::fs::copy(&srt, dir.path().join("copy.srt")).unwrap();
    std::fs::copy(&srt, dir.path().join("skipped.srt")).unwrap();
    std::fs::write(dir.path().join("other.srt"), "different").unwrap();
    let add = srt.to_string_lossy().into_owned();
    let others = vec![
        add.clone(),
        path("copy.srt"),
        path("copy.srt"),
        path("other.srt"),
        path("skipped.srt"),
        path("missing.srt"),
        "https://example.com/a.srt".to_string(),
    ];
    assert_eq!(
        identical_copies(&add, &others, &[path("skipped.srt")]),
        [path("copy.srt")]
    );
    assert!(identical_copies(&path("missing.srt"), &others, &[]).is_empty());
}

#[test]
fn candidate_names_follow_the_ai_sequence() {
    let media = Path::new("/v/Film.mkv");
    let name = |n| {
        candidate(media, "it", n)
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    assert_eq!(name(0), "Film.it.srt");
    assert_eq!(name(1), "Film.it.ai.srt");
    assert_eq!(name(2), "Film.it.ai2.srt");
}

#[test]
fn another_kind_of_file_takes_the_same_names() {
    let dir = tempfile::tempdir().unwrap();
    // The video need not exist: it gives the folder and the name.
    let media = dir.path().join("film.mkv");
    let first = dir.path().join("film.en.txt");
    let second = dir.path().join("film.en.ai.txt");
    let placed = write_as(b"one", &media, "en", "txt").unwrap();
    assert_eq!(placed, Placed::Written(first.clone()));
    let placed = write_as(b"one", &media, "en", "txt").unwrap();
    assert_eq!(placed, Placed::Reused(first.clone()));
    let placed = write_as(b"two", &media, "en", "txt").unwrap();
    assert_eq!(placed, Placed::Written(second));
    assert_eq!(std::fs::read(first).unwrap(), b"one");
}
