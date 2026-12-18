//! Opening files: the file filters of the dialog and the choice of a file from a drop.

use std::path::PathBuf;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use lanterna_core::formats::{AUDIO_EXTENSIONS, VIDEO_EXTENSIONS, is_media_file};

use crate::strings;

/// Extensions the "Video" filter of the dialog accepts: the same list the folder playlist uses.
pub fn video_suffixes() -> &'static [&'static str] {
    VIDEO_EXTENSIONS
}

/// Extensions the "Audio" filter of the dialog accepts.
pub fn audio_suffixes() -> &'static [&'static str] {
    AUDIO_EXTENSIONS
}

/// The files to open from what was dropped, in the order received: every video and audio file
/// (several become one playlist), or else the first file (the player then reports it as
/// unplayable, as the Windows app does for a file it cannot open). Folders are skipped: only a
/// file can be played.
pub fn files_to_open(paths: &[PathBuf]) -> Vec<PathBuf> {
    let media: Vec<PathBuf> = paths
        .iter()
        .filter(|p| !p.is_dir() && is_media_file(p))
        .cloned()
        .collect();
    if !media.is_empty() {
        return media;
    }
    paths
        .iter()
        .find(|p| !p.is_dir())
        .cloned()
        .into_iter()
        .collect()
}

/// The local paths in a dropped value (a list of files, or a single file), and how many files were
/// dropped in all: a remote one (sftp://, trash://) has no path to open.
pub fn dropped_paths(value: &glib::Value) -> (Vec<PathBuf>, usize) {
    if let Ok(list) = value.get::<gdk::FileList>() {
        let files = list.files();
        return (
            files.iter().filter_map(gio::File::path).collect(),
            files.len(),
        );
    }
    match value.get::<gio::File>() {
        Ok(file) => (file.path().into_iter().collect(), 1),
        Err(_) => (Vec::new(), 0),
    }
}

/// A file filter named `name` that accepts the given extensions.
fn filter(name: &str, extensions: &[&[&str]]) -> gtk::FileFilter {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(name));
    for ext in extensions.iter().flat_map(|list| list.iter()) {
        filter.add_suffix(ext);
    }
    filter
}

/// The open dialog: "All media files" (the default), "Video", "Audio" and "All files".
pub fn dialog() -> gtk::FileDialog {
    let media = filter(
        strings::media_files(),
        &[video_suffixes(), audio_suffixes()],
    );
    let video = filter(strings::video_files(), &[video_suffixes()]);
    let audio = filter(strings::audio_files(), &[audio_suffixes()]);
    let all = gtk::FileFilter::new();
    all.set_name(Some(strings::all_files()));
    all.add_pattern("*");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    for f in [&media, &video, &audio, &all] {
        filters.append(f);
    }
    gtk::FileDialog::builder()
        .title(strings::open_dialog_title())
        .modal(true)
        .filters(&filters)
        .default_filter(&media)
        .build()
}

#[cfg(test)]
mod tests {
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
}
