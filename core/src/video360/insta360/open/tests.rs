use super::*;

fn track(w: u32, h: u32) -> VideoTrack {
    VideoTrack {
        width: w,
        height: h,
    }
}

fn info(layout: Layout, video: Vec<VideoTrack>, has_audio: bool) -> InsvInfo {
    InsvInfo {
        layout,
        trailer: None,
        video_tracks: video,
        has_audio,
    }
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
    let p = build(
        Path::new("D:/cam/VID_1_00_001.insv"),
        &i,
        true,
        None,
        same_size,
    )
    .unwrap();
    assert_eq!(p.main, PathBuf::from("D:/cam/VID_1_00_001.insv"));
    assert_eq!(
        p.options,
        "external-files-append=%24%D:/cam/VID_1_10_001.insv,lavfi-complex=%38%[vid1][vid2]hstack[vo];[aid1]anull[ao],hwdec=%27%d3d12va-copy,auto-copy-safe"
    );
    assert_eq!(
        (p.missing_twin, p.merged, p.merged_size),
        (false, true, Some((5760, 2880)))
    );
}

#[test]
fn opening_the_second_file_of_a_pair_loads_the_first_with_the_opened_one_as_twin() {
    // The `_10_` file has no audio, the `_00_` file (read as the other file) has: the graph uses the latter.
    let i = info(pair(true), vec![track(2880, 2880)], false);
    let mut read = Vec::new();
    let p = build(Path::new("D:/cam/VID_1_10_001.insv"), &i, true, None, |t| {
        read.push(t.to_path_buf());
        Some(info(pair(true), vec![track(2880, 2880)], true))
    })
    .unwrap();
    assert_eq!(p.main, PathBuf::from("D:/cam/VID_1_00_001.insv"));
    assert!(
        p.options
            .starts_with("external-files-append=%24%D:/cam/VID_1_10_001.insv,")
    );
    assert!(p.options.contains("[aid1]anull[ao]"), "{}", p.options);
    // Only the file that was not opened is read again.
    assert_eq!(read, vec![PathBuf::from("D:/cam/VID_1_00_001.insv")]);
}

#[test]
fn hardware_decoding_off_keeps_software_decoding_for_merged_files() {
    let i = info(pair(true), vec![track(2880, 2880)], true);
    let p = build(
        Path::new("D:/cam/VID_1_00_001.insv"),
        &i,
        false,
        None,
        same_size,
    )
    .unwrap();
    assert!(p.options.ends_with(",hwdec=%2%no"), "{}", p.options);
}

#[test]
fn a_file_without_audio_has_a_graph_without_the_audio_part() {
    let i = info(pair(true), vec![track(2880, 2880)], false);
    let p = build(
        Path::new("D:/cam/VID_1_00_001.insv"),
        &i,
        true,
        None,
        same_size,
    )
    .unwrap();
    assert!(
        p.options
            .contains("lavfi-complex=%22%[vid1][vid2]hstack[vo],"),
        "{}",
        p.options
    );
    assert!(!p.options.contains("aid1"));
}

#[test]
fn two_tracks_in_one_file_are_merged_without_external_files() {
    let i = info(
        Layout::TwoTracks,
        vec![track(3840, 3840), track(3840, 3840)],
        true,
    );
    let p = build(
        Path::new("D:/cam/VID_2_00_005.insv"),
        &i,
        true,
        None,
        same_size,
    )
    .unwrap();
    assert_eq!(p.main, PathBuf::from("D:/cam/VID_2_00_005.insv"));
    assert_eq!(
        p.options,
        "lavfi-complex=%38%[vid1][vid2]hstack[vo];[aid1]anull[ao],hwdec=%27%d3d12va-copy,auto-copy-safe"
    );
    assert_eq!(p.merged_size, Some((7680, 3840)));
}

#[test]
fn a_missing_twin_pads_the_picture_so_the_second_lens_area_is_black() {
    let i = info(pair(false), vec![track(2880, 2880)], true);
    let p = build(
        Path::new("D:/cam/VID_1_00_001.insv"),
        &i,
        true,
        None,
        same_size,
    )
    .unwrap();
    assert_eq!(
        p.options,
        "lavfi-complex=%37%[vid1]pad=iw*2:ih[vo];[aid1]anull[ao],hwdec=%27%d3d12va-copy,auto-copy-safe"
    );
    assert!(p.missing_twin && p.merged);
    assert_eq!(p.merged_size, Some((5760, 2880)));
}

#[test]
fn a_side_by_side_preview_needs_no_options() {
    let i = info(Layout::SideBySide, vec![track(736, 368)], true);
    let p = build(
        Path::new("D:/cam/LRV_1_11_001.insv"),
        &i,
        true,
        None,
        same_size,
    )
    .unwrap();
    assert_eq!(p.options, "");
    assert_eq!(
        (p.merged, p.missing_twin, p.merged_size),
        (false, false, None)
    );
}

#[test]
fn a_pair_whose_other_file_cannot_be_used_falls_back_to_one_lens_and_a_black_half() {
    let pad = "lavfi-complex=%37%[vid1]pad=iw*2:ih[vo];[aid1]anull[ao],hwdec=%27%d3d12va-copy,auto-copy-safe";
    let i = info(pair(true), vec![track(2880, 2880)], true);
    for other in [
        Some(info(pair(true), vec![track(3072, 3072)], true)),
        Some(info(pair(true), vec![], true)),
        None,
    ] {
        let p = build(
            Path::new("D:/cam/VID_1_00_001.insv"),
            &i,
            true,
            None,
            |_| other,
        )
        .unwrap();
        assert_eq!(
            (p.options.as_str(), p.missing_twin, p.merged, p.merged_size),
            (pad, true, true, Some((5760, 2880)))
        );
    }
    let two = info(
        Layout::TwoTracks,
        vec![track(3840, 3840), track(1920, 1920)],
        true,
    );
    let p = build(Path::new("D:/cam/x.insv"), &two, true, None, same_size).unwrap();
    assert_eq!(
        (p.missing_twin, p.missing_lens, p.merged_size),
        (false, true, Some((7680, 3840))),
        "one file: no twin to name"
    );
    // Two usable tracks, or a pair, never report a missing lens.
    let ok = info(
        Layout::TwoTracks,
        vec![track(3840, 3840), track(3840, 3840)],
        true,
    );
    assert!(
        !build(Path::new("D:/cam/x.insv"), &ok, true, None, same_size)
            .unwrap()
            .missing_lens
    );
    let one = info(Layout::TwoTracks, vec![track(3840, 3840)], true);
    assert!(
        build(Path::new("D:/cam/x.insv"), &one, true, None, same_size)
            .unwrap()
            .missing_lens
    );
    assert!(
        !build(
            Path::new("D:/cam/VID_1_00_001.insv"),
            &i,
            true,
            None,
            |_| None
        )
        .unwrap()
        .missing_lens
    );
    let none = info(Layout::TwoTracks, vec![], true);
    assert_eq!(
        build(Path::new("D:/cam/x.insv"), &none, true, None, same_size),
        None
    );
}

#[test]
fn an_opened_second_lens_file_with_an_unusable_pair_plays_the_00_file_and_its_audio() {
    let opened_info = info(pair(true), vec![track(2880, 2880)], false);
    let p = build(
        Path::new("D:/cam/VID_1_10_001.insv"),
        &opened_info,
        true,
        None,
        |_| Some(info(pair(true), vec![track(3072, 3072)], true)),
    )
    .unwrap();
    assert_eq!(p.main, PathBuf::from("D:/cam/VID_1_00_001.insv"));
    assert!(p.options.contains("[aid1]anull[ao]") && p.missing_twin);
    assert_eq!(
        p.merged_size,
        Some((6144, 3072)),
        "the size of the file that plays"
    );
    let q = build(
        Path::new("D:/cam/VID_1_10_001.insv"),
        &opened_info,
        true,
        None,
        |_| None,
    )
    .unwrap();
    assert_eq!(q.main, PathBuf::from("D:/cam/VID_1_10_001.insv"));
    assert!(!q.options.contains("aid1"));
}

#[test]
fn files_that_are_not_insta360_get_no_plan() {
    assert_eq!(plan(Path::new("movie.mp4"), true, false, None), None);
    assert_eq!(plan(Path::new("missing.insv"), true, false, None), None);
}
