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
//!
//! The copy-back API matters on Windows. Measured on the development PC (Radeon RX 6700 XT, libmpv
//! 0.42, X5 file with two HEVC 3840² tracks at 25 fps, `hstack` of both): with `d3d11va-copy`
//! (what `auto-copy-safe` picks) playback holds 1.0x for 3 to 16 s and then settles at about 0.4x,
//! even with `vo=null`; with `d3d12va-copy` it holds 1.00x over the whole file with no dropped
//! frames (`dxva2-copy` too). FFmpeg on its own decodes, copies and stacks the same file at 1.37x
//! with either API, so the slowdown is in libmpv's `d3d11va-copy` path, not in the copy itself.
//! Smaller pairs (X3, ONE RS, ONE X2) play at 1.00x with both. A system without D3D12 video
//! decoding (and macOS, which has no such API) falls through to `auto-copy-safe`.

use std::path::{Path, PathBuf};

use crate::insta360::{self, InsvInfo, Layout, VideoTrack};

/// hwdec value for a file whose frames go through a filter graph and the user wants hardware decoding:
/// D3D12 copy-back first (see the module notes), then mpv's own choice. mpv skips names it does not
/// know or cannot open and tries the next one.
const HWDEC_COPY: &str = "d3d12va-copy,auto-copy-safe";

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
    /// A pair whose other file is not on disk or cannot be used: only one lens is shown. False for
    /// a single file, which has no other file to name.
    pub missing_twin: bool,
    /// A file with two video tracks whose second track cannot be used: only the first lens is
    /// shown, with a black half. False for everything else (a missing twin file is `missing_twin`).
    pub missing_lens: bool,
    /// Size of the picture mpv plays after the graph, when the graph changes it.
    pub merged_size: Option<(u32, u32)>,
    /// The picture comes out of a filter graph (the audio track list of the twin is hidden).
    pub merged: bool,
    /// The LRV preview that sits next to a merged file and is fit to stand in for it, found when the
    /// plan is made (so the speed check does not read the disk). `None` for any other file.
    pub preview: Option<PathBuf>,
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
    let mut plan = build(path, &info, hardware_decoding, insta360::inspect)?;
    if plan.merged {
        plan.preview = preview_of(&plan.main);
    }
    Some(plan)
}

/// The LRV preview of `main` when there is one on disk and it is one picture with both circles.
fn preview_of(main: &Path) -> Option<PathBuf> {
    let lrv = insta360::lrv_of(main)?;
    let info = insta360::inspect(&lrv)?;
    (info.layout == Layout::SideBySide && !info.video_tracks.is_empty()).then_some(lrv)
}

/// [`plan`] on an already inspected file; `inspect_other` reads the other file of a pair.
fn build(
    opened: &Path,
    info: &InsvInfo,
    hardware_decoding: bool,
    inspect_other: impl FnOnce(&Path) -> Option<InsvInfo>,
) -> Option<OpenPlan> {
    // Quoted: the list has a comma, which would end the option in the `loadfile` options string.
    let hwdec = mpv_quote(if hardware_decoding { HWDEC_COPY } else { "no" });
    let first = info.video_tracks.first()?;
    // One lens image and a black half: also the picture for a pair whose other file cannot be
    // used, so the lens geometry of the 360 view still matches the frame.
    // `lens` is the size of the lens image of the file that plays.
    let one_lens = |main: &Path, lens: &VideoTrack, has_audio: bool, missing_twin: bool, missing_lens: bool| {
        let audio = if has_audio { GRAPH_AUDIO } else { "" };
        OpenPlan {
            main: main.to_path_buf(),
            options: format!("lavfi-complex={},hwdec={hwdec}", mpv_quote(&format!("{GRAPH_ONE_VIDEO}{audio}"))),
            missing_twin,
            missing_lens,
            merged_size: Some((lens.width * 2, lens.height)),
            merged: true,
            preview: None,
        }
    };
    let two_lenses = |main: &Path, external: Option<&Path>, has_audio: bool| {
        let audio = if has_audio { GRAPH_AUDIO } else { "" };
        let graph = format!("lavfi-complex={},hwdec={hwdec}", mpv_quote(&format!("{GRAPH_TWO_VIDEOS}{audio}")));
        let options = match external {
            Some(e) => format!("external-files-append={},{graph}", mpv_quote(&e.to_string_lossy())),
            None => graph,
        };
        OpenPlan {
            main: main.to_path_buf(),
            options,
            missing_twin: false,
            missing_lens: false,
            merged_size: Some((first.width * 2, first.height)),
            merged: true,
            preview: None,
        }
    };
    match &info.layout {
        Layout::SideBySide => Some(OpenPlan {
            main: opened.to_path_buf(),
            options: String::new(),
            missing_twin: false,
            missing_lens: false,
            merged_size: None,
            merged: false,
            preview: None,
        }),
        Layout::TwoTracks => match info.video_tracks.get(1) {
            Some(second) if (first.width, first.height) == (second.width, second.height) => {
                Some(two_lenses(opened, None, info.has_audio))
            }
            // The second track is in the same file: there is no other file to name.
            _ => Some(one_lens(opened, first, info.has_audio, false, true)),
        },
        Layout::PairOfFiles { primary, twin: Some(twin) } => {
            // The graph reads the audio of the `_00_` file (the main one), which is not the opened file
            // when the user opened the `_10_` file.
            let opened_is_main = primary == opened;
            let other_path = if opened_is_main { twin } else { primary };
            let other = inspect_other(other_path);
            let main_audio = if opened_is_main { info.has_audio } else { other.as_ref().is_some_and(|o| o.has_audio) };
            let same_size = other
                .as_ref()
                .and_then(|o| o.video_tracks.first())
                .is_some_and(|b| (b.width, b.height) == (first.width, first.height));
            if same_size {
                Some(two_lenses(primary, Some(twin), main_audio))
            } else {
                // Unreadable twin or lens images of different sizes: show one lens. The `_00_` file is the
                // identity of the pair, so it is the one played when it can be read; its audio decides the graph.
                let primary_lens = if opened_is_main { Some(first) } else { other.as_ref().and_then(|o| o.video_tracks.first()) };
                match primary_lens {
                    Some(lens) => Some(one_lens(primary, lens, main_audio, true, false)),
                    None => Some(one_lens(opened, first, info.has_audio, true, false)),
                }
            }
        }
        Layout::PairOfFiles { primary, twin: None } => Some(one_lens(primary, first, info.has_audio, true, false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn same_size(_: &Path) -> Option<InsvInfo> {
        Some(info(pair(true), vec![track(2880, 2880)], true))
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
            "external-files-append=%24%D:/cam/VID_1_10_001.insv,lavfi-complex=%38%[vid1][vid2]hstack[vo];[aid1]anull[ao],hwdec=%27%d3d12va-copy,auto-copy-safe"
        );
        assert_eq!((p.missing_twin, p.merged, p.merged_size), (false, true, Some((5760, 2880))));
    }

    #[test]
    fn opening_the_second_file_of_a_pair_loads_the_first_with_the_opened_one_as_twin() {
        // The `_10_` file has no audio, the `_00_` file (read as the other file) has: the graph uses the latter.
        let i = info(pair(true), vec![track(2880, 2880)], false);
        let mut read = Vec::new();
        let p = build(Path::new("D:/cam/VID_1_10_001.insv"), &i, true, |t| {
            read.push(t.to_path_buf());
            Some(info(pair(true), vec![track(2880, 2880)], true))
        })
        .unwrap();
        assert_eq!(p.main, PathBuf::from("D:/cam/VID_1_00_001.insv"));
        assert!(p.options.starts_with("external-files-append=%24%D:/cam/VID_1_10_001.insv,"));
        assert!(p.options.contains("[aid1]anull[ao]"), "{}", p.options);
        // Only the file that was not opened is read again.
        assert_eq!(read, vec![PathBuf::from("D:/cam/VID_1_00_001.insv")]);
    }

    #[test]
    fn hardware_decoding_off_keeps_software_decoding_for_merged_files() {
        let i = info(pair(true), vec![track(2880, 2880)], true);
        let p = build(Path::new("D:/cam/VID_1_00_001.insv"), &i, false, same_size).unwrap();
        assert!(p.options.ends_with(",hwdec=%2%no"), "{}", p.options);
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
        assert_eq!(p.options, "lavfi-complex=%38%[vid1][vid2]hstack[vo];[aid1]anull[ao],hwdec=%27%d3d12va-copy,auto-copy-safe");
        assert_eq!(p.merged_size, Some((7680, 3840)));
    }

    #[test]
    fn a_missing_twin_pads_the_picture_so_the_second_lens_area_is_black() {
        let i = info(pair(false), vec![track(2880, 2880)], true);
        let p = build(Path::new("D:/cam/VID_1_00_001.insv"), &i, true, same_size).unwrap();
        assert_eq!(p.options, "lavfi-complex=%37%[vid1]pad=iw*2:ih[vo];[aid1]anull[ao],hwdec=%27%d3d12va-copy,auto-copy-safe");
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
    fn a_pair_whose_other_file_cannot_be_used_falls_back_to_one_lens_and_a_black_half() {
        let pad = "lavfi-complex=%37%[vid1]pad=iw*2:ih[vo];[aid1]anull[ao],hwdec=%27%d3d12va-copy,auto-copy-safe";
        let i = info(pair(true), vec![track(2880, 2880)], true);
        for other in [Some(info(pair(true), vec![track(3072, 3072)], true)), Some(info(pair(true), vec![], true)), None] {
            let p = build(Path::new("D:/cam/VID_1_00_001.insv"), &i, true, |_| other).unwrap();
            assert_eq!((p.options.as_str(), p.missing_twin, p.merged, p.merged_size), (pad, true, true, Some((5760, 2880))));
        }
        let two = info(Layout::TwoTracks, vec![track(3840, 3840), track(1920, 1920)], true);
        let p = build(Path::new("D:/cam/x.insv"), &two, true, same_size).unwrap();
        assert_eq!((p.missing_twin, p.missing_lens, p.merged_size), (false, true, Some((7680, 3840))), "one file: no twin to name");
        // Two usable tracks, or a pair, never report a missing lens.
        let ok = info(Layout::TwoTracks, vec![track(3840, 3840), track(3840, 3840)], true);
        assert!(!build(Path::new("D:/cam/x.insv"), &ok, true, same_size).unwrap().missing_lens);
        let one = info(Layout::TwoTracks, vec![track(3840, 3840)], true);
        assert!(build(Path::new("D:/cam/x.insv"), &one, true, same_size).unwrap().missing_lens);
        assert!(!build(Path::new("D:/cam/VID_1_00_001.insv"), &i, true, |_| None).unwrap().missing_lens);
        let none = info(Layout::TwoTracks, vec![], true);
        assert_eq!(build(Path::new("D:/cam/x.insv"), &none, true, same_size), None);
    }

    #[test]
    fn an_opened_second_lens_file_with_an_unusable_pair_plays_the_00_file_and_its_audio() {
        let opened_info = info(pair(true), vec![track(2880, 2880)], false);
        let p = build(Path::new("D:/cam/VID_1_10_001.insv"), &opened_info, true, |_| {
            Some(info(pair(true), vec![track(3072, 3072)], true))
        })
        .unwrap();
        assert_eq!(p.main, PathBuf::from("D:/cam/VID_1_00_001.insv"));
        assert!(p.options.contains("[aid1]anull[ao]") && p.missing_twin);
        assert_eq!(p.merged_size, Some((6144, 3072)), "the size of the file that plays");
        let q = build(Path::new("D:/cam/VID_1_10_001.insv"), &opened_info, true, |_| None).unwrap();
        assert_eq!(q.main, PathBuf::from("D:/cam/VID_1_10_001.insv"));
        assert!(!q.options.contains("aid1"));
    }

    #[test]
    fn files_that_are_not_insta360_get_no_plan() {
        assert_eq!(plan(Path::new("movie.mp4"), true), None);
        assert_eq!(plan(Path::new("missing.insv"), true), None);
    }
}
