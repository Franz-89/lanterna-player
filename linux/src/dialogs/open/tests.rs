use super::*;

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

/// The extensions the dialog filter named `label_key` accepts.
fn listed(label_key: &str) -> &'static [&'static str] {
    formats::openable()
        .iter()
        .find(|k| k.label_key == label_key)
        .unwrap_or_else(|| panic!("no file type {label_key}"))
        .extensions
}

#[test]
fn each_filter_lists_the_core_extensions_of_its_type() {
    for (label_key, expected) in [
        (
            "video_files",
            ["mkv", "mp4", "webm", "avi", "mov"].as_slice(),
        ),
        (
            "audio_files",
            ["mp3", "flac", "m4b", "opus", "wav", "ogg"].as_slice(),
        ),
        (
            "image_files",
            ["jpg", "png", "gif", "webp", "heic", "tiff"].as_slice(),
        ),
    ] {
        let list = listed(label_key);
        for ext in expected {
            assert!(list.contains(ext), "{label_key}: {ext}");
        }
    }
    for kind in formats::openable() {
        assert!(
            kind.extensions
                .iter()
                .all(|e| !e.starts_with('.') && *e == e.to_lowercase()),
            "{}",
            kind.label_key
        );
    }
}

#[test]
fn no_extension_is_offered_by_two_types() {
    let kinds = formats::openable();
    for (i, a) in kinds.iter().enumerate() {
        for b in &kinds[i + 1..] {
            assert!(
                a.extensions.iter().all(|e| !b.extensions.contains(e)),
                "{} and {} share an extension",
                a.label_key,
                b.label_key
            );
        }
    }
}

#[test]
fn the_dialog_offers_all_media_first_and_then_one_filter_per_type_with_its_label() {
    let filters = type_filters();
    let kinds = formats::openable();
    assert_eq!(filters.len(), kinds.len() + 1);
    assert_eq!(filters[0].0, i18n::media_files());
    let union: Vec<&str> = kinds
        .iter()
        .flat_map(|k| k.extensions.iter().copied())
        .collect();
    assert_eq!(filters[0].1, union);
    for (filter, kind) in filters[1..].iter().zip(kinds) {
        assert_eq!(filter.1, kind.extensions);
        // The label is the text of the key the core names, not the key itself.
        let label = i18n::text_named(kind.label_key).expect(kind.label_key);
        assert_eq!(filter.0, label);
        assert_ne!(filter.0, kind.label_key);
    }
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
