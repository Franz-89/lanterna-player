//! How the lenses of an original of a 360° camera lie in its file or files.

use std::fs;
use std::path::{Path, PathBuf};

use super::{AudioFacts, bitrate_left};
use crate::cast::media::CastMedia;
use crate::video360::insta360::{self, Layout, VideoTrack};

/// What an original of a 360° camera holds, for unrolling it into a sphere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Camera {
    Lenses(Lenses),
    /// The file of the other lens is not there.
    OneLens,
    /// The two lens pictures differ in size, or the other file cannot be read.
    Unfit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lenses {
    pub lie: Lie,
    /// Width and height of one lens picture.
    pub size: (u32, u32),
    /// Of every file that holds a lens.
    pub bytes: u64,
    /// Bits a second of both lens pictures together; `None` when the duration is a guess.
    pub bitrate: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lie {
    /// One file each: that of the first lens, then that of the second.
    Files([PathBuf; 2]),
    /// Two video tracks of one file.
    Tracks,
    /// Both circles in one picture.
    SideBySide,
}

/// `None` for a file that is no original of a camera, or one that is not understood.
pub(super) fn camera(
    path: &Path,
    media: &CastMedia,
    audio: &[AudioFacts],
    bytes: u64,
) -> Option<Camera> {
    let info = insta360::inspect(path)?;
    let first = info.video_tracks.first()?;
    let both = |track: &VideoTrack| {
        (track.width == track.height.checked_mul(2)?).then_some((track.width / 2, track.height))
    };
    let mut total = bytes;
    let (lie, size) = match &info.layout {
        Layout::TwoTracks => match info.video_tracks.get(1) {
            Some(second) if second == first => (Lie::Tracks, (first.width, first.height)),
            _ => return Some(Camera::Unfit),
        },
        Layout::PairOfFiles {
            primary,
            twin: Some(twin),
        } => {
            let other = if primary == path { twin } else { primary };
            let second = insta360::inspect(other);
            if second.and_then(|info| info.video_tracks.first().cloned()) != Some(first.clone()) {
                return Some(Camera::Unfit);
            }
            total = total.saturating_add(fs::metadata(other).ok()?.len());
            let files = Lie::Files([primary.clone(), twin.clone()]);
            (files, (first.width, first.height))
        }
        // Some modes of a camera that names its files as a pair write one picture of both.
        Layout::PairOfFiles { twin: None, .. } => match both(first) {
            Some(size) => (Lie::SideBySide, size),
            None => return Some(Camera::OneLens),
        },
        Layout::SideBySide => (Lie::SideBySide, both(first)?),
    };
    // 4:2:0 takes even sides only.
    if size.0 < 2 || size.1 < 2 || size.0 % 2 != 0 || size.1 % 2 != 0 || size.0 > 1 << 14 {
        return None;
    }
    Some(Camera::Lenses(Lenses {
        lie,
        size,
        bytes: total,
        bitrate: bitrate_left(media, audio, total),
    }))
}
