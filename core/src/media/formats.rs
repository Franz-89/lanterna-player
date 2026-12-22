//! Media formats recognised by file extension and lightweight content checks.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Kind of a media file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Video,
    Audio,
    Image,
    /// A 3D model: opened and drawn by core and the apps, never loaded by mpv.
    Model,
}

impl MediaKind {
    /// Every kind, in the order the open dialogs list them.
    pub const ALL: [MediaKind; 4] = [
        MediaKind::Video,
        MediaKind::Audio,
        MediaKind::Image,
        MediaKind::Model,
    ];

    /// The extensions of this kind, lowercase without the dot.
    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            MediaKind::Video => VIDEO_EXTENSIONS,
            MediaKind::Audio => AUDIO_EXTENSIONS,
            MediaKind::Image => IMAGE_EXTENSIONS,
            MediaKind::Model => MODEL_EXTENSIONS,
        }
    }

    /// Whether a file of kind `candidate` belongs in the folder playlist of an opened file of this kind:
    /// opening an image includes photos and videos of the folder, opening a video keeps videos only, opening
    /// an audio file keeps audio only, and opening a 3D model keeps models only.
    pub const fn queues_with(self, candidate: MediaKind) -> bool {
        match self {
            MediaKind::Image => matches!(candidate, MediaKind::Image | MediaKind::Video),
            MediaKind::Video => matches!(candidate, MediaKind::Video),
            MediaKind::Audio => matches!(candidate, MediaKind::Audio),
            MediaKind::Model => matches!(candidate, MediaKind::Model),
        }
    }

    /// Whether a file of this kind is only the album cover when `other` is in the same selection, and so is not
    /// queued: pictures next to audio files.
    pub const fn is_cover_beside(self, other: MediaKind) -> bool {
        match self {
            MediaKind::Image => matches!(other, MediaKind::Audio),
            MediaKind::Video | MediaKind::Audio | MediaKind::Model => false,
        }
    }

    /// Whether the extension alone settles that a file of this kind is not a picture, so its content is not
    /// sniffed for one.
    const fn never_a_picture(self) -> bool {
        match self {
            MediaKind::Video | MediaKind::Audio | MediaKind::Model => true,
            MediaKind::Image => false,
        }
    }
}

/// What an open dialog offers for one kind: the label of its file type and its extensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KindFormats {
    pub kind: MediaKind,
    /// The key of the label in the shared translation catalogs (`shared/i18n/*.toml`).
    pub label_key: &'static str,
    pub extensions: &'static [&'static str],
}

/// The file types of the open dialogs, in dialog order. The "all media files" entry is the union of these
/// and comes first; the apps build it by looping.
pub fn openable() -> [KindFormats; 4] {
    MediaKind::ALL.map(|kind| KindFormats {
        kind,
        label_key: match kind {
            MediaKind::Video => "video_files",
            MediaKind::Audio => "audio_files",
            MediaKind::Image => "image_files",
            MediaKind::Model => "model_files",
        },
        extensions: kind.extensions(),
    })
}

/// Extensions treated as video, lowercase without the dot.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mk3d", "mp4", "m4v", "mov", "qt", "3gp", "3g2", "avi", "divx", "webm", "wmv", "asf",
    "flv", "f4v", "ts", "mts", "m2ts", "m2t", "mpg", "mpeg", "m2v", "vob", "ogv", "ogm", "mxf",
    "rm", "rmvb", "dv", "3gpp", "3gp2", "m1v", "mpe", "m2p", "tod", "tp", "trp", "evo", "wtv",
    "dvr-ms", "ivf", "nut", "y4m", "amv", "bik", "mj2", "dav", "nsv", "nuv", "gxf", "lrv", "vro",
    "mod", "insv", "osv", "360",
];

/// Extensions treated as audio, lowercase without the dot.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "m4a", "m4b", "aac", "flac", "wav", "w64", "aif", "aiff", "aifc", "caf", "au", "ogg",
    "oga", "opus", "spx", "wma", "ape", "wv", "tta", "tak", "mpc", "shn", "mka", "ac3", "eac3",
    "dts", "thd", "mlp", "mp2", "mpa", "amr", "awb", "ra", "dsf", "dff", "mp1", "weba", "3ga",
    "m4r", "ec3", "dtshd", "bwf", "gsm", "voc", "vqf", "snd", "mpga",
];

/// Extensions treated as images (still and animated), lowercase without the dot.
#[rustfmt::skip]
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "mpo", "jps", "insp", "png", "apng", "gif", "webp", "avif", "heic",
    "heif", "hif", "bmp", "dib", "tif", "tiff", "ico", "tga", "qoi", "pbm", "pgm", "ppm", "pnm",
    "pam", "pfm", "exr", "hdr", "dds", "psd", "jp2", "j2k", "pcx", "sgi", "rgb", "ras", "xbm",
    "jls", "dpx", "xwd", "jxl", "svg", "svgz", "cur", "cr2", "cr3", "crw", "nef", "nrw", "arw",
    "srf", "sr2", "raf", "rw2", "rwl", "orf", "dng", "pef", "srw", "erf", "kdc", "dcr", "dcs",
    "mrw", "mef", "mos", "iiq", "3fr", "fff", "x3f",
    // JPEG XR: only Windows has a decoder for it.
    #[cfg(windows)] "jxr",
    #[cfg(windows)] "hdp",
    #[cfg(windows)] "wdp",
];

/// Extensions treated as 3D models, lowercase without the dot: the formats core can load (`model3d`).
pub const MODEL_EXTENSIONS: &[&str] = crate::model3d::EXTENSIONS;

/// Extensions of the subtitle files the apps offer in their "load subtitles" picker, lowercase without the dot.
pub const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "sub", "vtt", "sup", "smi", "idx"];

/// Classifies a path by its extension, ignoring ASCII case.
pub fn kind_of_path(path: &Path) -> Option<MediaKind> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if VIDEO_EXTENSIONS.contains(&extension.as_str()) {
        Some(MediaKind::Video)
    } else if AUDIO_EXTENSIONS.contains(&extension.as_str()) {
        Some(MediaKind::Audio)
    } else if IMAGE_EXTENSIONS.contains(&extension.as_str()) {
        Some(MediaKind::Image)
    } else if MODEL_EXTENSIONS.contains(&extension.as_str()) {
        Some(MediaKind::Model)
    } else {
        None
    }
}

/// The kind a file is played as: unknown extensions are handed to mpv, which plays them as video.
pub fn playback_kind_of_path(path: &Path) -> MediaKind {
    kind_of_path(path).unwrap_or(MediaKind::Video)
}

/// True when the extension names a kind that is never a picture (a video or audio file), so the content
/// is not sniffed for one. A name without a known extension may still be a picture.
pub fn extension_rules_out_picture(path: &Path) -> bool {
    kind_of_path(path).is_some_and(MediaKind::never_a_picture)
}

/// Which files of a selection are only the album cover of the audio next to them and are not queued.
pub fn album_cover_filter(paths: &[PathBuf]) -> impl Fn(&Path) -> bool + use<> {
    let kinds: Vec<MediaKind> = paths.iter().filter_map(|p| kind_of_path(p)).collect();
    move |path| {
        kind_of_path(path)
            .is_some_and(|kind| kinds.iter().any(|&other| kind.is_cover_beside(other)))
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

fn has_extension(path: &Path, expected: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(expected))
}

fn read_prefix<const N: usize>(path: &Path) -> Option<[u8; N]> {
    // A stat does not block; opening a pipe or device could.
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let mut buf = [0_u8; N];
    let mut total = 0;
    while total < N {
        let n = file.read(&mut buf[total..]).ok()?;
        if n == 0 {
            return None;
        }
        total += n;
    }
    Some(buf)
}

/// `.mod` is shared between MPEG-2 PS camcorders (JVC/Panasonic/Canon) and tracker music modules:
/// only files starting with an MPEG program stream pack header (`00 00 01 BA` + MPEG-1/2 pack bits)
/// are accepted as video.
pub fn is_mpeg_ps_mod(path: &Path) -> bool {
    has_extension(path, "mod")
        && read_prefix::<5>(path).is_some_and(|b| {
            b[0..4] == [0x00, 0x00, 0x01, 0xBA] && ((b[4] & 0xC4) == 0x44 || (b[4] & 0xF0) == 0x20)
        })
}

/// True when `path` is a supported media file on disk, filtering out tracker `.mod` files.
pub fn is_accepted_media_file(path: &Path) -> bool {
    if !is_media_file(path) {
        return false;
    }
    !has_extension(path, "mod") || is_mpeg_ps_mod(path)
}

/// Returns the camera maker name when `path` is an unsupported camera RAW file (matched by
/// extension plus header signature). These extensions stay unregistered and out of playlists.
pub fn unsupported_raw_maker(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let maker = match ext.as_str() {
        "r3d" => {
            let head = read_prefix::<8>(path)?;
            matches!(&head[4..8], b"RED1" | b"RED2").then_some("RED")?
        }
        "ari" => {
            let head = read_prefix::<4>(path)?;
            (head == *b"ARRI").then_some("ARRI")?
        }
        "arx" => {
            let head = read_prefix::<4>(path)?;
            (head == *b"ARRI" || head == [0x06, 0x0E, 0x2B, 0x34]).then_some("ARRI")?
        }
        "crm" => {
            let head = read_prefix::<8>(path)?;
            (&head[4..8] == b"ftyp").then_some("Canon")?
        }
        // The container layout varies (`wide`/`mdat` can come first): the extension is enough.
        "braw" => "Blackmagic",
        _ => return None,
    };
    Some(maker)
}

/// True when the path has a known 3D model extension.
pub fn is_model_file(path: &Path) -> bool {
    kind_of_path(path) == Some(MediaKind::Model)
}

/// True when the path has a known image extension.
pub fn is_image_file(path: &Path) -> bool {
    kind_of_path(path) == Some(MediaKind::Image)
}

/// Characters a screenshot name cannot hold on some platform (Windows' set, which covers the other two).
const SCREENSHOT_FORBIDDEN: &str = "<>:\"/\\|?*";
/// The title part is cut to this many characters...
const SCREENSHOT_MAX_CHARS: usize = 60;
/// ...and to this many UTF-8 bytes, so that title, timestamp, a ` (n)` counter and `.png` stay far
/// below the 255-byte file name limit of APFS, ext4 and the like, whatever the script of the title.
const SCREENSHOT_MAX_BYTES: usize = 100;

/// The title part of a screenshot file name, the same rule on every platform: `title` with the
/// characters a file name cannot hold (and control characters) turned into `_`, without spaces or
/// dots at either end (a leading dot hides the file, a trailing one is refused on Windows), cut to
/// 60 characters and 100 bytes. `fallback` (the app name) when nothing is left.
pub fn screenshot_base(title: &str, fallback: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if SCREENSHOT_FORBIDDEN.contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let edge = |c: char| c == '.' || c.is_whitespace();
    let mut end = 0;
    let mut chars = 0;
    for (i, c) in cleaned.trim_matches(edge).char_indices() {
        let next = i + c.len_utf8();
        chars += 1;
        if chars > SCREENSHOT_MAX_CHARS || next > SCREENSHOT_MAX_BYTES {
            break;
        }
        end = next;
    }
    let base = cleaned.trim_matches(edge)[..end].trim_matches(edge);
    if base.is_empty() {
        fallback.to_string()
    } else {
        base.to_string()
    }
}

/// File name of a screenshot: `<title> <timestamp>.png`. The app formats `timestamp` (the same
/// `yyyy-MM-dd HH-mm-ss` on every platform).
pub fn screenshot_name(title: &str, fallback: &str, timestamp: &str) -> String {
    format!("{} {timestamp}.png", screenshot_base(title, fallback))
}

/// Where a screenshot is saved: `<title> <timestamp>.png` in `dir`, or `<title> <timestamp> (2).png`,
/// `(3)`... when that name is taken. mpv overwrites an existing file without a word, and two shots
/// can come within the same second. A name handed out is remembered for a while, because the file
/// appears only when the player has written it.
pub fn screenshot_path(dir: &Path, title: &str, fallback: &str, timestamp: &str) -> PathBuf {
    static HANDED_OUT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let base = screenshot_base(title, fallback);
    let mut handed = crate::common::util::lock(&HANDED_OUT);
    let mut path = dir.join(format!("{base} {timestamp}.png"));
    let mut n = 2;
    while path.exists() || handed.contains(&path) {
        path = dir.join(format!("{base} {timestamp} ({n}).png"));
        n += 1;
    }
    if handed.len() >= 32 {
        handed.remove(0);
    }
    handed.push(path.clone());
    path
}

#[cfg(test)]
mod tests;
