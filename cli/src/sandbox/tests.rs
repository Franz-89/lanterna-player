use std::path::{Path, PathBuf};

use super::*;

const PICTURES: &str = "/home/u/Immagini/Lanterna";
/// What `/.flatpak-info` says of the app as it is installed.
const AS_INSTALLED: &str = "[Context]\nfilesystems=host:ro;xdg-pictures/Lanterna:create;\n";

/// The folders said to be writable: the one of the app and what the sandbox keeps to itself.
fn writable(folder: &Path) -> bool {
    folder.starts_with(PICTURES) || folder.starts_with("/tmp")
}

fn asked(info: &str, folders: &[&str]) -> Option<Refusal> {
    check(
        info,
        Path::new(PICTURES),
        writable,
        |folder| !folder.starts_with("/nowhere"),
        folders.iter().map(Path::new),
    )
}

fn paths(folders: &[&str]) -> Vec<PathBuf> {
    folders.iter().map(PathBuf::from).collect()
}

#[test]
fn a_folder_that_can_be_written_is_not_spoken_of() {
    assert_eq!(asked(AS_INSTALLED, &[PICTURES]), None);
    assert_eq!(asked(AS_INSTALLED, &[]), None);
}

#[test]
fn every_folder_refused_is_named_once_with_the_way_out() {
    let folders = [
        "/home/u/Videos",
        PICTURES,
        "/mnt/My Films",
        "/home/u/Videos",
    ];
    let refusal = asked(AS_INSTALLED, &folders).unwrap();
    assert_eq!(refusal.folders, paths(&["/home/u/Videos", "/mnt/My Films"]));
    assert_eq!(
        refusal.message,
        "lanterna: the Flatpak cannot write in /home/u/Videos, /mnt/My Films. It can write in \
         /home/u/Immagini/Lanterna (choose it with --out), or you can let it write there with:\n  \
         flatpak override --user --filesystem=/home/u/Videos --filesystem='/mnt/My Films' \
         io.github.franz_89.lanterna-player"
    );
}

#[test]
fn a_folder_that_is_not_there_is_asked_to_be_made() {
    let refusal = asked(AS_INSTALLED, &["/nowhere/it's new"]).unwrap();
    assert!(
        refusal
            .message
            .contains(r"--filesystem='/nowhere/it'\''s new:create' "),
        "{}",
        refusal.message
    );
}

#[test]
fn the_temporary_folder_of_the_sandbox_is_not_the_one_of_the_user() {
    let refusal = asked(AS_INSTALLED, &["/tmp/x", "/var/tmp"]).unwrap();
    assert_eq!(refusal.folders, paths(&["/tmp/x", "/var/tmp"]));
    let given = "[Context]\nfilesystems=host:ro;/tmp;\n";
    assert_eq!(asked(given, &["/tmp/x"]), None);
    let read_only = "[Context]\nfilesystems=/tmp:ro;\n";
    assert!(asked(read_only, &["/tmp/x"]).is_some());
}
