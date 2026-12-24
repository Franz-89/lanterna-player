use std::path::Path;

use super::*;

#[test]
fn a_read_only_host_grant_cannot_save_beside_videos() {
    let info =
        "[Context]\nshared=network;ipc;\nfilesystems=host:ro;xdg-pictures/Lanterna:create;\n";
    assert!(!grants_write_to_files(info));
}

#[test]
fn a_writable_host_home_or_folder_grant_can() {
    for list in [
        "host",
        "home:rw",
        "host:ro;/mnt/media:rw",
        "~/Videos:create",
    ] {
        assert!(
            grants_write_to_files(&format!("filesystems={list};\n")),
            "{list}"
        );
    }
}

#[test]
fn no_filesystem_grant_means_no_write() {
    assert!(!grants_write_to_files("[Context]\nshared=network;\n"));
    assert!(!grants_write_to_files("filesystems=xdg-run/app:create;\n"));
    assert!(!grants_write_to_files(
        "filesystems=xdg-pictures/Lanterna:create;xdg-config/x:ro;\n"
    ));
}

#[test]
fn a_temporary_folder_is_writable_and_a_missing_one_is_not() {
    assert!(folder_is_writable(&std::env::temp_dir()));
    assert!(!folder_is_writable(Path::new("/no/such/folder/anywhere")));
}

#[test]
fn a_writable_override_of_a_user_folder_counts() {
    let list = "host:ro;xdg-pictures/Lanterna:create;xdg-videos;";
    assert!(grants_write_to_files(&format!("filesystems={list}\n")));
    assert!(grants_write_to_files("filesystems=xdg-music:rw;\n"));
    assert!(!grants_write_to_files("filesystems=xdg-videos:ro;\n"));
    assert!(grants_write_to_files("filesystems=xdg-pictures;\n"));
}
