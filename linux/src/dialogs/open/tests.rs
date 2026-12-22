use super::*;

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

#[test]
fn the_filter_lists_the_core_video_extensions() {
    let list = video_suffixes();
    for ext in ["mkv", "mp4", "webm", "avi", "mov"] {
        assert!(list.contains(&ext), "{ext}");
    }
    assert!(
        list.iter()
            .all(|e| !e.starts_with('.') && *e == e.to_lowercase())
    );
}

#[test]
fn the_audio_filter_lists_the_core_audio_extensions() {
    let list = audio_suffixes();
    for ext in ["mp3", "flac", "m4b", "opus", "wav", "ogg"] {
        assert!(list.contains(&ext), "{ext}");
    }
    assert!(
        list.iter()
            .all(|e| !e.starts_with('.') && *e == e.to_lowercase())
    );
    // Video and audio never share an extension, so each filter shows its own kind.
    assert!(list.iter().all(|e| !video_suffixes().contains(e)));
}

#[test]
fn the_images_filter_lists_the_core_image_extensions_and_no_other_kind() {
    let list = image_suffixes();
    for ext in ["jpg", "png", "gif", "webp", "heic", "tiff"] {
        assert!(list.contains(&ext), "{ext}");
    }
    assert!(
        list.iter()
            .all(|e| !e.starts_with('.') && *e == e.to_lowercase())
    );
    assert!(
        list.iter()
            .all(|e| !video_suffixes().contains(e) && !audio_suffixes().contains(e))
    );
}

#[test]
fn a_drop_takes_pictures_too() {
    let p = paths(&["/a/notes.txt", "/a/b.JPG", "/a/a.png"]);
    assert_eq!(files_to_open(&p), paths(&["/a/b.JPG", "/a/a.png"]));
}

#[test]
fn a_drop_keeps_media_in_order_and_leaves_folders_to_the_player() {
    let p = paths(&["/a/notes.txt", "/a/ep10.MKV", "/a/ep2.mkv", "/a/song.flac"]);
    assert_eq!(
        files_to_open(&p),
        paths(&["/a/ep10.MKV", "/a/ep2.mkv", "/a/song.flac"])
    );
    let dir = std::env::temp_dir();
    assert_eq!(files_to_open(std::slice::from_ref(&dir)), vec![dir]);
}
