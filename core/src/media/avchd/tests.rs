use super::*;
use std::fs;

/// Builds a minimal valid MPLS/MPL binary buffer for the given `(clip_stem_5bytes, duration_secs)` items,
/// each continuing the previous one seamlessly.
pub(crate) fn build_mpl(items: &[(&str, f64)]) -> Vec<u8> {
    let in_ticks: u32 = 27_000;
    let items: Vec<_> = items
        .iter()
        .map(|(clip, dur)| {
            (
                *clip,
                in_ticks,
                in_ticks + (*dur * 45_000.0).round() as u32,
                5,
            )
        })
        .collect();
    build_mpl_with(&items)
}

/// Builds an MPL from `(clip, in_ticks, out_ticks, connection_condition)` items.
pub(crate) fn build_mpl_with(items: &[(&str, u32, u32, u8)]) -> Vec<u8> {
    let playlist_start: u32 = 40;
    let mut play_items = Vec::new();
    for (clip, in_ticks, out_ticks, connection) in items {
        let mut body = Vec::new();
        let mut name = [b'0'; 5];
        let src = clip.as_bytes();
        let n = src.len().min(5);
        name[..n].copy_from_slice(&src[..n]);
        body.extend_from_slice(&name);
        body.extend_from_slice(b"M2TS");
        body.extend_from_slice(&[0x00, *connection]);
        body.push(0x00); // ref_to_STC_id
        body.extend_from_slice(&in_ticks.to_be_bytes());
        body.extend_from_slice(&out_ticks.to_be_bytes());
        body.extend_from_slice(&[0u8; 12]); // UO mask + flags + STN stub
        play_items.extend_from_slice(&(body.len() as u16).to_be_bytes());
        play_items.extend_from_slice(&body);
    }

    let block_len = (6 + play_items.len()) as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"MPLS0100");
    out.extend_from_slice(&playlist_start.to_be_bytes());
    out.extend_from_slice(&0_u32.to_be_bytes()); // PlayListMark_start_address
    out.extend_from_slice(&0_u32.to_be_bytes()); // ExtensionData_start_address
    out.resize(playlist_start as usize, 0);
    out.extend_from_slice(&block_len.to_be_bytes());
    out.extend_from_slice(&0_u16.to_be_bytes()); // reserved
    out.extend_from_slice(&(items.len() as u16).to_be_bytes());
    out.extend_from_slice(&0_u16.to_be_bytes()); // subpaths
    out.extend_from_slice(&play_items);
    out
}

#[test]
fn parses_valid_mpl_and_computes_clip_durations() {
    let bytes = build_mpl(&[("00000", 2.0), ("00001", 3.5)]);
    let items = parse_mpl(&bytes).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].clip, "00000");
    assert!((items[0].duration_secs - 2.0).abs() < 1e-6);
    assert_eq!(items[1].clip, "00001");
    assert!((items[1].duration_secs - 3.5).abs() < 1e-6);
}

#[test]
fn mpl_parser_rejects_truncated_oversized_and_hostile_inputs_without_panicking() {
    let valid = build_mpl(&[("00000", 2.0), ("00001", 3.0)]);
    // Every truncated prefix fails cleanly.
    for len in 0..valid.len() {
        assert_eq!(parse_mpl(&valid[..len]), None, "truncated at {len}");
    }

    // Wrong magic or version.
    let mut bad_magic = valid.clone();
    bad_magic[0..4].copy_from_slice(b"NOPE");
    assert_eq!(parse_mpl(&bad_magic), None);

    let mut bad_ver = valid.clone();
    bad_ver[4..8].copy_from_slice(b"abcd");
    assert_eq!(parse_mpl(&bad_ver), None);

    // PlayList_start_address inside header or out of bounds.
    let mut small_start = valid.clone();
    small_start[8..12].copy_from_slice(&12_u32.to_be_bytes());
    assert_eq!(parse_mpl(&small_start), None);

    let mut huge_start = valid.clone();
    huge_start[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(parse_mpl(&huge_start), None);

    // Overflowing PlayList block length or PlayItem length.
    let mut huge_block = valid.clone();
    huge_block[40..44].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(parse_mpl(&huge_block), None);

    let mut huge_item_count = valid.clone();
    huge_item_count[46..48].copy_from_slice(&u16::MAX.to_be_bytes());
    assert_eq!(parse_mpl(&huge_item_count), None);

    let mut zero_duration = valid.clone();
    let in_bytes: [u8; 4] = zero_duration[52 + 12..52 + 16].try_into().unwrap();
    zero_duration[52 + 16..52 + 20].copy_from_slice(&in_bytes);
    assert_eq!(parse_mpl(&zero_duration), None);

    let mut path_traversal_clip = valid.clone();
    path_traversal_clip[52..57].copy_from_slice(b"../..");
    assert_eq!(parse_mpl(&path_traversal_clip), None);

    // Oversized file on disk is refused before reading into memory.
    let dir = tempfile::tempdir().unwrap();
    let big = dir.path().join("00000.MPL");
    let f = fs::File::create(&big).unwrap();
    f.set_len(MAX_MPL_BYTES as u64 + 1).unwrap();
    assert_eq!(read_mpl(&big), None);
}

#[test]
fn detects_case_insensitive_avchd_layouts_and_excludes_bluray() {
    let dir = tempfile::tempdir().unwrap();
    let bdmv = dir.path().join("private").join("AvChd").join("bdmv");
    let stream = bdmv.join("stream");
    let playlist = bdmv.join("PlayList");
    fs::create_dir_all(&stream).unwrap();
    fs::create_dir_all(&playlist).unwrap();
    fs::write(bdmv.join("index.bdm"), b"INDX0100").unwrap();
    fs::write(stream.join("00000.mts"), b"ts0").unwrap();
    fs::write(stream.join("00001.MTS"), b"ts1").unwrap();
    fs::write(stream.join("00002.mts"), b"ts2").unwrap();
    fs::write(
        playlist.join("00000.mpl"),
        build_mpl(&[("00000", 2.0), ("00001", 3.0)]),
    )
    .unwrap();
    fs::write(playlist.join("00001.MPL"), build_mpl(&[("00002", 4.0)])).unwrap();

    // All standard AVCHD folder levels resolve to the same playlist and split recording.
    for open_at in [
        dir.path().to_path_buf(),
        dir.path().join("private"),
        dir.path().join("private").join("AvChd"),
        bdmv.clone(),
    ] {
        assert!(is_folder(&open_at), "{}", open_at.display());
        let resolved = resolve_folder(&open_at).unwrap();
        assert_eq!(
            resolved.entries,
            vec![stream.join("00000.mts"), stream.join("00002.mts")]
        );
        assert_eq!(resolved.recordings.len(), 1);
        assert_eq!(
            resolved.recordings[0],
            vec![
                (stream.join("00000.mts"), 2.0),
                (stream.join("00001.MTS"), 3.0),
            ]
        );
    }

    // A Blu-ray BDMV folder (.m2ts / .mpls / index.bdmv) is never treated as AVCHD.
    let bluray = tempfile::tempdir().unwrap();
    let br_bdmv = bluray.path().join("BDMV");
    fs::create_dir_all(br_bdmv.join("STREAM")).unwrap();
    fs::create_dir_all(br_bdmv.join("PLAYLIST")).unwrap();
    fs::write(br_bdmv.join("index.bdmv"), b"INDX0200").unwrap();
    fs::write(br_bdmv.join("STREAM").join("00000.m2ts"), b"m2ts").unwrap();
    fs::write(
        br_bdmv.join("PLAYLIST").join("00000.mpls"),
        build_mpl(&[("00000", 2.0)]),
    )
    .unwrap();
    assert!(!is_folder(bluray.path()));
    assert!(!is_folder(&br_bdmv));
    assert!(resolve_folder(&br_bdmv).is_none());
}

#[test]
fn without_a_playlist_clips_are_listed_in_order_and_never_joined() {
    let dir = tempfile::tempdir().unwrap();
    let bdmv = dir.path().join("BDMV");
    let stream = bdmv.join("STREAM");
    fs::create_dir_all(&stream).unwrap();
    fs::write(stream.join("00010.MTS"), b"a").unwrap();
    fs::write(stream.join("00002.MTS"), b"b").unwrap();

    let resolved = resolve_folder(&bdmv).unwrap();
    assert_eq!(
        resolved.entries,
        vec![stream.join("00002.MTS"), stream.join("00010.MTS")]
    );
    assert!(resolved.recordings.is_empty());
}

fn touch_clips(stream: &Path, names: &[&str]) {
    fs::create_dir_all(stream).unwrap();
    for name in names {
        fs::write(stream.join(name), b"clip").unwrap();
    }
}

#[test]
fn a_day_playlist_joins_only_seamless_items_and_keeps_every_clip() {
    let dir = tempfile::tempdir().unwrap();
    let bdmv = dir.path().join("BDMV");
    let stream = bdmv.join("STREAM");
    let playlist = bdmv.join("PLAYLIST");
    touch_clips(
        &stream,
        &[
            "00000.MTS",
            "00001.MTS",
            "00002.MTS",
            "00003.MTS",
            "00004.MTS",
            "00005.MTS",
        ],
    );
    fs::create_dir_all(&playlist).unwrap();
    let (a, b) = (27_000, 27_000 + 90_000);
    // The day's overview lists every recording; the 3-4 pair continues seamlessly, the rest do not.
    fs::write(
        playlist.join("00000.MPL"),
        build_mpl_with(&[
            ("00000", a, b, 1),
            ("00001", a, b, 5),
            ("00002", a, b, 1),
            ("00003", a, b, 1),
            ("00004", a, b, 6),
        ]),
    )
    .unwrap();
    // A later playlist names a clip of the pair alone and one that does not exist.
    fs::write(
        playlist.join("00001.MPL"),
        build_mpl_with(&[("00003", a, b, 1), ("00009", a, b, 5)]),
    )
    .unwrap();

    let resolved = resolve_folder(&bdmv).unwrap();
    let names = |paths: &[PathBuf]| -> Vec<String> {
        paths
            .iter()
            .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
            .collect()
    };
    // Clip 00005 is in no playlist: it is still listed, in folder order.
    assert_eq!(
        names(&resolved.entries),
        ["00000", "00002", "00003", "00005"]
    );
    assert_eq!(resolved.recordings.len(), 2);
    let parts = |r: &Vec<(PathBuf, f64)>| -> Vec<String> {
        names(&r.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>())
    };
    assert_eq!(parts(&resolved.recordings[0]), ["00000", "00001"]);
    assert_eq!(parts(&resolved.recordings[1]), ["00003", "00004"]);
}

#[test]
fn clips_before_the_first_listed_one_keep_their_place() {
    let dir = tempfile::tempdir().unwrap();
    let bdmv = dir.path().join("BDMV");
    touch_clips(&bdmv.join("STREAM"), &["00000.MTS", "00001.MTS"]);
    fs::create_dir_all(bdmv.join("PLAYLIST")).unwrap();
    fs::write(
        bdmv.join("PLAYLIST").join("00000.MPL"),
        build_mpl_with(&[("00001", 27_000, 117_000, 1)]),
    )
    .unwrap();
    let resolved = resolve_folder(&bdmv).unwrap();
    assert_eq!(
        resolved.entries,
        vec![
            bdmv.join("STREAM").join("00000.MTS"),
            bdmv.join("STREAM").join("00001.MTS")
        ]
    );
    assert!(resolved.recordings.is_empty());
}

#[test]
fn a_trimmed_item_is_never_joined() {
    use super::ts::tests::video_packet;
    let dir = tempfile::tempdir().unwrap();
    let bdmv = dir.path().join("BDMV");
    let stream = bdmv.join("STREAM");
    fs::create_dir_all(&stream).unwrap();
    fs::create_dir_all(bdmv.join("PLAYLIST")).unwrap();
    // Video timestamps run from 126000 to 4126000 (90 kHz): 63000..2063000 on the 45 kHz clock.
    let clip: Vec<u8> = [126_000_u64, 130_000, 4_100_000, 4_126_000]
        .into_iter()
        .flat_map(video_packet)
        .collect();
    for name in ["00000.MTS", "00001.MTS", "00002.MTS", "00003.MTS"] {
        fs::write(stream.join(name), &clip).unwrap();
    }
    fs::write(
        bdmv.join("PLAYLIST").join("00000.MPL"),
        build_mpl_with(&[
            ("00000", 63_000, 2_063_000, 1),
            ("00001", 63_000, 2_063_000, 5),
            ("00002", 63_000, 2_063_000, 1),
            // Starts 10 s into the clip: cutting it is not possible, so it stays a row of its own.
            ("00003", 63_000 + 450_000, 2_063_000, 5),
        ]),
    )
    .unwrap();
    let resolved = resolve_folder(&bdmv).unwrap();
    assert_eq!(resolved.entries.len(), 3);
    assert_eq!(resolved.recordings.len(), 1);
    assert_eq!(resolved.recordings[0].len(), 2);
}

#[test]
fn only_a_folder_named_bdmv_is_a_structure() {
    let dir = tempfile::tempdir().unwrap();
    let renamed = dir.path().join("Other");
    touch_clips(&renamed.join("STREAM"), &["00000.MTS"]);
    assert!(!is_folder(&renamed));
    assert!(resolve_stream_dir(&renamed.join("STREAM")).is_none());
    // A real structure below a folder that merely looks like one still wins.
    touch_clips(&dir.path().join("BDMV").join("STREAM"), &["00000.MTS"]);
    assert_eq!(
        resolve_folder(dir.path()).unwrap().entries,
        vec![dir.path().join("BDMV").join("STREAM").join("00000.MTS")]
    );
}
