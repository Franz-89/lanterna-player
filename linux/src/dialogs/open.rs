//! Opening files: the file filters of the dialog and the choice of a file from a drop.

use std::path::PathBuf;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use lanterna_core::library::playlist::{OpenSelectionPolicy, prepare_open};
use lanterna_core::media::formats;

use crate::i18n;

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

/// The file types of the open dialog in order, with the extensions each accepts: "All media files"
/// (the union of the others, the default) and then one per kind of file the core opens.
pub(crate) fn type_filters() -> Vec<(&'static str, Vec<&'static str>)> {
    let kinds = formats::openable();
    let every_kind = kinds
        .iter()
        .flat_map(|k| k.extensions.iter().copied())
        .collect();
    let mut filters = vec![(i18n::media_files(), every_kind)];
    filters.extend(kinds.iter().map(|k| {
        (
            i18n::text_named(k.label_key).unwrap_or(k.label_key),
            k.extensions.to_vec(),
        )
    }));
    filters
}

/// The open dialog: the file types of [`type_filters`] and "All files".
pub fn dialog() -> gtk::FileDialog {
    let types: Vec<gtk::FileFilter> = type_filters()
        .iter()
        .map(|(name, extensions)| filter(name, &[extensions.as_slice()]))
        .collect();
    let all = all_files_filter();
    let filters: Vec<&gtk::FileFilter> = types.iter().chain(std::iter::once(&all)).collect();
    file_dialog(i18n::open_dialog_title(), &filters)
}

#[cfg(test)]
mod tests;
