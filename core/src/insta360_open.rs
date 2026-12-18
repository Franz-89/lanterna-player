//! How the player opens an Insta360 file: which file mpv loads and the per-file options that
//! merge both lenses into one picture for the dual-fisheye 360 view.
//!
//! The options go through `loadfile <path> replace -1 <options>`, so mpv drops them by itself
//! when the next file starts.
//!
//! | Layout | file loaded | options |
//! |---|---|---|
//! | pair, twin on disk | the `_00_` file | `external-files-append` (the other file; unlike `external-files` it does not split the path at `;`), `lavfi-complex` (`hstack` of both videos, audio of the first file), `hwdec` copy variant |
//! | pair, twin missing | the file | `lavfi-complex` that pads the picture to twice its width (the empty half stays black), `hwdec` copy variant |
//! | two tracks | the file | `lavfi-complex` (`hstack` of both video tracks), `hwdec` copy variant |
//! | side by side (LRV) | the file | none: the picture already holds both circles |
//!
//! Hardware frames cannot enter a lavfi graph, so these files use mpv's copy-back hardware
//! decoding when the user has hardware decoding on, and software decoding when it is off.

use std::path::{Path, PathBuf};

use crate::insta360::{self, InsvInfo, Layout};

/// hwdec value for a file whose frames go through a filter graph and the user wants hardware decoding.
const HWDEC_COPY: &str = "auto-copy-safe";

/// The two lens images side by side: the audio of the first file is the only audio.
const GRAPH_TWO_VIDEOS: &str = "[vid1][vid2]hstack[vo]";
/// One lens image on the left, black on the right.
const GRAPH_ONE_VIDEO: &str = "[vid1]pad=iw*2:ih[vo]";
const GRAPH_AUDIO: &str = ";[aid1]anull[ao]";

/// What to load for an Insta360 file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OpenPlan {
    /// The file mpv loads. For a pair this is always the `_00_` file (it carries the trailer and
    /// the audio), even when the user opened the `_10_` file.
    pub main: PathBuf,
    /// The `loadfile` options string (empty for none).
    pub options: String,
    /// A pair whose other file is not on disk: only one lens is shown.
    pub missing_twin: bool,
    /// Size of the picture mpv plays after the graph, when the graph changes it.
    pub merged_size: Option<(u32, u32)>,
    /// The picture comes out of a filter graph (the audio track list of the twin is hidden).
    pub merged: bool,
}

/// Quotes a value for mpv's option parser (`%N%value`, N = length in bytes), so commas, `;`,
/// brackets, `=` and paths need no escaping.
pub(crate) fn mpv_quote(value: &str) -> String {
    format!("%{}%{}", value.len(), value)
}

/// The plan for `path`, decided before the file is loaded. `None` for files that are not Insta360
/// files (they load with no options at all) and for anything that cannot be read.
pub(crate) fn plan(path: &Path, hardware_decoding: bool) -> Option<OpenPlan> {
    if !insta360::is_insta360_name(path) {
        return None;
    }
    let info = insta360::inspect(path)?;
    build(path, &info, hardware_decoding, |twin| insta360::inspect(twin).map(|i| i.video_tracks))
}

/// [`plan`] on an already inspected file; `twin_tracks` reads the video tracks of the other file of a pair.
fn build(
    opened: &Path,
    info: &InsvInfo,
    hardware_decoding: bool,
    twin_tracks: impl FnOnce(&Path) -> Option<Vec<insta360::VideoTrack>>,
) -> Option<OpenPlan> {
    let hwdec = if hardware_decoding { HWDEC_COPY } else { "no" };
    let audio = if info.has_audio { GRAPH_AUDIO } else { "" };
    let graph = |video: &str| format!("lavfi-complex={},hwdec={hwdec}", mpv_quote(&format!("{video}{audio}")));
    let first = info.video_tracks.first()?;
    match &info.layout {
        Layout::SideBySide => Some(OpenPlan { main: opened.to_path_buf(), options: String::new(), missing_twin: false, merged_size: None, merged: false }),
        Layout::TwoTracks => {
            let second = info.video_tracks.get(1)?;
            if (first.width, first.height) != (second.width, second.height) {
                return None;
            }
            Some(OpenPlan {
                main: opened.to_path_buf(),
                options: graph(GRAPH_TWO_VIDEOS),
                missing_twin: false,
                merged_size: Some((first.width * 2, first.height)),
                merged: true,
            })
        }
        Layout::PairOfFiles { primary, twin: Some(twin) } => {
            // The lens images must have the same size or the graph cannot join them.
            let other = twin_tracks(if twin == opened { primary } else { twin })?;
            let (a, b) = (first, other.first()?);
            if (a.width, a.height) != (b.width, b.height) {
                return None;
            }
            Some(OpenPlan {
                main: primary.clone(),
                options: format!("external-files-append={},{}", mpv_quote(&twin.to_string_lossy()), graph(GRAPH_TWO_VIDEOS)),
                missing_twin: false,
                merged_size: Some((first.width * 2, first.height)),
                merged: true,
            })
        }
        Layout::PairOfFiles { primary, twin: None } => Some(OpenPlan {
            main: primary.clone(),
            options: graph(GRAPH_ONE_VIDEO),
            missing_twin: true,
            merged_size: Some((first.width * 2, first.height)),
            merged: true,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::insta360::VideoTrack;

    fn track(w: u32, h: u32) -> VideoTrack {
        VideoTrack { width: w, height: h }
    }

    fn info(layout: Layout, video: Vec<VideoTrack>, has_audio: bool) -> InsvInfo {
        InsvInfo { layout, trailer: None, video_tracks: video, has_audio }
    }

    fn pair(twin: bool) -> Layout {
        Layout::PairOfFiles {
            primary: PathBuf::from("D:/cam/VID_1_00_001.insv"),
            twin: twin.then(|| PathBuf::from("D:/cam/VID_1_10_001.insv")),
        }
    }

    fn same_size(_: &Path) -> Option<Vec<VideoTrack>> {
        Some(vec![track(2880, 2880)])
    }

    #[test]
    fn mpv_quote_prefixes_the_byte_length() {
        assert_eq!(mpv_quote("a,b"), "%3%a,b");
        assert_eq!(mpv_quote(""), "%0%");
        // Two bytes for the accented letter: the length is in bytes, not characters.
        assert_eq!(mpv_quote("\u{e8}x"), "%3%\u{e8}x");
        assert_eq!(mpv_quote("[a]b=c;d"), "%8%[a]b=c;d");
    }

    #[test]
    fn a_pair_merges_both_files_with_the_audio_of_the_first() {
        let i = info(pair(true), vec![track(2880, 2880)], true);
        let p = build(Path::new("D:/cam/VID_1_00_001.insv"), &i, true, same_size).unwrap();
        assert_eq!(p.main, PathBuf::from("D:/cam/VID_1_00_001.insv"));
        assert_eq!(
            p.options,
            "external-files-append=%24%D:/cam/VID_1_10_001.insv,lavfi-complex=%38%[vid1][vid2]hstack[vo];[aid1]anull[ao],hwdec=auto-copy-safe"
        );
        assert_eq!((p.missing_twin, p.merged, p.merged_size), (false, true, Some((5760, 2880))));
    }

    #[test]
    fn opening_the_second_file_of_a_pair_loads_the_first_with_the_opened_one_as_twin() {
        let i = info(
            Layout::PairOfFiles { primary: PathBuf::from("D:/cam/VID_1_00_001.insv"), twin: Some(PathBuf::from("D:/cam/VID_1_10_001.insv")) },
            vec![track(2880, 2880)],
            true,
        );
        let mut read = Vec::new();
        let p = build(Path::new("D:/cam/VID_1_10_001.insv"), &i, true, |t| {
            read.push(t.to_path_buf());
            Some(vec![track(2880, 2880)])
        })
        .unwrap();
        assert_eq!(p.main, PathBuf::from("D:/cam/VID_1_00_001.insv"));
        assert!(p.options.starts_with("external-files-append=%24%D:/cam/VID_1_10_001.insv,"));
        // The size of the file that was not opened is the one checked.
        assert_eq!(read, vec![PathBuf::from("D:/cam/VID_1_00_001.insv")]);
    }

    #[test]
    fn hardware_decoding_off_keeps_software_decoding_for_merged_files() {
        let i = info(pair(true), vec![track(2880, 2880)], true);
        let p = build(Path::new("D:/cam/VID_1_00_001.insv"), &i, false, same_size).unwrap();
        assert!(p.options.ends_with(",hwdec=no"), "{}", p.options);
    }

    #[test]
    fn a_file_without_audio_has_a_graph_without_the_audio_part() {
        let i = info(pair(true), vec![track(2880, 2880)], false);
        let p = build(Path::new("D:/cam/VID_1_00_001.insv"), &i, true, same_size).unwrap();
        assert!(p.options.contains("lavfi-complex=%22%[vid1][vid2]hstack[vo],"), "{}", p.options);
        assert!(!p.options.contains("aid1"));
    }

    #[test]
    fn two_tracks_in_one_file_are_merged_without_external_files() {
        let i = info(Layout::TwoTracks, vec![track(3840, 3840), track(3840, 3840)], true);
        let p = build(Path::new("D:/cam/VID_2_00_005.insv"), &i, true, same_size).unwrap();
        assert_eq!(p.main, PathBuf::from("D:/cam/VID_2_00_005.insv"));
        assert_eq!(p.options, "lavfi-complex=%38%[vid1][vid2]hstack[vo];[aid1]anull[ao],hwdec=auto-copy-safe");
        assert_eq!(p.merged_size, Some((7680, 3840)));
    }

    #[test]
    fn a_missing_twin_pads_the_picture_so_the_second_lens_area_is_black() {
        let i = info(pair(false), vec![track(2880, 2880)], true);
        let p = build(Path::new("D:/cam/VID_1_00_001.insv"), &i, true, same_size).unwrap();
        assert_eq!(p.options, "lavfi-complex=%37%[vid1]pad=iw*2:ih[vo];[aid1]anull[ao],hwdec=auto-copy-safe");
        assert!(p.missing_twin && p.merged);
        assert_eq!(p.merged_size, Some((5760, 2880)));
    }

    #[test]
    fn a_side_by_side_preview_needs_no_options() {
        let i = info(Layout::SideBySide, vec![track(736, 368)], true);
        let p = build(Path::new("D:/cam/LRV_1_11_001.insv"), &i, true, same_size).unwrap();
        assert_eq!(p.options, "");
        assert_eq!((p.merged, p.missing_twin, p.merged_size), (false, false, None));
    }

    #[test]
    fn lens_images_of_different_sizes_are_not_merged() {
        let i = info(pair(true), vec![track(2880, 2880)], true);
        assert_eq!(build(Path::new("D:/cam/VID_1_00_001.insv"), &i, true, |_| Some(vec![track(3072, 3072)])), None);
        assert_eq!(build(Path::new("D:/cam/VID_1_00_001.insv"), &i, true, |_| None), None);
        let two = info(Layout::TwoTracks, vec![track(3840, 3840), track(1920, 1920)], true);
        assert_eq!(build(Path::new("D:/cam/x.insv"), &two, true, same_size), None);
        let none = info(Layout::TwoTracks, vec![], true);
        assert_eq!(build(Path::new("D:/cam/x.insv"), &none, true, same_size), None);
    }

    #[test]
    fn files_that_are_not_insta360_get_no_plan() {
        assert_eq!(plan(Path::new("movie.mp4"), true), None);
        assert_eq!(plan(Path::new("missing.insv"), true), None);
    }
}
