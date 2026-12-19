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
fn a_drop_opens_a_song_as_well() {
    let p = paths(&["/a/notes.txt", "/a/Song.FLAC"]);
    assert_eq!(files_to_open(&p), paths(&["/a/Song.FLAC"]));
}

#[test]
fn several_dropped_files_are_one_playlist_in_the_order_received() {
    let p = paths(&["/a/notes.txt", "/a/ep10.MKV", "/a/ep2.mkv", "/a/song.flac"]);
    assert_eq!(
        files_to_open(&p),
        paths(&["/a/ep10.MKV", "/a/ep2.mkv", "/a/song.flac"])
    );
}

#[test]
fn a_drop_without_media_opens_the_first_file() {
    let p = paths(&["/a/notes.txt", "/a/pic.png"]);
    assert_eq!(files_to_open(&p), paths(&["/a/notes.txt"]));
    assert!(files_to_open(&[]).is_empty());
}

#[test]
fn a_drop_skips_folders() {
    let dir = std::env::temp_dir();
    let p = vec![dir.clone(), PathBuf::from("/a/clip.mkv")];
    assert_eq!(files_to_open(&p), paths(&["/a/clip.mkv"]));
    assert!(files_to_open(&[dir]).is_empty());
}
