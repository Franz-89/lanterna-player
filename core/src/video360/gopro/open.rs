//! How the player opens a GoPro MAX file: the same filter graph as the two-track Insta360 and DJI
//! files (both video tracks side by side in one picture, see [`crate::video360::insta360::open`]),
//! with the AAC stereo track as the default audio, never the ambisonic one.

use std::path::Path;

use super::{MaxInfo, inspect};
use crate::video360::insta360::open::{HWDEC_COPY, OpenPlan, mpv_quote};

/// The plan for `path`, `None` unless it is a GoPro MAX file in a supported mode.
pub(crate) fn plan(path: &Path, hardware_decoding: bool) -> Option<OpenPlan> {
    Some(build(path, &inspect(path)?, hardware_decoding))
}

fn build(path: &Path, info: &MaxInfo, hardware_decoding: bool) -> OpenPlan {
    let hwdec = mpv_quote(if hardware_decoding { HWDEC_COPY } else { "no" });
    // Video only: the audio tracks play like those of any file (remembered choice, language,
    // manual selection, external audio); the stereo track is only the default.
    let graph = mpv_quote("[vid1][vid2]hstack[vo]");
    OpenPlan {
        main: path.to_path_buf(),
        options: format!("lavfi-complex={graph},hwdec={hwdec}"),
        missing_twin: false,
        missing_lens: false,
        // The shell sizes the window from this: the shape of an equirectangular 360 picture (2:1,
        // as many pixels around as the faces hold), not that of the 6:1 strip mpv plays.
        merged_size: Some((info.layout.core * 4, info.layout.core * 2)),
        merged: true,
        preview: None,
        default_audio: info.stereo_audio().and_then(|n| i64::try_from(n).ok()),
        eac: Some(info.layout),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video360::gopro::EacLayout;

    fn info(audio: Vec<(u16, bool)>) -> MaxInfo {
        MaxInfo {
            layout: EacLayout::for_track((4096, 1344)).unwrap(),
            audio,
        }
    }

    #[test]
    fn merges_both_tracks_and_plays_the_stereo_audio() {
        let p = build(Path::new("a.360"), &info(vec![(2, false), (4, true)]), true);
        assert_eq!(p.merged_size, Some((5248, 2624)));
        assert!(p.merged && p.preview.is_none() && !p.missing_twin && !p.missing_lens);
        assert!(p.options.contains("[vid1][vid2]hstack[vo]") && !p.options.contains("aid"));
        assert!(p.default_audio == Some(1) && p.eac == Some(info(vec![]).layout));
        assert!(p.options.contains("d3d12va-copy"));
    }

    #[test]
    fn picks_the_stereo_track_wherever_it_is() {
        let p = build(
            Path::new("a.360"),
            &info(vec![(4, true), (2, false)]),
            false,
        );
        assert_eq!(p.default_audio, Some(2));
        assert!(p.options.contains("%2%no"));
    }

    #[test]
    fn without_audio_the_graph_has_no_audio_branch() {
        let p = build(Path::new("a.360"), &info(vec![]), true);
        assert!(!p.options.contains("aid") && p.default_audio.is_none());
    }
}
