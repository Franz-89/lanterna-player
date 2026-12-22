use std::collections::HashSet;

use super::*;

#[test]
fn extensions_are_unique_lowercase_and_dotless() {
    assert_eq!(VIDEO_EXTENSIONS.len(), 56);
    assert_eq!(AUDIO_EXTENSIONS.len(), 48);
    // 72 everywhere, and jxr, hdp and wdp on Windows.
    assert_eq!(IMAGE_EXTENSIONS.len(), if cfg!(windows) { 75 } else { 72 });
    let mut seen = HashSet::new();
    for &extension in VIDEO_EXTENSIONS
        .iter()
        .chain(AUDIO_EXTENSIONS)
        .chain(IMAGE_EXTENSIONS)
        .chain(MODEL_EXTENSIONS)
        .chain(SUBTITLE_EXTENSIONS)
    {
        assert!(!extension.is_empty() && !extension.contains('.'));
        assert_eq!(extension, extension.to_ascii_lowercase());
        assert!(seen.insert(extension), "duplicate extension: {extension}");
    }
}

#[test]
fn mod_files_are_accepted_only_with_an_mpeg_program_stream_header() {
    let dir = tempfile::tempdir().unwrap();
    let video_mod = dir.path().join("MOV001.MOD");
    std::fs::write(&video_mod, b"\x00\x00\x01\xba\x44\x00\x04\x00").unwrap();
    assert_eq!(kind_of_path(&video_mod), Some(MediaKind::Video));
    assert!(is_mpeg_ps_mod(&video_mod));
    assert!(is_accepted_media_file(&video_mod));

    let mpeg1_mod = dir.path().join("mpeg1.mod");
    std::fs::write(&mpeg1_mod, b"\x00\x00\x01\xba\x21\x00\x01\x00").unwrap();
    assert!(is_mpeg_ps_mod(&mpeg1_mod));
    assert!(is_accepted_media_file(&mpeg1_mod));

    let tracker_mod = dir.path().join("song.mod");
    let mut tracker = vec![b' '; 1084];
    tracker[..9].copy_from_slice(b"MOD TITLE");
    tracker[1080..1084].copy_from_slice(b"M.K.");
    std::fs::write(&tracker_mod, tracker).unwrap();
    assert!(!is_mpeg_ps_mod(&tracker_mod));
    assert!(!is_accepted_media_file(&tracker_mod));

    let empty_mod = dir.path().join("empty.mod");
    std::fs::write(&empty_mod, b"").unwrap();
    assert!(!is_mpeg_ps_mod(&empty_mod));
    assert!(!is_accepted_media_file(&empty_mod));
}

#[test]
fn unsupported_raw_detection_uses_extension_and_signature() {
    let dir = tempfile::tempdir().unwrap();
    let cases: &[(&str, &[u8], &str)] = &[
        ("clip.R3D", b"\x00\x00\x01\x44RED1\x04\x01", "RED"),
        ("clip2.r3d", b"\x00\x00\x04\x89RED2\x05\x10", "RED"),
        ("shot.ari", b"ARRI\x00\x00\x00\x01", "ARRI"),
        ("shot.ARX", b"\x06\x0E\x2B\x34\x02\x05\x01\x01", "ARRI"),
        ("canon.crm", b"\x00\x00\x00\x18ftypcrx ", "Canon"),
        ("bm.BRAW", b"\x00\x00\x00\x18ftypbraw", "Blackmagic"),
        (
            "bm2.braw",
            b"\x00\x00\x00\x08wide\x00\x00\x00\x10mdat",
            "Blackmagic",
        ),
    ];
    for (name, bytes, expected) in cases {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(unsupported_raw_maker(&path), Some(*expected), "{name}");
        assert!(!is_media_file(&path));
    }

    let bogus_crm = dir.path().join("notes.crm");
    std::fs::write(&bogus_crm, b"not a canon raw file").unwrap();
    assert_eq!(unsupported_raw_maker(&bogus_crm), None);

    let bogus_r3d = dir.path().join("bogus.r3d");
    std::fs::write(&bogus_r3d, b"plain text").unwrap();
    assert_eq!(unsupported_raw_maker(&bogus_r3d), None);

    let mp4 = dir.path().join("normal.mp4");
    std::fs::write(&mp4, b"\x00\x00\x00\x18ftypisom").unwrap();
    assert_eq!(unsupported_raw_maker(&mp4), None);
}

#[test]
fn classifies_paths_by_case_insensitive_extension() {
    for (name, kind) in [
        ("A.FLAC", Some(MediaKind::Audio)),
        ("x.MkV", Some(MediaKind::Video)),
        ("photo.JPG", Some(MediaKind::Image)),
        ("anim.WebP", Some(MediaKind::Image)),
        ("icon.ico", Some(MediaKind::Image)),
        ("x.txt", None),
        ("x.dvr-ms", Some(MediaKind::Video)),
        ("x", None),
    ] {
        let path = Path::new(name);
        assert_eq!(kind_of_path(path), kind);
        assert_eq!(is_media_file(path), kind.is_some());
        assert_eq!(is_video_file(path), kind == Some(MediaKind::Video));
        assert_eq!(is_audio_file(path), kind == Some(MediaKind::Audio));
        assert_eq!(is_image_file(path), kind == Some(MediaKind::Image));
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

#[test]
fn screenshot_base_is_the_same_on_every_platform() {
    let base = |t: &str| screenshot_base(t, "Lanterna");
    assert_eq!(base("a:b/c*d?"), "a_b_c_d_");
    assert_eq!(base("a<b>|c\\d\"e\0f"), "a_b__c_d_e_f");
    assert_eq!(base("  film.  "), "film");
    assert_eq!(base(""), "Lanterna");
    assert_eq!(base("tab\there"), "tab_here", "controls are replaced");
    assert_eq!(base("..."), "Lanterna");
    assert_eq!(base("   "), "Lanterna");
}

#[test]
fn a_leading_dot_would_hide_the_file() {
    assert_eq!(screenshot_base(".hidden", "Lanterna"), "hidden");
    assert_eq!(screenshot_base(" . ..a", "Lanterna"), "a");
    assert_eq!(
        screenshot_base(&format!("{} y", "x".repeat(59)), "L"),
        "x".repeat(59)
    );
}

#[test]
fn a_long_title_is_cut_in_characters_and_in_bytes() {
    assert_eq!(screenshot_base(&"x".repeat(100), "L").len(), 60);
    // 60 characters of 3 bytes would be 180 bytes: the byte cap cuts on a character boundary.
    let cjk = screenshot_base(&"映".repeat(80), "L");
    assert_eq!(cjk, "映".repeat(33));
    assert!(cjk.len() <= 100);
    let name = screenshot_name(&"😀".repeat(80), "L", "2026-01-02 03-04-05");
    assert!(name.len() <= 255 - " (99)".len(), "{} bytes", name.len());
}

#[test]
fn the_screenshot_name_ends_with_the_timestamp_and_png() {
    assert_eq!(
        screenshot_name("Film: 2", "Lanterna", "2026-01-02 03-04-05"),
        "Film_ 2 2026-01-02 03-04-05.png"
    );
    assert_eq!(screenshot_name("", "Lanterna", "t"), "Lanterna t.png");
}

#[test]
fn two_screenshots_in_one_second_get_two_names() {
    let dir = tempfile::tempdir().unwrap();
    let stamp = "2026-01-02 03-04-05";
    let first = screenshot_path(dir.path(), "Film", "L", stamp);
    assert_eq!(first, dir.path().join("Film 2026-01-02 03-04-05.png"));
    // The player has not written the first file yet.
    let second = screenshot_path(dir.path(), "Film", "L", stamp);
    assert_eq!(second, dir.path().join("Film 2026-01-02 03-04-05 (2).png"));
    // A file already on disk is respected too.
    std::fs::write(dir.path().join("Other 2026-01-02 03-04-05.png"), b"x").unwrap();
    let third = screenshot_path(dir.path(), "Other", "L", stamp);
    assert_eq!(third, dir.path().join("Other 2026-01-02 03-04-05 (2).png"));
}

#[test]
fn every_kind_has_extensions_and_no_extension_belongs_to_two_kinds() {
    let mut owner = std::collections::HashMap::new();
    for kind in MediaKind::ALL {
        assert!(!kind.extensions().is_empty(), "{kind:?} has no extensions");
        for &extension in kind.extensions() {
            assert_eq!(
                owner.insert(extension, kind),
                None,
                "{extension} in two kinds"
            );
            assert_eq!(
                kind_of_path(Path::new(&format!("a.{extension}"))),
                Some(kind)
            );
        }
    }
    assert_eq!(MediaKind::ALL.len(), 4);
}

#[test]
fn openable_lists_every_kind_once_in_dialog_order_with_a_catalog_label() {
    let catalog = include_str!("../../../../shared/i18n/en.toml");
    let openable = openable();
    let kinds: Vec<MediaKind> = openable.iter().map(|f| f.kind).collect();
    assert_eq!(
        kinds,
        [
            MediaKind::Video,
            MediaKind::Audio,
            MediaKind::Image,
            MediaKind::Model
        ]
    );
    assert_eq!(kinds, MediaKind::ALL);
    for formats in openable {
        assert_eq!(formats.extensions, formats.kind.extensions());
        assert!(
            catalog.contains(&format!("\n{} = ", formats.label_key)),
            "{} is not a catalog key",
            formats.label_key
        );
    }
}

#[test]
fn the_folder_playlist_groups_kinds_by_the_opened_one() {
    use MediaKind::{Audio, Image, Model, Video};
    // (opened, candidate, queued)
    let matrix = [
        (Video, Video, true),
        (Video, Audio, false),
        (Video, Image, false),
        (Audio, Video, false),
        (Audio, Audio, true),
        (Audio, Image, false),
        (Image, Video, true),
        (Image, Audio, false),
        (Image, Image, true),
        (Video, Model, false),
        (Audio, Model, false),
        (Image, Model, false),
        (Model, Video, false),
        (Model, Audio, false),
        (Model, Image, false),
        (Model, Model, true),
    ];
    assert_eq!(matrix.len(), MediaKind::ALL.len().pow(2));
    for (opened, candidate, queued) in matrix {
        assert_eq!(
            opened.queues_with(candidate),
            queued,
            "{opened:?} {candidate:?}"
        );
    }
}

#[test]
fn a_picture_beside_audio_is_an_album_cover() {
    use MediaKind::{Audio, Image};
    for kind in MediaKind::ALL {
        for other in MediaKind::ALL {
            assert_eq!(
                kind.is_cover_beside(other),
                kind == Image && other == Audio,
                "{kind:?} {other:?}"
            );
        }
    }
    let selection: Vec<PathBuf> = ["a.mp3", "cover.jpg", "b.mp4"].map(PathBuf::from).into();
    let is_cover = album_cover_filter(&selection);
    assert!(is_cover(Path::new("cover.jpg")));
    assert!(!is_cover(Path::new("a.mp3")) && !is_cover(Path::new("b.mp4")));
    let without_audio: Vec<PathBuf> = ["cover.jpg", "b.mp4"].map(PathBuf::from).into();
    assert!(!album_cover_filter(&without_audio)(Path::new("cover.jpg")));
}

#[test]
fn unknown_extensions_play_as_video_and_may_be_pictures() {
    assert_eq!(playback_kind_of_path(Path::new("a.xyz")), MediaKind::Video);
    assert_eq!(playback_kind_of_path(Path::new("noext")), MediaKind::Video);
    assert_eq!(playback_kind_of_path(Path::new("a.mp3")), MediaKind::Audio);
    assert_eq!(playback_kind_of_path(Path::new("a.png")), MediaKind::Image);
    assert!(extension_rules_out_picture(Path::new("a.mp4")));
    assert!(extension_rules_out_picture(Path::new("a.mp3")));
    assert!(!extension_rules_out_picture(Path::new("a.png")));
    assert!(!extension_rules_out_picture(Path::new("a.xyz")));
}

#[test]
fn model_extensions_are_the_loader_list_and_are_their_own_kind() {
    assert!(std::ptr::eq(MODEL_EXTENSIONS, crate::model3d::EXTENSIONS));
    assert_eq!(MediaKind::Model.extensions(), MODEL_EXTENSIONS);
    for ext in ["obj", "ply", "stl", "gltf", "glb"] {
        let path = PathBuf::from(format!("part.{}", ext.to_ascii_uppercase()));
        assert_eq!(kind_of_path(&path), Some(MediaKind::Model), "{ext}");
        assert!(is_model_file(&path) && is_media_file(&path) && !is_video_file(&path));
        assert!(
            extension_rules_out_picture(&path),
            "{ext} is never sniffed for a picture"
        );
    }
    assert_eq!(MediaKind::ALL.last(), Some(&MediaKind::Model));
    let last = openable()[3];
    assert_eq!(
        (last.kind, last.label_key),
        (MediaKind::Model, "model_files")
    );
}

#[test]
fn models_queue_only_with_models_and_no_one_queues_them() {
    for kind in MediaKind::ALL {
        assert_eq!(
            MediaKind::Model.queues_with(kind),
            kind == MediaKind::Model,
            "a model queues with {kind:?}"
        );
        if kind != MediaKind::Model {
            assert!(
                !kind.queues_with(MediaKind::Model),
                "{kind:?} queues a model"
            );
        }
        assert!(!MediaKind::Model.is_cover_beside(kind));
        assert!(!kind.is_cover_beside(MediaKind::Model));
    }
}

#[test]
fn the_side_files_of_a_gltf_are_not_models() {
    // The buffer and the textures of a `.gltf` are not entries of a playlist of models.
    assert_eq!(kind_of_path(Path::new("scene.bin")), None);
    assert!(!MediaKind::Model.queues_with(MediaKind::Image));
}
