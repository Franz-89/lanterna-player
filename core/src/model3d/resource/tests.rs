use super::*;

fn base() -> PathBuf {
    PathBuf::from("models")
}

#[test]
fn relative_names_stay_inside_or_above_the_folder() {
    assert_eq!(resolve(&base(), "a.png"), Some(base().join("a.png")));
    assert_eq!(
        resolve(&base(), "tex\\wood\\a.png"),
        Some(base().join("tex").join("wood").join("a.png"))
    );
    assert_eq!(
        resolve(&base(), "./../shared/a.png"),
        Some(base().join("..").join("shared").join("a.png"))
    );
    assert_eq!(resolve(&base(), ""), None);
    assert_eq!(resolve(&base(), "./"), None);
    assert_eq!(resolve(&base(), "a\0b"), None);
}

#[test]
fn rooted_names_keep_only_their_last_component() {
    let beside = Some(base().join("a.png"));
    for name in [
        "/etc/a.png",
        "C:\\Users\\me\\a.png",
        "C:/Users/me/a.png",
        "c:a.png",
        "\\\\server\\share\\a.png",
        "//server/share/a.png",
        "\\\\?\\C:\\x\\a.png",
        "\\\\.\\pipe\\a.png",
        "//?/UNC/server/share/a.png",
    ] {
        assert_eq!(resolve(&base(), name), beside, "{name}");
    }
    assert_eq!(resolve(&base(), "/"), None);
    assert_eq!(resolve(&base(), "C:\\"), None);
    assert_eq!(resolve(&base(), "/x/.."), None);
}

#[test]
fn a_resolved_path_never_leaves_for_another_share() {
    for name in [
        "//server/share/a.bin",
        "\\\\server\\share\\a.bin",
        "C:/a.bin",
        "/a.bin",
    ] {
        let path = resolve(&base(), name).unwrap();
        assert!(path.starts_with(base()), "{name}: {path:?}");
        assert_eq!(path.components().count(), 2, "{name}: {path:?}");
    }
}

#[test]
fn percent_decoding_handles_the_end_of_the_text() {
    assert_eq!(percent_decode("a%41"), "aA");
    assert_eq!(percent_decode("%41"), "A");
    assert_eq!(percent_decode("a%4"), "a%4");
    assert_eq!(percent_decode("a%"), "a%");
    assert_eq!(percent_decode("%zz%20x"), "%zz x");
    assert_eq!(percent_decode("my%20model.bin"), "my model.bin");
}

#[test]
fn read_refuses_what_is_not_a_small_regular_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("f.bin");
    std::fs::write(&file, [7u8; 100]).unwrap();
    assert_eq!(read(&file, 100).unwrap().len(), 100);
    assert!(read(&file, 99).is_err());
    assert!(read(dir.path(), 1 << 20).is_err());
    assert!(read(&dir.path().join("none"), 1 << 20).is_err());
    assert!(is_file(&file));
    assert!(!is_file(dir.path()));
    #[cfg(unix)]
    {
        // A device that never ends is refused before it is opened.
        assert!(read(Path::new("/dev/zero"), 1 << 20).is_err());
        assert!(!is_file(Path::new("/dev/zero")));
    }
}
