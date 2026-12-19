use std::collections::HashSet;

use super::*;

#[test]
fn extensions_are_unique_lowercase_and_dotless() {
    assert_eq!(VIDEO_EXTENSIONS.len(), 54);
    assert_eq!(AUDIO_EXTENSIONS.len(), 48);
    let mut seen = HashSet::new();
    for &extension in VIDEO_EXTENSIONS.iter().chain(AUDIO_EXTENSIONS) {
        assert!(!extension.is_empty() && !extension.contains('.'));
        assert_eq!(extension, extension.to_ascii_lowercase());
        assert!(seen.insert(extension), "duplicate extension: {extension}");
    }
}

#[test]
fn classifies_paths_by_case_insensitive_extension() {
    for (name, kind) in [
        ("A.FLAC", Some(MediaKind::Audio)),
        ("x.MkV", Some(MediaKind::Video)),
        ("x.txt", None),
        ("x.dvr-ms", Some(MediaKind::Video)),
        ("x", None),
    ] {
        let path = Path::new(name);
        assert_eq!(kind_of_path(path), kind);
        assert_eq!(is_media_file(path), kind.is_some());
        assert_eq!(is_video_file(path), kind == Some(MediaKind::Video));
        assert_eq!(is_audio_file(path), kind == Some(MediaKind::Audio));
    }
}

#[test]
fn recognises_insta360_insv_files_as_video_in_any_case() {
    assert_eq!(kind_of_path(Path::new("VID_20250901_103740_00_015.INSV")), Some(MediaKind::Video));
    assert_eq!(kind_of_path(Path::new("VID_20250901_103740_00_015.insv")), Some(MediaKind::Video));
}

#[test]
fn recognises_dji_osmo_360_osv_files_as_video_in_any_case() {
    assert_eq!(kind_of_path(Path::new("CAM_20250715191201_0003_D.OSV")), Some(MediaKind::Video));
    assert_eq!(kind_of_path(Path::new("CAM_20250715191201_0003_D.osv")), Some(MediaKind::Video));
}
