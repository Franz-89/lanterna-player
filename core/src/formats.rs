//! Media formats recognised by file extension.

use std::path::Path;

/// Kind of a media file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Video,
    Audio,
}

/// Extensions treated as video, lowercase without the dot.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mk3d", "mp4", "m4v", "mov", "qt", "3gp", "3g2", "avi", "divx", "webm", "wmv", "asf", "flv", "f4v", "ts",
    "mts", "m2ts", "m2t", "mpg", "mpeg", "m2v", "vob", "ogv", "ogm", "mxf", "rm", "rmvb", "dv", "3gpp", "3gp2", "m1v",
    "mpe", "m2p", "tod", "tp", "trp", "evo", "wtv", "dvr-ms", "ivf", "nut", "y4m", "amv", "bik", "mj2", "dav", "nsv",
    "nuv", "gxf", "lrv", "vro", "insv", "osv",
];

/// Extensions treated as audio, lowercase without the dot.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "m4a", "m4b", "aac", "flac", "wav", "w64", "aif", "aiff", "aifc", "caf", "au", "ogg", "oga", "opus", "spx",
    "wma", "ape", "wv", "tta", "tak", "mpc", "shn", "mka", "ac3", "eac3", "dts", "thd", "mlp", "mp2", "mpa", "amr",
    "awb", "ra", "dsf", "dff", "mp1", "weba", "3ga", "m4r", "ec3", "dtshd", "bwf", "gsm", "voc", "vqf", "snd", "mpga",
];

/// Classifies a path by its extension, ignoring ASCII case.
pub fn kind_of_path(path: &Path) -> Option<MediaKind> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if VIDEO_EXTENSIONS.contains(&extension.as_str()) {
        Some(MediaKind::Video)
    } else if AUDIO_EXTENSIONS.contains(&extension.as_str()) {
        Some(MediaKind::Audio)
    } else {
        None
    }
}

/// True when the path has a known media extension.
pub fn is_media_file(path: &Path) -> bool {
    kind_of_path(path).is_some()
}

/// True when the path has a known video extension.
pub fn is_video_file(path: &Path) -> bool {
    kind_of_path(path) == Some(MediaKind::Video)
}

/// True when the path has a known audio extension.
pub fn is_audio_file(path: &Path) -> bool {
    kind_of_path(path) == Some(MediaKind::Audio)
}

#[cfg(test)]
mod tests {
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
}
