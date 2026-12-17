//! Opening files: the video file filter of the dialog and the choice of a file from a drop.

use std::path::{Path, PathBuf};

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use lanterna_core::playlist::{VIDEO_EXTENSIONS, is_video_file};

use crate::strings;

/// Extensions the "Video" filter of the dialog accepts: the same list the folder playlist uses.
pub fn video_suffixes() -> &'static [&'static str] {
    VIDEO_EXTENSIONS
}

/// The file to open from what was dropped: the first video, or else the first file (the player
/// then reports it as unplayable, as the Windows app does for a file it cannot open).
pub fn pick_dropped(paths: &[PathBuf]) -> Option<&Path> {
    paths.iter().find(|p| is_video_file(p)).or_else(|| paths.first()).map(PathBuf::as_path)
}

/// The paths of local files in a dropped value (a list of files, or a single file).
pub fn dropped_paths(value: &glib::Value) -> Vec<PathBuf> {
    if let Ok(list) = value.get::<gdk::FileList>() {
        return list.files().iter().filter_map(gio::File::path).collect();
    }
    value.get::<gio::File>().ok().and_then(|f| f.path()).into_iter().collect()
}

/// The open dialog: "Video" (the default) and "Tutti i file".
pub fn dialog() -> gtk::FileDialog {
    let video = gtk::FileFilter::new();
    video.set_name(Some(strings::VIDEO_FILES));
    for ext in video_suffixes() {
        video.add_suffix(ext);
    }
    let all = gtk::FileFilter::new();
    all.set_name(Some(strings::ALL_FILES));
    all.add_pattern("*");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&video);
    filters.append(&all);
    gtk::FileDialog::builder()
        .title(strings::OPEN_DIALOG_TITLE)
        .modal(true)
        .filters(&filters)
        .default_filter(&video)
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
        assert!(list.iter().all(|e| !e.starts_with('.') && *e == e.to_lowercase()));
    }

    #[test]
    fn a_drop_opens_its_first_video() {
        let p = paths(&["/a/notes.txt", "/a/clip.MKV", "/a/other.mp4"]);
        assert_eq!(pick_dropped(&p), Some(Path::new("/a/clip.MKV")));
    }

    #[test]
    fn a_drop_without_video_opens_the_first_file() {
        let p = paths(&["/a/notes.txt", "/a/pic.png"]);
        assert_eq!(pick_dropped(&p), Some(Path::new("/a/notes.txt")));
        assert_eq!(pick_dropped(&[]), None);
    }
}
