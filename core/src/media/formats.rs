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
    "mkv", "mk3d", "mp4", "m4v", "mov", "qt", "3gp", "3g2", "avi", "divx", "webm", "wmv", "asf",
    "flv", "f4v", "ts", "mts", "m2ts", "m2t", "mpg", "mpeg", "m2v", "vob", "ogv", "ogm", "mxf",
    "rm", "rmvb", "dv", "3gpp", "3gp2", "m1v", "mpe", "m2p", "tod", "tp", "trp", "evo", "wtv",
    "dvr-ms", "ivf", "nut", "y4m", "amv", "bik", "mj2", "dav", "nsv", "nuv", "gxf", "lrv", "vro",
    "insv", "osv",
];

/// Extensions treated as audio, lowercase without the dot.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "m4a", "m4b", "aac", "flac", "wav", "w64", "aif", "aiff", "aifc", "caf", "au", "ogg",
    "oga", "opus", "spx", "wma", "ape", "wv", "tta", "tak", "mpc", "shn", "mka", "ac3", "eac3",
    "dts", "thd", "mlp", "mp2", "mpa", "amr", "awb", "ra", "dsf", "dff", "mp1", "weba", "3ga",
    "m4r", "ec3", "dtshd", "bwf", "gsm", "voc", "vqf", "snd", "mpga",
];

/// Extensions of the subtitle files the apps offer in their "load subtitles" picker, lowercase without the dot.
pub const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "sub", "vtt", "sup", "smi", "idx"];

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

/// How an app turns a media title into the text of a screenshot file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenshotNamePolicy {
    /// Characters a file name cannot hold on the platform; each becomes `replacement`.
    pub forbidden: &'static str,
    /// Control characters become `replacement` too.
    pub replace_controls: bool,
    pub replacement: char,
    /// Trailing dots are dropped (Windows refuses them), after trimming.
    pub trim_trailing_dots: bool,
    /// The title is cut to this many characters.
    pub max_chars: Option<usize>,
}

impl ScreenshotNamePolicy {
    /// Windows and Linux: Windows' forbidden characters and controls become `_`, at most 60 characters.
    pub const WINDOWS_LINUX: Self = Self {
        forbidden: "<>:\"/\\|?*",
        replace_controls: true,
        replacement: '_',
        trim_trailing_dots: true,
        max_chars: Some(60),
    };
    /// macOS: only `/`, `:`, `\` and NUL become `-`; the title keeps its length.
    pub const MACOS: Self = Self {
        forbidden: "/:\\\0",
        replace_controls: false,
        replacement: '-',
        trim_trailing_dots: false,
        max_chars: None,
    };
}

/// The title part of a screenshot file name: `title` made safe by `policy`, or `fallback` (the app name)
/// when nothing is left.
pub fn screenshot_base(title: &str, fallback: &str, policy: ScreenshotNamePolicy) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if policy.forbidden.contains(c) || (policy.replace_controls && c.is_control()) {
                policy.replacement
            } else {
                c
            }
        })
        .collect();
    let mut base = cleaned.trim();
    if policy.trim_trailing_dots {
        base = base.trim_end_matches('.');
    }
    let base = match policy.max_chars {
        Some(max) => base
            .chars()
            .take(max)
            .collect::<String>()
            .trim()
            .to_string(),
        None => base.to_string(),
    };
    if base.is_empty() {
        fallback.to_string()
    } else {
        base
    }
}

/// File name of a screenshot: `<title> <timestamp>.png`. The app formats `timestamp` in its own way.
pub fn screenshot_name(
    title: &str,
    fallback: &str,
    timestamp: &str,
    policy: ScreenshotNamePolicy,
) -> String {
    format!(
        "{} {timestamp}.png",
        screenshot_base(title, fallback, policy)
    )
}

#[cfg(test)]
mod tests;
