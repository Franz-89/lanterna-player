//! A transcript written to a file: its format, the name to suggest and the write.

use std::path::Path;

use super::lines::{Line, to_srt, to_txt};
use crate::common::util::write_atomic;
use crate::media::formats::file_name_base;

/// The name is cut to this many bytes before the extension, so that it and the temporary file of
/// the write stay below the 255 the file systems allow.
const NAME_MAX_BYTES: usize = 200;
/// The name when the media file gives none.
const FALLBACK_NAME: &str = "Lanterna";
/// Names Windows keeps for its devices, also before an extension.
const RESERVED: [&str; 32] = [
    "con", "prn", "aux", "nul", "conin$", "conout$", "com0", "com1", "com2", "com3", "com4",
    "com5", "com6", "com7", "com8", "com9", "com¹", "com²", "com³", "lpt0", "lpt1", "lpt2", "lpt3",
    "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9", "lpt¹", "lpt²", "lpt³",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Txt,
    Srt,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Format::Txt => "txt",
            Format::Srt => "srt",
        }
    }
}

/// The format of the file at `path`: SRT for the extension `.srt` in any case, else plain text.
pub fn format_of(path: &Path) -> Format {
    let srt = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(Format::Srt.extension()));
    if srt { Format::Srt } else { Format::Txt }
}

/// The file name to offer for the transcript of `media`: its name with the extension of `format`,
/// valid on every platform.
pub fn suggested_name(media: &Path, format: Format) -> String {
    let stem = media.file_stem().unwrap_or_default().to_string_lossy();
    let base = |title: &str| file_name_base(title, FALLBACK_NAME, NAME_MAX_BYTES, NAME_MAX_BYTES);
    let mut name = base(&stem);
    let device = name.split('.').next().unwrap_or_default().trim_end();
    if RESERVED.iter().any(|r| device.eq_ignore_ascii_case(r)) {
        // Cleaned again: the added character counts towards the limit.
        name = base(&format!("_{name}"));
    }
    format!("{name}.{}", format.extension())
}

/// Writes `lines` to `path` as UTF-8, in the format of its extension; `translations` as in
/// [`to_txt`] and [`to_srt`]. When the write fails, a file already there is left as it was.
pub fn save(path: &Path, lines: &[Line], translations: bool) -> std::io::Result<()> {
    let text = text_for(path, lines, translations);
    write_atomic(path, text.as_bytes()).map_err(std::io::Error::other)
}

/// As [`save`], writing into the file itself: for a path lent by a file portal, where the folder
/// holds nothing but that file and a temporary one beside it may never reach the disk. A write
/// that fails can leave the file incomplete.
pub fn save_in_place(path: &Path, lines: &[Line], translations: bool) -> std::io::Result<()> {
    std::fs::write(path, text_for(path, lines, translations))
}

fn text_for(path: &Path, lines: &[Line], translations: bool) -> String {
    match format_of(path) {
        Format::Txt => to_txt(lines, translations),
        Format::Srt => to_srt(lines, translations),
    }
}

#[cfg(test)]
mod tests;
