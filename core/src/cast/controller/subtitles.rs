//! Subtitle sources for a cast: which stream or file, the SRT charset fix and the extraction command.

use super::*;

/// Where the subtitle text comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SubSource {
    /// An external SRT file, read as it is.
    ExternalSrt(PathBuf),
    /// An external ASS/SSA/VTT file, converted by ffmpeg.
    ExternalConvert(PathBuf),
    /// A text track of the media, extracted by ffmpeg (`-map 0:<ff_index>`).
    Embedded { ff_index: i64 },
}

/// Works out the subtitle source for a plan. `Ok(None)`: nothing to send. `Err`: the reason it
/// cannot be done (the file then plays without subtitles).
pub(crate) fn subtitle_source(
    media: &CastMedia,
    action: &SubAction,
) -> std::result::Result<Option<SubSource>, String> {
    let SubAction::Sidecar { track_id, .. } = action else {
        return match action {
            SubAction::BurnIn { .. } => {
                Err("subtitles printed into the video need a conversion".into())
            }
            _ => Ok(None),
        };
    };
    let track = media
        .subtitles
        .iter()
        .find(|s| s.id == *track_id)
        .ok_or_else(|| format!("subtitle track {track_id} not found"))?;
    if track.external {
        let path = track
            .external_path
            .clone()
            .ok_or("the external subtitle has no file name")?;
        Ok(Some(if track.codec == SubCodec::Srt {
            SubSource::ExternalSrt(path)
        } else {
            SubSource::ExternalConvert(path)
        }))
    } else {
        let ff_index = track
            .ff_index
            .ok_or("the subtitle track has no stream index")?;
        Ok(Some(SubSource::Embedded { ff_index }))
    }
}

/// The largest external `.srt` that is read (a real one is well under 1 MiB): a mis-named huge file
/// next to the video must not be loaded into memory.
pub(crate) const MAX_SRT_BYTES: u64 = 8 * 1024 * 1024;

/// Reads an external `.srt`, refusing one over [`MAX_SRT_BYTES`].
pub(crate) fn read_srt_file(path: &std::path::Path) -> std::result::Result<Vec<u8>, String> {
    use std::io::Read;
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    let file = std::fs::File::open(path).map_err(fail)?;
    let mut bytes = Vec::new();
    file.take(MAX_SRT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(fail)?;
    if bytes.len() as u64 > MAX_SRT_BYTES {
        return Err(format!("{}: subtitle file too large", path.display()));
    }
    Ok(bytes)
}

/// SRT bytes as UTF-8. A UTF-8 byte order mark is dropped and valid UTF-8 is kept as it is. Text with a
/// UTF-16 byte order mark is decoded as UTF-16. Anything else is an old code page: Windows-1251 when it
/// is mostly Cyrillic letters (see [`looks_cyrillic_ansi`]), else Windows-1252 (Latin-1 with the
/// punctuation of 0x80-0x9F).
pub(crate) fn decode_srt(bytes: &[u8]) -> Vec<u8> {
    if let Some(units) = bytes
        .strip_prefix(&[0xFF, 0xFE])
        .map(|b| (b, false))
        .or_else(|| bytes.strip_prefix(&[0xFE, 0xFF]).map(|b| (b, true)))
    {
        let (body, big_endian) = units;
        let words = body.as_chunks::<2>().0.iter().map(|p| {
            if big_endian {
                u16::from_be_bytes([p[0], p[1]])
            } else {
                u16::from_le_bytes([p[0], p[1]])
            }
        });
        return char::decode_utf16(words)
            .map(|c| c.unwrap_or('\u{FFFD}'))
            .collect::<String>()
            .into_bytes();
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(_) => bytes.to_vec(),
        Err(_) => {
            let cyrillic = looks_cyrillic_ansi(bytes);
            bytes
                .iter()
                .map(|&b| ansi_char(b, cyrillic))
                .collect::<String>()
                .into_bytes()
        }
    }
}

/// Text in Windows-1251 has most of its letters above 0x7F, whereas text in a Latin language has a few
/// accented letters among many ASCII ones. Short or mixed text is taken as Latin.
fn looks_cyrillic_ansi(bytes: &[u8]) -> bool {
    let high = bytes.iter().filter(|b| (0xC0..=0xFF).contains(*b)).count();
    let ascii_letters = bytes.iter().filter(|b| b.is_ascii_alphabetic()).count();
    high >= 8 && high * 10 >= (high + ascii_letters) * 4
}

/// The character of one byte of Windows-1252, or of Windows-1251 when `cyrillic`.
fn ansi_char(b: u8, cyrillic: bool) -> char {
    const CP1252_HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}',
        '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}',
        '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}',
        '\u{178}',
    ];
    match b {
        0x80..=0x9F => CP1252_HIGH[usize::from(b - 0x80)],
        0xC0..=0xFF if cyrillic => char::from_u32(0x0410 + u32::from(b - 0xC0)).unwrap_or('?'),
        0xA8 if cyrillic => '\u{401}',
        0xB8 if cyrillic => '\u{451}',
        0xAA if cyrillic => '\u{404}',
        0xBA if cyrillic => '\u{454}',
        0xAF if cyrillic => '\u{407}',
        0xBF if cyrillic => '\u{457}',
        0xB2 if cyrillic => '\u{406}',
        0xB3 if cyrillic => '\u{456}',
        0xA5 if cyrillic => '\u{490}',
        0xB4 if cyrillic => '\u{491}',
        _ => b as char,
    }
}

/// Identifies an extracted subtitle: file path, size, modification time (ns since epoch) and stream index.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct SubCacheKey {
    path: PathBuf,
    size: u64,
    mtime_ns: u128,
    ff_index: i64,
}

impl SubCacheKey {
    pub(crate) fn new(path: &Path, ff_index: i64) -> Option<SubCacheKey> {
        let meta = std::fs::metadata(path).ok()?;
        let mtime_ns = meta
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        Some(SubCacheKey {
            path: path.to_path_buf(),
            size: meta.len(),
            mtime_ns,
            ff_index,
        })
    }
}

/// ffmpeg arguments extracting stream `ff_index` of `input` as SRT text on stdout.
pub(crate) fn extract_srt_args(input: &Path, ff_index: i64) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["-nostdin", "-v", "error", "-i"]
        .iter()
        .map(OsString::from)
        .collect();
    args.push(input.as_os_str().to_owned());
    args.extend(["-map".into(), format!("0:{ff_index}").into()]);
    args.extend(["-c:s", "srt", "-f", "srt", "pipe:1"].map(OsString::from));
    args
}
