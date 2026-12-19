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
    assert_eq!(
        kind_of_path(Path::new("VID_20250901_103740_00_015.INSV")),
        Some(MediaKind::Video)
    );
    assert_eq!(
        kind_of_path(Path::new("VID_20250901_103740_00_015.insv")),
        Some(MediaKind::Video)
    );
}

#[test]
fn recognises_dji_osmo_360_osv_files_as_video_in_any_case() {
    assert_eq!(
        kind_of_path(Path::new("CAM_20250715191201_0003_D.OSV")),
        Some(MediaKind::Video)
    );
    assert_eq!(
        kind_of_path(Path::new("CAM_20250715191201_0003_D.osv")),
        Some(MediaKind::Video)
    );
}

#[test]
fn subtitle_extensions_are_unique_lowercase_and_dotless() {
    assert_eq!(
        SUBTITLE_EXTENSIONS,
        ["srt", "ass", "ssa", "sub", "vtt", "sup", "smi", "idx"]
    );
    let mut seen = HashSet::new();
    for &extension in SUBTITLE_EXTENSIONS {
        assert_eq!(extension, extension.to_ascii_lowercase());
        assert!(seen.insert(extension));
    }
}

const WL: ScreenshotNamePolicy = ScreenshotNamePolicy::WINDOWS_LINUX;
const MAC: ScreenshotNamePolicy = ScreenshotNamePolicy::MACOS;

#[test]
fn windows_and_linux_file_names_are_sanitised() {
    assert_eq!(screenshot_base("a:b/c*d?", "Lanterna", WL), "a_b_c_d_");
    assert_eq!(screenshot_base("  film.  ", "Lanterna", WL), "film");
    assert_eq!(screenshot_base(&"x".repeat(100), "Lanterna", WL).len(), 60);
    assert_eq!(screenshot_base("", "Lanterna", WL), "Lanterna");
    assert_eq!(
        screenshot_base("tab\there", "Lanterna", WL),
        "tab_here",
        "controls are replaced"
    );
    assert_eq!(screenshot_base("...", "Lanterna", WL), "Lanterna");
    assert_eq!(
        screenshot_base(&format!("{} y", "x".repeat(59)), "Lanterna", WL),
        "x".repeat(59),
        "cut, then trimmed"
    );
}

#[test]
fn macos_file_names_keep_more_characters() {
    assert_eq!(screenshot_base("a/b:c\\d\0e", "Lanterna", MAC), "a-b-c-d-e");
    assert_eq!(
        screenshot_base("a<b>|c*?\"", "Lanterna", MAC),
        "a<b>|c*?\"",
        "only the macOS forbidden set is replaced"
    );
    assert_eq!(
        screenshot_base("film.", "Lanterna", MAC),
        "film.",
        "no trailing dot rule"
    );
    assert_eq!(screenshot_base("  \n ", "Lanterna", MAC), "Lanterna");
    assert_eq!(screenshot_base("tab\there", "Lanterna", MAC), "tab\there");
    assert_eq!(
        screenshot_base(&"x".repeat(100), "Lanterna", MAC).len(),
        100
    );
}

#[test]
fn the_screenshot_name_ends_with_the_timestamp_and_png() {
    assert_eq!(
        screenshot_name("Film: 2", "Lanterna", "2026-01-02 03-04-05", WL),
        "Film_ 2 2026-01-02 03-04-05.png"
    );
    assert_eq!(
        screenshot_name("Film: 2", "Lanterna", "2026-01-02 03.04.05", MAC),
        "Film- 2 2026-01-02 03.04.05.png"
    );
    assert_eq!(screenshot_name("", "Lanterna", "t", MAC), "Lanterna t.png");
}
