use super::*;

const RUNTIME: &str = "/run/user/1000";

#[test]
fn sandbox_and_host_mounts_give_the_document_id() {
    let (id, rest) = document_id(
        Path::new("/run/flatpak/doc/Ab12/clip.mkv"),
        Path::new(RUNTIME),
    )
    .unwrap();
    assert_eq!(
        (id.as_str(), rest.as_path()),
        ("Ab12", Path::new("clip.mkv"))
    );
    let (id, rest) = document_id(
        Path::new("/run/user/1000/doc/Cd34/clip.mkv"),
        Path::new(RUNTIME),
    )
    .unwrap();
    assert_eq!(
        (id.as_str(), rest.as_path()),
        ("Cd34", Path::new("clip.mkv"))
    );
    let (id, rest) = document_id(
        Path::new(
            "/run/user/1000/doc/by-app/io.github.franz_89.lanterna-player/Ef56/folder/clip.mkv",
        ),
        Path::new(RUNTIME),
    )
    .unwrap();
    assert_eq!(
        (id.as_str(), rest.as_path()),
        ("Ef56", Path::new("folder/clip.mkv"))
    );
}

#[test]
fn other_paths_are_not_documents() {
    for p in [
        "/home/me/Videos/clip.mkv",
        "/run/flatpak/doc",
        "/run/flatpak/doc/Ab12",
        "/run/user/1000/doc/by-app/x",
    ] {
        assert!(
            document_id(Path::new(p), Path::new(RUNTIME)).is_none(),
            "{p}"
        );
    }
}

#[test]
fn any_users_document_mount_is_recognised() {
    let (id, rest) = document_id(
        Path::new("/run/user/1001/doc/Gh78/clip.mkv"),
        Path::new(RUNTIME),
    )
    .unwrap();
    assert_eq!(
        (id.as_str(), rest.as_path()),
        ("Gh78", Path::new("clip.mkv"))
    );
    for p in [
        "/run/user/abc/doc/Gh78/clip.mkv",
        "/run/user/1001/docs/Gh78/clip.mkv",
    ] {
        assert!(
            document_id(Path::new(p), Path::new(RUNTIME)).is_none(),
            "{p}"
        );
    }
}

#[test]
fn portal_bytes_become_paths() {
    assert_eq!(
        path_from_bytes(b"/home/me/clip.mkv\0").as_deref(),
        Some(Path::new("/home/me/clip.mkv"))
    );
    assert_eq!(
        path_from_bytes(b"/home/me/clip.mkv").as_deref(),
        Some(Path::new("/home/me/clip.mkv"))
    );
    let latin1 = path_from_bytes(b"/home/me/caf\xe9.mkv\0").unwrap();
    assert_eq!(latin1.as_os_str().as_bytes(), b"/home/me/caf\xe9.mkv");
    assert_eq!(path_from_bytes(b"\0"), None);
    assert_eq!(path_from_bytes(b""), None);
}

#[test]
fn host_paths_join_what_follows_the_document() {
    let file = resolve(Path::new("/home/me/Videos/clip.mkv"), Path::new("clip.mkv"));
    assert_eq!(file.as_deref(), Some(Path::new("/home/me/Videos/clip.mkv")));
    let inside = resolve(
        Path::new("/media/disk/films"),
        Path::new("films/a/clip.mkv"),
    );
    assert_eq!(
        inside.as_deref(),
        Some(Path::new("/media/disk/films/a/clip.mkv"))
    );
}

#[test]
fn a_path_that_is_not_a_document_comes_back_unchanged() {
    let p = PathBuf::from("/home/me/Videos/clip.mkv");
    assert_eq!(host_paths(vec![p.clone()]), vec![p]);
}

#[test]
fn a_lent_file_is_told_from_an_ordinary_one() {
    assert!(is_document(Path::new("/run/flatpak/doc/Ab12/photo.jpg")));
    assert!(is_document(Path::new("/run/user/1000/doc/Ab12/photo.jpg")));
    assert!(!is_document(Path::new("/home/me/Pictures/photo.jpg")));
}

#[test]
fn only_the_folder_of_a_lent_file_takes_no_new_file() {
    let held = |dir: &str| holds_one_file(Path::new(dir), Path::new(RUNTIME));
    assert!(held("/run/flatpak/doc/Ab12"));
    assert!(held("/run/user/1000/doc/Cd34"));
    // Inside a folder that was lent as a whole, what is written stays.
    assert!(!held("/run/flatpak/doc/Ab12/Music"));
    assert!(!held("/run/flatpak/doc"));
    assert!(!held("/home/me/Music"));
}
