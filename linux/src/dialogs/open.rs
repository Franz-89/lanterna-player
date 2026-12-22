//! Opening files: the file filters of the dialog and the choice of a file from a drop.

use std::path::PathBuf;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use lanterna_core::library::playlist::{OpenSelectionPolicy, prepare_open};
use lanterna_core::media::formats::{AUDIO_EXTENSIONS, IMAGE_EXTENSIONS, VIDEO_EXTENSIONS};

use crate::i18n;

/// Extensions the "Video" filter of the dialog accepts: the same list the folder playlist uses.
pub fn video_suffixes() -> &'static [&'static str] {
    VIDEO_EXTENSIONS
}

/// Extensions the "Audio" filter of the dialog accepts.
pub fn audio_suffixes() -> &'static [&'static str] {
    AUDIO_EXTENSIONS
}

/// Extensions the "Images" filter of the dialog accepts.
pub fn image_suffixes() -> &'static [&'static str] {
    IMAGE_EXTENSIONS
}

/// The files to open from what was dropped, in the order received: every video, audio and image
/// file and every folder (several become one playlist), or else the first file (the player then
/// reports it as unplayable, as the Windows app does for a file it cannot open). Only the player
/// looks inside a folder (an AVCHD card is played, any other folder is refused), so this stays
/// cheap on the UI thread.
pub fn files_to_open(paths: &[PathBuf]) -> Vec<PathBuf> {
    let policy = OpenSelectionPolicy {
        media_first: true,
        skip_directories: false,
        ..OpenSelectionPolicy::default()
    };
    prepare_open(paths.to_vec(), policy).into_paths()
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
pub(crate) fn filter(name: &str, extensions: &[&[&str]]) -> gtk::FileFilter {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(name));
    for ext in extensions.iter().flat_map(|list| list.iter()) {
        filter.add_suffix(ext);
    }
    filter
}

/// The "All files" filter every file dialog ends with.
pub(crate) fn all_files_filter() -> gtk::FileFilter {
    let all = gtk::FileFilter::new();
    all.set_name(Some(i18n::all_files()));
    all.add_pattern("*");
    all
}

/// A modal file dialog titled `title` offering `filters` in order; the first one is the default.
pub(crate) fn file_dialog(title: &str, filters: &[&gtk::FileFilter]) -> gtk::FileDialog {
    let list = gio::ListStore::new::<gtk::FileFilter>();
    for f in filters {
        list.append(*f);
    }
    gtk::FileDialog::builder()
        .title(title)
        .modal(true)
        .filters(&list)
        .default_filter(filters[0])
        .build()
}

/// The open dialog: "All media files" (the default), "Video", "Audio", "Images" and "All files".
pub fn dialog() -> gtk::FileDialog {
    let media = filter(
        i18n::media_files(),
        &[video_suffixes(), audio_suffixes(), image_suffixes()],
    );
    let video = filter(i18n::video_files(), &[video_suffixes()]);
    let audio = filter(i18n::audio_files(), &[audio_suffixes()]);
    let images = filter(i18n::image_files(), &[image_suffixes()]);
    let all = all_files_filter();
    file_dialog(
        i18n::open_dialog_title(),
        &[&media, &video, &audio, &images, &all],
    )
}

#[cfg(test)]
mod tests;
