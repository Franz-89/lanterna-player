use super::*;

fn touch(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, b"x").unwrap();
    p
}

#[test]
fn natural_order() {
    assert_eq!(natural_cmp("ep2.mkv", "ep10.mkv"), Ordering::Less);
    assert_eq!(natural_cmp("EP2", "ep2"), Ordering::Equal);
    assert_eq!(natural_cmp("a01", "a1"), Ordering::Equal);
    assert_eq!(natural_cmp("a", "ab"), Ordering::Less);
    assert_eq!(
        natural_cmp("file99999999999999999999", "file100000000000000000000"),
        Ordering::Less
    );
}

#[test]
fn the_two_files_of_an_insta360_pair_are_one_playlist_entry() {
    let dir = tempfile::tempdir().unwrap();
    let [a0, a1, b0, b1, lone] = [
        "VID_1_00_001.insv",
        "VID_1_10_001.insv",
        "VID_2_00_002.insv",
        "VID_2_10_002.insv",
        "VID_3_10_003.insv",
    ]
    .map(|n| touch(dir.path(), n));
    // Opening the second file of a pair makes the first one current.
    let list = FolderPlaylist::for_file(&a1);
    assert_eq!(list.items(), [a0.clone(), b0.clone(), lone.clone()]);
    assert_eq!(list.current(), Some(a0.as_path()));
    // A selection holding both files, in any order, has one entry per pair.
    let sel = FolderPlaylist::from_files([&b1, &a1, &a0, &lone]);
    assert_eq!(sel.items(), [b0, a0, lone]);
}

#[test]
fn the_current_entry_names_the_file_that_plays() {
    let dir = tempfile::tempdir().unwrap();
    let [a0, a1, b0] = [
        "VID_1_00_001.insv",
        "VID_1_10_001.insv",
        "VID_2_00_002.insv",
    ]
    .map(|n| touch(dir.path(), n));
    // The pair is played from its `_10_` file (its `_00_ file cannot be used): the entry says so.
    let mut list = FolderPlaylist::for_file(&a1);
    list.set_current_path(&a1);
    assert_eq!(list.items(), [a1.clone(), b0.clone()]);
    assert_eq!(list.current(), Some(a1.as_path()));
    // Once the `_00_` file plays again, the entry names it again.
    list.set_current_path(&a0);
    assert_eq!(list.items(), [a0.clone(), b0.clone()]);
    // The file that plays is the entry already: nothing changes. A file of another entry is ignored.
    let mut list = FolderPlaylist::for_file(&a0);
    list.set_current_path(&a0);
    list.set_current_path(&b0);
    list.set_current_path(&dir.path().join("clip.mp4"));
    assert_eq!(list.items(), [a0, b0]);
}

#[test]
fn an_lrv_preview_is_hidden_next_to_its_recording_but_stays_when_opened() {
    let dir = tempfile::tempdir().unwrap();
    let [v0, _v1, lrv, other] = [
        "VID_20250101_100000_00_001.insv",
        "VID_20250101_100000_10_001.insv",
        "LRV_20250101_100000_11_001.insv",
        "zz clip.mp4",
    ]
    .map(|n| touch(dir.path(), n));
    touch(dir.path(), "LRV_20250101_100000_11_001.lrv");
    // Pair, both previews and another video: two entries.
    let list = FolderPlaylist::for_file(&v0);
    assert_eq!(list.items(), [v0.clone(), other.clone()]);
    // Opening a hidden file keeps it as the current entry and navigation still works.
    let mut list = FolderPlaylist::for_file(&lrv);
    assert_eq!(list.items(), [lrv.clone(), v0.clone(), other.clone()]);
    assert_eq!(list.current(), Some(lrv.as_path()));
    assert_eq!(list.next(), Some(v0.as_path()));
    assert_eq!(list.previous(), Some(lrv.as_path()));
    // Opening the `_10_` file makes the `_00_` file current, as the player loads it.
    let list = FolderPlaylist::for_file(&dir.path().join("VID_20250101_100000_10_001.insv"));
    assert_eq!(list.current(), Some(v0.as_path()));
    assert_eq!(list.items().len(), 2);
}

#[test]
fn an_lrv_preview_is_hidden_next_to_a_recording_in_upper_case() {
    let dir = tempfile::tempdir().unwrap();
    let v0 = touch(dir.path(), "VID_20250101_100000_00_001.INSV");
    touch(dir.path(), "LRV_20250101_100000_11_001.insv");
    assert_eq!(
        FolderPlaylist::for_file(&v0).items(),
        std::slice::from_ref(&v0)
    );
}

#[test]
fn an_lrv_preview_without_its_recording_is_listed() {
    let dir = tempfile::tempdir().unwrap();
    let lrv = touch(dir.path(), "LRV_20250101_100000_11_001.insv");
    let other = touch(dir.path(), "VID_20250101_100000_00_002.insv");
    let list = FolderPlaylist::for_file(&other);
    assert_eq!(list.items(), [lrv.clone(), other]);
    assert_eq!(
        FolderPlaylist::for_file(&lrv).current(),
        Some(lrv.as_path())
    );
}

#[test]
fn lists_sorted_videos_and_navigates_without_wrap() {
    let dir = tempfile::tempdir().unwrap();
    for n in [
        "Show ep10.mkv",
        "show ep2.MKV",
        "show ep1.mp4",
        "notes.txt",
        "cover.jpg",
    ] {
        touch(dir.path(), n);
    }
    std::fs::create_dir(dir.path().join("sub.mkv")).unwrap();
    let mut pl = FolderPlaylist::for_file(&dir.path().join("show ep2.MKV"));
    let names: Vec<_> = pl
        .items()
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap().to_string())
        .collect();
    assert_eq!(names, ["show ep1.mp4", "show ep2.MKV", "Show ep10.mkv"]);
    assert_eq!(pl.index(), 1);
    assert!(pl.next().unwrap().ends_with("Show ep10.mkv"));
    assert!(pl.next().is_none());
    assert_eq!(pl.index(), 2);
    assert!(pl.previous().unwrap().ends_with("show ep2.MKV"));
    assert!(pl.previous().is_some());
    assert!(pl.previous().is_none());
    assert_eq!(pl.index(), 0);
}

#[test]
fn models_list_only_models_and_the_side_files_of_a_gltf_are_not_entries() {
    let dir = tempfile::tempdir().unwrap();
    let obj = touch(dir.path(), "a.obj");
    let glb = touch(dir.path(), "b.glb");
    let gltf = touch(dir.path(), "c.gltf");
    let stl = touch(dir.path(), "d.STL");
    let mkv = touch(dir.path(), "e.mkv");
    let png = touch(dir.path(), "c.png");
    touch(dir.path(), "c.bin");
    touch(dir.path(), "f.mp3");

    let all = [obj.clone(), glb, gltf, stl];
    assert_eq!(FolderPlaylist::for_file(&obj).items(), &all);
    assert_eq!(FolderPlaylist::for_file(&all[2]).items(), &all);
    assert_eq!(
        FolderPlaylist::for_file(&mkv).items(),
        std::slice::from_ref(&mkv)
    );
    assert!(!FolderPlaylist::for_file(&png).items().contains(&obj));
}

#[test]
fn lists_siblings_of_the_opened_files_kind() {
    let dir = tempfile::tempdir().unwrap();
    let mp3 = touch(dir.path(), "a.mp3");
    let flac = touch(dir.path(), "b.flac");
    let mkv = touch(dir.path(), "c.mkv");
    let txt = touch(dir.path(), "d.txt");

    assert_eq!(FolderPlaylist::for_file(&mp3).items(), &[mp3, flac]);
    assert_eq!(
        FolderPlaylist::for_file(&mkv).items(),
        std::slice::from_ref(&mkv)
    );
    assert_eq!(FolderPlaylist::for_file(&txt).items(), &[mkv, txt]);
}

#[test]
fn explicit_selection_keeps_input_order_and_filters_extensions() {
    let mut pl = FolderPlaylist::from_files(["notes.txt", "ep10.MKV", "song.flac", "ep2.mp4"]);
    let paths = ["ep10.MKV", "song.flac", "ep2.mp4"].map(PathBuf::from);
    assert_eq!(pl.items(), &paths);
    assert_eq!(pl.current(), Some(paths[0].as_path()));
    assert_eq!(pl.next(), Some(paths[1].as_path()));
}

#[test]
fn two_or_more_files_handed_over_are_a_selection_and_a_folder_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let [a, b, cover] = ["a.mkv", "b.mkv", "cover.jpg"].map(|n| touch(dir.path(), n));
    assert!(FolderPlaylist::from_files([&a, &b]).is_selection());
    assert!(FolderPlaylist::from_selection([&a, &b], Some(&b)).is_selection());
    // What is left of the request counts: one file is no selection.
    let text = touch(dir.path(), "notes.txt");
    assert!(!FolderPlaylist::from_files([&a, &text]).is_selection());
    let song = touch(dir.path(), "song.mp3");
    assert!(!FolderPlaylist::from_files([&song, &cover]).is_selection());
    let lenses = ["VID_1_00_001.insv", "VID_1_10_001.insv"].map(|n| touch(dir.path(), n));
    assert!(!FolderPlaylist::from_files(&lenses).is_selection());
    assert!(FolderPlaylist::from_files([&lenses[1], &a]).is_selection());
    assert!(!FolderPlaylist::from_files([&a]).is_selection());
    assert!(!FolderPlaylist::for_file(&a).is_selection());
}

#[test]
fn a_selection_stays_one_wherever_the_user_goes_in_it() {
    let mut pl = FolderPlaylist::from_files(["a.mkv", "b.mkv", "c.mkv"]);
    pl.set_repeat(Repeat::Folder);
    pl.set_shuffle(true);
    assert!(pl.is_selection());
    for _ in 0..4 {
        pl.next();
    }
    pl.previous();
    pl.set_shuffle(false);
    pl.select(2);
    pl.set_current_path(Path::new("c.mkv"));
    pl.next();
    assert!(pl.is_selection());
    assert!(pl.clone().is_selection());
}

#[test]
fn an_entry_gives_way_only_when_going_on_in_a_selection() {
    let mut pl = FolderPlaylist::from_files(["a.mkv", "b.mkv", "c.mkv"]);
    assert!(pl.gives_way());
    pl.next();
    assert!(pl.gives_way());
    pl.previous();
    assert!(!pl.gives_way());
    pl.next();
    pl.select(2);
    assert!(!pl.gives_way());
    let mut folder = FolderPlaylist::from_files(["a.mkv"]);
    folder.next();
    assert!(!folder.gives_way());
}

#[test]
fn only_folder_repeat_wraps_in_both_directions() {
    let mut pl = FolderPlaylist::from_files(["a.mkv", "b.mkv"]);
    pl.set_repeat(Repeat::File);
    assert_eq!(pl.repeat(), Repeat::File);
    assert_eq!(pl.previous(), None);
    assert_eq!(pl.next(), Some(Path::new("b.mkv")));
    assert_eq!(pl.next(), None);

    pl.set_repeat(Repeat::Folder);
    assert_eq!(pl.next(), Some(Path::new("a.mkv")));
    assert_eq!(pl.previous(), Some(Path::new("b.mkv")));
    let mut empty = FolderPlaylist::from_files(["junk.txt"]);
    empty.set_repeat(Repeat::Folder);
    empty.enable_shuffle(0);
    assert_eq!(empty.next(), None);
    assert_eq!(empty.previous(), None);
    let mut single = FolderPlaylist::from_files(["a.mkv"]);
    single.set_repeat(Repeat::Folder);
    single.enable_shuffle(0);
    assert_eq!(single.next(), Some(Path::new("a.mkv")));
    assert_eq!(single.previous(), Some(Path::new("a.mkv")));
}

#[test]
fn shuffle_keeps_current_first_and_restores_order_at_current_item() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["ep1.mkv", "ep2.mkv", "ep3.mkv", "ep10.mkv", "ep12.mkv"]
        .map(|name| touch(dir.path(), name));
    let mut pl = FolderPlaylist::for_file(&paths[2]);
    let mut again = pl.clone();
    pl.enable_shuffle(0);
    again.enable_shuffle(0);
    assert_eq!(pl.items(), again.items());
    assert_eq!(pl.index(), 0);
    assert_eq!(pl.current(), Some(paths[2].as_path()));
    let mut lap = pl.items().to_vec();
    lap.sort();
    let mut sorted = paths.clone();
    sorted.sort();
    assert_eq!(lap, sorted);

    pl.set_shuffle(true);
    assert_eq!(
        pl.items(),
        again.items(),
        "enabling shuffle twice is a no-op"
    );
    let current = pl.next().unwrap().to_path_buf();
    pl.set_shuffle(false);
    assert_eq!(pl.current(), Some(current.as_path()));
    assert_eq!(pl.items(), &paths);
    assert_eq!(
        pl.index(),
        paths.iter().position(|p| *p == current).unwrap()
    );
}

#[test]
fn shuffled_folder_repeat_draws_a_permutation_at_each_boundary() {
    let paths = ["a.mkv", "b.mkv", "c.mkv", "d.mkv", "e.mkv"].map(PathBuf::from);
    let mut pl = FolderPlaylist::from_files(&paths);
    pl.set_repeat(Repeat::Folder);
    pl.enable_shuffle(42);
    let first = pl.items().to_vec();
    for _ in 1..paths.len() {
        pl.next().unwrap();
    }
    let last = pl.current().unwrap().to_path_buf();
    assert_ne!(pl.next(), Some(last.as_path()));
    assert_eq!(pl.index(), 0);
    assert_ne!(pl.items(), first);
    let second = pl.items().to_vec();
    let mut sorted = second.clone();
    sorted.sort();
    assert_eq!(sorted, paths);
    assert_ne!(pl.previous(), Some(second[0].as_path()));
    assert_eq!(pl.index(), paths.len() - 1);
    let mut sorted = pl.items().to_vec();
    sorted.sort();
    assert_eq!(sorted, paths);
}

#[test]
fn peeking_names_the_entry_next_moves_to_without_moving() {
    let paths = ["a.mkv", "b.mkv", "c.mkv"].map(PathBuf::from);
    let mut pl = FolderPlaylist::from_files(&paths);
    assert_eq!(pl.peek_next(), Some(Path::new("b.mkv")));
    assert_eq!(pl.index(), 0);
    pl.next();
    assert_eq!(pl.peek_next(), Some(Path::new("c.mkv")));
    pl.next();
    // The end of the list: `next` stops there, unless the folder repeats.
    assert_eq!(pl.peek_next(), None);
    pl.set_repeat(Repeat::File);
    assert_eq!(pl.peek_next(), None);
    pl.set_repeat(Repeat::Folder);
    assert_eq!(pl.peek_next(), Some(Path::new("a.mkv")));
    assert_eq!(pl.next(), Some(Path::new("a.mkv")));
    assert_eq!(pl.index(), 0);

    // Mid-list, a shuffled playlist knows its next entry too; at the wrap it draws a new order.
    pl.enable_shuffle(7);
    let after = pl.items()[1].clone();
    assert_eq!(pl.peek_next(), Some(after.as_path()));
    assert_eq!(pl.next(), Some(after.as_path()));
    pl.next();
    assert_eq!(pl.peek_next(), None);
    pl.set_repeat(Repeat::Off);
    assert_eq!(pl.peek_next(), None);

    assert_eq!(
        FolderPlaylist::from_files(Vec::<PathBuf>::new()).peek_next(),
        None
    );
}

#[test]
fn missing_folder_or_odd_extension_gives_single_item() {
    let pl = FolderPlaylist::for_file(Path::new("Z:/definitely/not/here/a.mkv"));
    assert_eq!(pl.items().len(), 1);
    let dir = tempfile::tempdir().unwrap();
    let odd = touch(dir.path(), "movie.xyz");
    touch(dir.path(), "a.mkv");
    let pl = FolderPlaylist::for_file(&odd);
    assert_eq!(pl.items().len(), 2);
    assert!(pl.current().unwrap().ends_with("movie.xyz"));
}

#[test]
fn stepping_stops_at_the_ends_unless_the_folder_repeats() {
    assert!(!can_step(Some((2, 3)), true, Repeat::Off));
    assert!(!can_step(Some((0, 3)), false, Repeat::File));
    assert!(can_step(Some((1, 3)), true, Repeat::Off));
    assert!(can_step(Some((2, 3)), true, Repeat::Folder));
    assert!(can_step(Some((0, 3)), false, Repeat::Folder));
    assert!(!can_step(None, true, Repeat::Folder));
}

#[test]
fn media_session_neighbours_are_the_actual_ones() {
    let can_go = |p| {
        (
            can_step(p, false, Repeat::Off),
            can_step(p, true, Repeat::Off),
        )
    };
    assert_eq!(can_go(None), (false, false));
    assert_eq!(can_go(Some((0, 1))), (false, false));
    assert_eq!(can_go(Some((0, 3))), (false, true));
    assert_eq!(can_go(Some((1, 3))), (true, true));
    assert_eq!(can_go(Some((2, 3))), (true, false));
}

#[test]
fn repeat_cycles_off_file_folder() {
    assert_eq!(Repeat::Off.next(), Repeat::File);
    assert_eq!(Repeat::File.next(), Repeat::Folder);
    assert_eq!(Repeat::Folder.next(), Repeat::Off);
}

#[test]
fn ab_repeat_sets_points_then_clears() {
    let a = AbLoop::Off.advance(83.0);
    assert_eq!(a, AbLoop::Point(83.0));
    assert_eq!(a.range(), None);
    let active = a.advance(130.0);
    assert_eq!(active.range(), Some((83.0, 130.0)));
    assert_eq!(active.advance(90.0), AbLoop::Off);
    assert_eq!(active.advance(f64::NAN), AbLoop::Off);
}

#[test]
fn ab_repeat_accepts_reverse_points_and_ignores_empty_ranges() {
    let a = AbLoop::Point(9.0);
    assert_eq!(a.advance(4.0), AbLoop::Range(4.0, 9.0));
    assert_eq!(a.advance(9.0), a);
    assert_eq!(a.advance(9.0005), a);
    assert_eq!(a.advance(f64::NAN), a);
    assert_eq!(AbLoop::Off.advance(-1.0), AbLoop::Off);
}

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

const DROP: OpenSelectionPolicy = OpenSelectionPolicy {
    prune_missing: false,
    media_first: true,
    skip_directories: true,
};

#[test]
fn a_drop_opens_a_song_as_well() {
    let p = paths(&["/a/notes.txt", "/a/Song.FLAC"]);
    assert_eq!(
        prepare_open(p, DROP),
        OpenSelection::Single(PathBuf::from("/a/Song.FLAC"))
    );
}

#[test]
fn several_dropped_files_are_one_playlist_in_the_order_received() {
    let p = paths(&["/a/notes.txt", "/a/ep10.MKV", "/a/ep2.mkv", "/a/song.flac"]);
    assert_eq!(
        prepare_open(p, DROP),
        OpenSelection::Playlist(paths(&["/a/ep10.MKV", "/a/ep2.mkv", "/a/song.flac"]))
    );
}

#[test]
fn a_drop_without_media_opens_the_first_file() {
    let p = paths(&["/a/notes.txt", "/a/doc.pdf"]);
    assert_eq!(
        prepare_open(p, DROP),
        OpenSelection::Single(PathBuf::from("/a/notes.txt"))
    );
    assert_eq!(
        prepare_open(Vec::new(), DROP),
        OpenSelection::Playlist(Vec::new())
    );
}

#[test]
fn a_drop_skips_folders_only_when_asked() {
    let dir = std::env::temp_dir();
    let p = vec![dir.clone(), PathBuf::from("/a/clip.mkv")];
    assert_eq!(
        prepare_open(p.clone(), DROP),
        OpenSelection::Single(PathBuf::from("/a/clip.mkv"))
    );
    assert_eq!(
        prepare_open(vec![dir.clone()], DROP),
        OpenSelection::Playlist(Vec::new())
    );
    let keep = OpenSelectionPolicy {
        skip_directories: false,
        ..DROP
    };
    assert_eq!(
        prepare_open(vec![dir.clone()], keep),
        OpenSelection::Single(dir)
    );
}

#[test]
fn missing_files_are_pruned_unless_nothing_would_be_left() {
    let dir = tempfile::tempdir().unwrap();
    let a = touch(dir.path(), "a.mkv");
    let b = touch(dir.path(), "b.mkv");
    let gone = dir.path().join("gone.mkv");
    let prune = OpenSelectionPolicy {
        prune_missing: true,
        ..OpenSelectionPolicy::default()
    };
    assert_eq!(
        prepare_open(vec![gone.clone(), b.clone(), a.clone()], prune),
        OpenSelection::Playlist(vec![b, a.clone()])
    );
    assert_eq!(
        prepare_open(vec![gone.clone(), a.clone()], prune),
        OpenSelection::Single(a)
    );
    assert_eq!(
        prepare_open(vec![gone.clone()], prune),
        OpenSelection::Single(gone.clone())
    );
    let other = dir.path().join("other.mkv");
    assert_eq!(
        prepare_open(vec![gone.clone(), other.clone()], prune),
        OpenSelection::Playlist(vec![gone, other])
    );
    assert_eq!(
        OpenSelection::Single(PathBuf::from("x")).into_paths(),
        paths(&["x"])
    );
}

#[test]
fn names_that_differ_only_in_case_are_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let upper = touch(dir.path(), "A.mp4");
    let lower = touch(dir.path(), "a.mp4");
    let distinct = std::fs::read_dir(dir.path()).unwrap().count() == 2;
    if !distinct {
        return; // a case-insensitive volume keeps one file
    }
    for opened in [&upper, &lower] {
        let list = FolderPlaylist::for_file(opened);
        assert_eq!(list.items().len(), 2);
        assert_eq!(list.current(), Some(opened.as_path()));
    }
}

fn write_mpl(path: &Path, items: &[(&str, f64)]) {
    let mut play_items = Vec::new();
    for (clip, dur) in items {
        let mut body = Vec::new();
        body.extend_from_slice(clip.as_bytes());
        body.extend_from_slice(b"M2TS\x00\x05\x00");
        body.extend_from_slice(&27_000_u32.to_be_bytes());
        body.extend_from_slice(&(27_000 + (*dur * 45_000.0).round() as u32).to_be_bytes());
        body.extend_from_slice(&[0u8; 12]);
        play_items.extend_from_slice(&(body.len() as u16).to_be_bytes());
        play_items.extend_from_slice(&body);
    }
    let mut out = b"MPLS0100".to_vec();
    out.extend_from_slice(&40_u32.to_be_bytes());
    out.resize(40, 0);
    out.extend_from_slice(&((6 + play_items.len()) as u32).to_be_bytes());
    out.extend_from_slice(&0_u16.to_be_bytes());
    out.extend_from_slice(&(items.len() as u16).to_be_bytes());
    out.extend_from_slice(&0_u16.to_be_bytes());
    out.extend_from_slice(&play_items);
    std::fs::write(path, out).unwrap();
}

#[test]
fn avchd_folder_and_single_mts_open_in_recording_order_with_mpl_joins() {
    let dir = tempfile::tempdir().unwrap();
    let bdmv = dir.path().join("AVCHD").join("BDMV");
    let stream = bdmv.join("STREAM");
    let playlist = bdmv.join("PLAYLIST");
    std::fs::create_dir_all(&stream).unwrap();
    std::fs::create_dir_all(&playlist).unwrap();
    let c0 = touch(&stream, "00000.MTS");
    let c1 = touch(&stream, "00001.MTS");
    let c2 = touch(&stream, "00002.MTS");
    write_mpl(&playlist.join("00000.MPL"), &[("00002", 4.0)]);
    write_mpl(
        &playlist.join("00001.MPL"),
        &[("00000", 2.0), ("00001", 3.0)],
    );

    let folder_list = FolderPlaylist::for_avchd(dir.path()).unwrap();
    assert_eq!(folder_list.items(), &[c0.clone(), c2.clone()]);
    assert_eq!(folder_list.index(), 0);

    let (mts_list, split) = FolderPlaylist::for_open(&c1);
    assert_eq!(mts_list.items(), &[c0.clone(), c2]);
    assert_eq!(mts_list.index(), 0);
    assert_eq!(mts_list.current(), Some(c0.as_path()));
    let (recording, start) = split.unwrap();
    assert_eq!(recording.first(), c0);
    assert!((start - 2.0).abs() < 1e-6);

    assert_eq!(
        prepare_open(
            vec![dir.path().to_path_buf()],
            OpenSelectionPolicy {
                skip_directories: false,
                media_first: true,
                prune_missing: true,
            }
        ),
        OpenSelection::Single(dir.path().to_path_buf())
    );
}

#[test]
fn folder_playlists_keep_mpeg_mod_and_exclude_tracker_mod_and_raw() {
    let dir = tempfile::tempdir().unwrap();
    let video = touch(dir.path(), "a.mp4");
    let mpeg_mod = dir.path().join("b.MOD");
    std::fs::write(&mpeg_mod, b"\x00\x00\x01\xba\x44\x00\x04\x00").unwrap();
    let tracker_mod = dir.path().join("c.mod");
    std::fs::write(&tracker_mod, b"TRACKER\x00\x00\x00\x00\x00").unwrap();
    for raw in ["d.r3d", "e.ari", "f.arx", "g.crm", "h.braw"] {
        touch(dir.path(), raw);
    }

    let list = FolderPlaylist::for_file(&video);
    assert_eq!(list.items(), &[video.clone(), mpeg_mod.clone()]);
    // The selection filter only looks at names; the playlist builder reads the `.mod` header.
    assert_eq!(
        FolderPlaylist::from_files([&tracker_mod, &video]).items(),
        std::slice::from_ref(&video)
    );
    assert_eq!(
        prepare_open(
            vec![tracker_mod.clone(), video.clone()],
            OpenSelectionPolicy {
                media_first: true,
                ..OpenSelectionPolicy::default()
            }
        ),
        OpenSelection::Playlist(vec![tracker_mod, video])
    );
}

#[test]
fn photo_folder_lists_photos_and_videos() {
    let dir = tempfile::tempdir().unwrap();
    let img1 = touch(dir.path(), "IMG_001.jpg");
    let clip = touch(dir.path(), "IMG_002.mp4");
    let img2 = touch(dir.path(), "IMG_003.png");
    let _song = touch(dir.path(), "track.flac");
    let _note = touch(dir.path(), "readme.txt");

    let list = FolderPlaylist::for_file(&img1);
    assert_eq!(list.items(), [img1.clone(), clip, img2]);
    assert_eq!(list.current(), Some(img1.as_path()));
}

#[test]
fn video_opened_keeps_video_only_list() {
    let dir = tempfile::tempdir().unwrap();
    let _img = touch(dir.path(), "IMG_001.jpg");
    let clip1 = touch(dir.path(), "IMG_002.mp4");
    let clip2 = touch(dir.path(), "IMG_003.mkv");
    let _song = touch(dir.path(), "track.mp3");

    let list = FolderPlaylist::for_file(&clip1);
    assert_eq!(list.items(), [clip1.clone(), clip2]);
    assert_eq!(list.current(), Some(clip1.as_path()));
}

#[test]
fn album_cover_is_not_a_playlist_entry() {
    let policy = OpenSelectionPolicy {
        media_first: true,
        ..OpenSelectionPolicy::default()
    };
    let album = paths(&["cover.jpg", "01.flac", "02.flac"]);
    assert_eq!(
        prepare_open(album.clone(), policy),
        OpenSelection::Playlist(paths(&["01.flac", "02.flac"]))
    );
    assert_eq!(
        FolderPlaylist::from_files(&album).items(),
        paths(&["01.flac", "02.flac"])
    );
    assert_eq!(
        prepare_open(paths(&["cover.jpg", "01.flac"]), policy),
        OpenSelection::Single(PathBuf::from("01.flac"))
    );

    // Pure image selections and mixed image+video selections keep all items.
    let photos = paths(&["a.jpg", "b.png"]);
    assert_eq!(
        prepare_open(photos.clone(), policy),
        OpenSelection::Playlist(photos.clone())
    );
    assert_eq!(FolderPlaylist::from_files(&photos).items(), photos);

    let camera = paths(&["a.jpg", "clip.mp4", "b.webp"]);
    assert_eq!(
        prepare_open(camera.clone(), policy),
        OpenSelection::Playlist(camera.clone())
    );
    assert_eq!(FolderPlaylist::from_files(&camera).items(), camera);
}

#[test]
fn an_open_request_with_addresses_and_files_follows_one_rule() {
    let a = PathBuf::from("https://example.com/a.mp4");
    let b = PathBuf::from("https://example.com/b.mp4");
    let f = PathBuf::from("/media/f.mkv");
    let g = PathBuf::from("/media/g.mkv");
    assert_eq!(split_addresses(vec![]), (OpenTarget::Nothing, None));
    assert_eq!(
        split_addresses(vec![a.clone()]),
        (OpenTarget::Address(a.clone()), None)
    );
    assert_eq!(
        split_addresses(vec![a.clone(), b.clone()]),
        (
            OpenTarget::Address(a.clone()),
            Some(OpenNotice::SeveralAddresses)
        )
    );
    assert_eq!(
        split_addresses(vec![f.clone(), g.clone()]),
        (OpenTarget::Files(vec![f.clone(), g.clone()]), None)
    );
    assert_eq!(
        split_addresses(vec![f.clone(), a, g.clone(), b]),
        (
            OpenTarget::Files(vec![f, g]),
            Some(OpenNotice::AddressWithFiles)
        )
    );
}
