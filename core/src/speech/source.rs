//! The text a translation starts from: an external subtitle file or a text track of the video, read
//! as SRT cues. ffmpeg converts everything that is not already SRT, as for casting.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::srt::{self, Cue};
use crate::cast::controller::{decode_srt, extract_srt_args, run_capture_cancellable};
use crate::cast::media::{SubCodec, SubtitleStream};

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
        let path = track.external_path.clone().ok_or("the external subtitle has no file name")?;
        return Ok(if track.codec == SubCodec::Srt { TrackSource::Srt(path) } else { TrackSource::Convert(path) });
    }
    Ok(TrackSource::Embedded { ff_index: track.ff_index.ok_or("the subtitle track has no stream index")? })
}

/// Reads the cues of a track. Blocks while ffmpeg converts; call it from a worker thread.
pub fn load_cues(ffmpeg: &Path, media: &Path, source: &TrackSource, timeout: Duration) -> Result<Vec<Cue>, String> {
    load_cues_cancellable(ffmpeg, media, source, timeout, &AtomicBool::new(false))
}

/// What [`load_cues_cancellable`] says when `stop` ended it.
pub const CANCELLED: &str = crate::cast::controller::CANCELLED;

/// Like [`load_cues`]; ffmpeg is killed as soon as `stop` is set and the error is [`CANCELLED`].
pub fn load_cues_cancellable(ffmpeg: &Path, media: &Path, source: &TrackSource, timeout: Duration, stop: &AtomicBool) -> Result<Vec<Cue>, String> {
    let base = |input: &Path| -> Vec<OsString> { ["-nostdin", "-v", "error", "-i"].iter().map(OsString::from).chain([input.as_os_str().to_owned()]).collect() };
    let bytes = match source {
        TrackSource::Srt(path) => decode_srt(&std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?),
        TrackSource::Convert(path) => {
            let mut args = base(path);
            args.extend(["-f", "srt", "pipe:1"].map(OsString::from));
            run_capture_cancellable(ffmpeg, &args, timeout, stop)?
        }
        TrackSource::Embedded { ff_index } => run_capture_cancellable(ffmpeg, &extract_srt_args(media, *ff_index), timeout, stop)?,
    };
    let cues = srt::parse(&String::from_utf8_lossy(&bytes));
    if cues.is_empty() { Err("the subtitle has no text".into()) } else { Ok(cues) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(codec: SubCodec, external_path: Option<&str>, ff_index: Option<i64>) -> SubtitleStream {
        SubtitleStream { id: 1, ff_index, codec, external: external_path.is_some(), external_path: external_path.map(PathBuf::from), default: false }
    }

    #[test]
    fn the_source_follows_the_kind_of_track() {
        assert_eq!(track_source(&stream(SubCodec::Srt, Some("a.srt"), None)), Ok(TrackSource::Srt("a.srt".into())));
        assert_eq!(track_source(&stream(SubCodec::Ass, Some("a.ass"), None)), Ok(TrackSource::Convert("a.ass".into())));
        assert_eq!(track_source(&stream(SubCodec::WebVtt, None, Some(3))), Ok(TrackSource::Embedded { ff_index: 3 }));
        assert!(track_source(&stream(SubCodec::Pgs, None, Some(3))).is_err());
        assert!(track_source(&stream(SubCodec::Srt, None, None)).is_err());
    }

    #[test]
    fn an_external_srt_is_read_with_its_encoding_fixed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.srt");
        std::fs::write(&file, b"\xEF\xBB\xBF1\n00:00:01,000 --> 00:00:02,500\nCiao\n\n").unwrap();
        let cues = load_cues(Path::new("no-ffmpeg"), Path::new("x.mkv"), &TrackSource::Srt(file.clone()), Duration::from_secs(1)).unwrap();
        assert_eq!((cues.len(), cues[0].text.as_str(), cues[0].end), (1, "Ciao", 2.5));
        std::fs::write(&file, b"  \n").unwrap();
        assert!(load_cues(Path::new("no-ffmpeg"), Path::new("x.mkv"), &TrackSource::Srt(file), Duration::from_secs(1)).is_err());
        let missing = load_cues(Path::new("Z:/no/ffmpeg.exe"), Path::new("x.mkv"), &TrackSource::Embedded { ff_index: 2 }, Duration::from_secs(1));
        assert!(missing.unwrap_err().contains("cannot run"));
    }
}
