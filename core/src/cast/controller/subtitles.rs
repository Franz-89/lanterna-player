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
