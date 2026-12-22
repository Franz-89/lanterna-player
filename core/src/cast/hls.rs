//! Keyframe index reading and HLS playlist generation for casting.
//!
//! Reads keyframe presentation timestamps directly from container indexes (MP4/MOV and
//! Matroska/WebM) without decoding video frames, and builds VOD HLS media and multivariant
//! playlists with time-to-segment lookup for seeks.

mod codecs;
mod keyframes;
mod matroska;
mod mp4;
mod playlist;

pub use keyframes::{IndexError, KeyframeIndex, read_keyframes, read_keyframes_reader};
pub use playlist::{
    MediaPlaylist, MultivariantPlaylist, Segment, SegmentMode, StreamVariant, SubtitleRendition,
    rfc6381_codecs, rfc6381_codecs_with_index,
};

#[cfg(test)]
mod tests;
