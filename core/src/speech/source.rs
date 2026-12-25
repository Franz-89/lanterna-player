//! The text a translation starts from: an external subtitle file or a text track of the video, read
//! as SRT cues. ffmpeg converts everything that is not already SRT, as for casting.

use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::srt::{self, Cue};
use crate::common::process::{run_capture_cancellable, run_pipe_cancellable};
use crate::common::srt_file::{decode_srt, extract_srt_args};

/// Where the lines of a subtitle track come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackSource {
    /// An external SRT file, read as it is.
    Srt(PathBuf),
    /// An external ASS, SSA or WebVTT file.
    Convert(PathBuf),
    /// A text track of the video (`-map 0:<ff_index>`).
    Embedded { ff_index: i64 },
}

/// Reads the cues of a track. Blocks while ffmpeg converts; call it from a worker thread.
pub fn load_cues(
    ffmpeg: &Path,
    media: &Path,
    source: &TrackSource,
    timeout: Duration,
) -> Result<Vec<Cue>, String> {
    load_cues_cancellable(ffmpeg, media, source, timeout, &AtomicBool::new(false))
}

/// What [`load_cues_cancellable`] says when `stop` ended it.
pub const CANCELLED: &str = crate::common::process::CANCELLED;

/// Like [`load_cues`]; ffmpeg is killed as soon as `stop` is set and the error is [`CANCELLED`].
pub fn load_cues_cancellable(
    ffmpeg: &Path,
    media: &Path,
    source: &TrackSource,
    timeout: Duration,
    stop: &AtomicBool,
) -> Result<Vec<Cue>, String> {
    load_cues_reporting(ffmpeg, media, source, timeout, stop, None)
}

/// Reports timestamps as ffmpeg writes converted cues to the pipe.
pub(crate) fn load_cues_reporting(
    ffmpeg: &Path,
    media: &Path,
    source: &TrackSource,
    timeout: Duration,
    stop: &AtomicBool,
    progress: Option<Box<dyn Fn(f64) + Send>>,
) -> Result<Vec<Cue>, String> {
    let capture = |mut args: Vec<OsString>| {
        if let Some(report) = progress {
            let output = args.len() - 1;
            args.splice(output..output, ["-flush_packets", "1"].map(OsString::from));
            run_pipe_cancellable(ffmpeg, &args, timeout, stop, move |out| {
                let mut out = BufReader::new(out);
                let mut bytes = Vec::new();
                loop {
                    let start = bytes.len();
                    if out.read_until(b'\n', &mut bytes)? == 0 {
                        return Ok(bytes);
                    }
                    if let Ok(line) = std::str::from_utf8(&bytes[start..])
                        && let Some((_, end)) = srt::parse_time_line(line)
                    {
                        report(end);
                    }
                }
            })
        } else {
            run_capture_cancellable(ffmpeg, &args, timeout, stop)
        }
    };
    let base = |input: &Path| -> Vec<OsString> {
        ["-nostdin", "-v", "error", "-i"]
            .iter()
            .map(OsString::from)
            .chain([input.as_os_str().to_owned()])
            .collect()
    };
    let bytes = match source {
        TrackSource::Srt(path) => {
            decode_srt(&std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
        }
        TrackSource::Convert(path) => {
            let mut args = base(path);
            args.extend(["-f", "srt", "pipe:1"].map(OsString::from));
            capture(args)?
        }
        TrackSource::Embedded { ff_index } => capture(extract_srt_args(media, *ff_index))?,
    };
    let cues = srt::parse(&String::from_utf8_lossy(&bytes));
    if cues.is_empty() {
        Err("the subtitle has no text".into())
    } else {
        Ok(cues)
    }
}

/// The language tag of the cache key: `auto` for detection, `src-<code>` when the user fixed the
/// spoken language (a detection and a forced run give different text).
pub fn spoken_tag(language: Option<&str>) -> String {
    match language.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => format!("src-{}", l.to_ascii_lowercase()),
        None => "auto".into(),
    }
}

/// mpv names image codecs `hdmv_pgs_subtitle`, `dvd_subtitle`, `dvb_subtitle`, `xsub`.
pub fn is_image_codec(codec: Option<&str>) -> bool {
    codec.is_some_and(|c| {
        let c = c.to_ascii_lowercase();
        c.contains("pgs")
            || c.contains("dvd_sub")
            || c.contains("dvb_sub")
            || c.contains("vobsub")
            || c == "xsub"
    })
}

/// The language the translation goes into: the first preferred subtitle language when it is one the
/// prompt can name, else the interface language.
pub fn translation_target(preferred: &[String], interface: &str) -> String {
    preferred
        .iter()
        .map(|p| p.trim())
        .find(|p| !p.is_empty() && super::lang::english_name(p).is_some())
        .map_or_else(|| interface.to_string(), str::to_string)
}

/// The path names a file on a disk (an absolute Unix path without a URL scheme), not a stream: ffmpeg
/// cannot cheaply read a stream twice and it has no cache key. Decided by the spelling alone, so it
/// is cheap enough for the window thread; the player loaded the file, so it is there.
pub fn is_local_file(path: &str) -> bool {
    path.starts_with('/') && !path.contains("://")
}

/// A tag for an external subtitle file: its path, size and modification time, so that a file that
/// was edited is translated again. Reads the metadata: not for the window thread.
pub fn external_file_tag(path: &Path) -> String {
    let (size, mtime) = std::fs::metadata(path)
        .map(|m| {
            (
                m.len(),
                m.modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos()),
            )
        })
        .unwrap_or((0, 0));
    format!("f{}", super::cache::cache_key(path, size, mtime, 0, "x"))
}

#[cfg(test)]
mod tests;
