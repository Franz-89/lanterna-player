//! The text a translation starts from: an external subtitle file or a text track of the video, read
//! as SRT cues. ffmpeg converts everything that is not already SRT, as for casting.

use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::srt::{self, Cue};
use crate::cast::media::{SubCodec, SubtitleStream};
use crate::common::process::{run_capture_cancellable, run_pipe_cancellable};
use crate::common::srt_file::{decode_srt, extract_srt_args};
use crate::{Player, Track, TrackKind};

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

/// The source of `track`; an error says why there is none (pictures cannot be translated).
pub fn track_source(track: &SubtitleStream) -> Result<TrackSource, String> {
    if track.is_image() {
        return Err("the subtitles are pictures".into());
    }
    if track.external {
        let path = track
            .external_path
            .clone()
            .ok_or("the external subtitle has no file name")?;
        return Ok(if track.codec == SubCodec::Srt {
            TrackSource::Srt(path)
        } else {
            TrackSource::Convert(path)
        });
    }
    Ok(TrackSource::Embedded {
        ff_index: track
            .ff_index
            .ok_or("the subtitle track has no stream index")?,
    })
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

/// Index among the file's own audio streams (what ffmpeg's `0:a:N` counts) of the mpv audio track
/// `aid`. External audio files do not count. `None` when the track is not one of them.
pub fn audio_stream_index(tracks: &[Track], aid: Option<i64>) -> Option<u32> {
    selected_audio_stream(tracks, aid).map(|(index, _)| index)
}

/// Resolves the selected internal audio track together with its index among audio streams.
pub fn selected_audio_stream(tracks: &[Track], aid: Option<i64>) -> Option<(u32, &Track)> {
    let aid = aid?;
    let own = tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio && !t.external);
    own.enumerate()
        .find(|(_, t)| t.id == aid)
        .map(|(i, track)| (i as u32, track))
}

/// The file has an audio stream of its own to recognize.
pub fn has_audio(tracks: &[Track]) -> bool {
    tracks
        .iter()
        .any(|t| t.kind == TrackKind::Audio && !t.external)
}

/// The language tag of the cache key: `auto` for detection, `src-<code>` when the user fixed the
/// spoken language (a detection and a forced run give different text).
pub fn spoken_tag(language: Option<&str>) -> String {
    match language.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => format!("src-{}", l.to_ascii_lowercase()),
        None => "auto".into(),
    }
}

/// The viewer left the audio stream `left` for another: whether the generated subtitles move to
/// the new audio. They do when they are the subtitles shown and say what that audio said: they were
/// made from it, or they are in its language. Any other subtitles (a translation, English text
/// under Italian audio) stay what they are, and the generation that feeds them goes on.
pub fn follows_audio(
    shown_is_generated: bool,
    generated_stream: Option<u32>,
    generated_language: Option<&str>,
    left: u32,
    left_language: Option<&str>,
) -> bool {
    let Some(stream) = generated_stream.filter(|_| shown_is_generated) else {
        return false;
    };
    let same_language = generated_language
        .zip(left_language)
        .is_some_and(|(g, l)| super::lang::is_same_language(g, l));
    stream == left || same_language
}

/// What the generated subtitles say, for [`follows_audio`]: the stream and language of the entry
/// shown, or, when a run on another stream feeds the track (it moved there on a quick earlier
/// switch and has not shown its text yet), that stream, whose language is not known yet.
pub fn generated_source(
    run_stream: Option<u32>,
    shown_stream: Option<u32>,
    shown_language: Option<&str>,
) -> (Option<u32>, Option<String>) {
    match run_stream {
        Some(run) if shown_stream != Some(run) => (Some(run), None),
        _ => (shown_stream, shown_language.map(str::to_string)),
    }
}

/// A cache entry found for `audio_index` is shown: when nothing generates, or when the run that
/// moved to that audio has not shown its own text yet (it shows the same entry once its engine
/// is ready, which may take a download).
pub fn shows_cached(run_stream: Option<u32>, shown_stream: Option<u32>, audio_index: u32) -> bool {
    run_stream.is_none_or(|run| run == audio_index && shown_stream != Some(audio_index))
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

/// Whether the selected subtitle can be translated into the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslateAvail {
    Ready,
    /// The text is already in the target language.
    SameLanguage,
    /// Picture subtitles (PGS, VobSub) have no text.
    Pictures,
    /// No subtitle is selected.
    NoSubtitle,
}

pub fn translate_avail(
    selected: Option<&Track>,
    spoken: Option<&str>,
    target: &str,
) -> TranslateAvail {
    let Some(track) = selected else {
        return TranslateAvail::NoSubtitle;
    };
    if is_image_codec(track.codec.as_deref()) {
        return TranslateAvail::Pictures;
    }
    match spoken.filter(|l| !l.trim().is_empty()) {
        Some(lang) if super::lang::is_same_language(lang, target) => TranslateAvail::SameLanguage,
        _ => TranslateAvail::Ready,
    }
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

/// The stream and the cache tag of the subtitle track `id` of the loaded file: an embedded stream is
/// told by its index in the file, an external file by its path, size and modification time.
pub fn resolve_track_source(player: &Player, id: i64) -> Result<(TrackSource, String), String> {
    let media = player.cast_media().map_err(|e| e.to_string())?;
    let stream = media
        .subtitles
        .iter()
        .find(|s| s.id == id)
        .ok_or("the subtitle track is gone")?;
    let source = track_source(stream)?;
    let tag = match &source {
        TrackSource::Embedded { ff_index } => format!("e{ff_index}"),
        TrackSource::Srt(path) | TrackSource::Convert(path) => external_file_tag(path),
    };
    Ok((source, tag))
}

#[cfg(test)]
mod tests;
