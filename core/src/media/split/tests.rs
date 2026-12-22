use super::*;
use std::fs;

#[test]
fn filename_keys_require_camera_names_and_explicit_chapters() {
    let pairs = [
        ("GH011234.MP4", "gh021234.mp4", 1),
        ("GX011234.MP4", "gx021234.mp4", 1),
        ("GS010513.360", "gs020513.360", 1),
        ("GOPR1234.MP4", "gp011234.mp4", 0),
        ("GP011234.MP4", "gp021234.mp4", 1),
        (
            "DJI_20260617091011_0002_D_001.mp4",
            "dji_20260617091011_0002_d_002.MP4",
            1,
        ),
        (
            "CAM_20260617091011_0002_D_001.osv",
            "cam_20260617091011_0002_d_002.OSV",
            1,
        ),
    ];
    for (first, next, expected) in pairs {
        let (key, index) = named_part(first).unwrap();
        assert_eq!(index, expected);
        assert_eq!(named_part(next), Some((key, index + 1)));
    }
    for name in [
        "GX001234.MP4",
        "GX01123.MP4",
        "GX011234.MOV",
        "GXê1234.MP4",
        "GOPR1234.360",
        "DJI_20260617091011_0002_D.MP4",
        "CAM_20260617091011_0002_D_1.OSV",
        "DJI_20260617091011_0002_D_000.mp4",
        "CAM_20260617091011_0002_D_01.osv",
        "CAM_2026061709101_0002_D_001.osv",
        "movie_001.mp4",
        "VID_20260617_091011_00_001.insv",
    ] {
        assert_eq!(named_part(name), None, "{name}");
    }
}

fn movie(path: &Path) {
    // A movie header with 2 seconds at 1000 ticks/s is enough for the grouping pass.
    let mut bytes = Vec::new();
    bytes.extend(36_u32.to_be_bytes());
    bytes.extend(b"moov");
    bytes.extend(28_u32.to_be_bytes());
    bytes.extend(b"mvhd");
    bytes.extend([0; 12]);
    bytes.extend(1000_u32.to_be_bytes());
    bytes.extend(2000_u32.to_be_bytes());
    fs::write(path, bytes).unwrap();
}

#[test]
fn only_contiguous_runs_with_compatible_files_join_in_one_folder() {
    let dir = tempfile::tempdir().unwrap();
    let names = [
        "GX011234.MP4",
        "gx021234.mp4",
        "GX041234.MP4",
        "GX051234.MP4",
        "GX061234.MP4",
        "GX071234.MP4",
        "GH031234.MP4",
        "GX031234.360",
        "GX031235.MP4",
        "GX031234.mkv",
    ];
    let paths: Vec<_> = names
        .into_iter()
        .map(|name| dir.path().join(name))
        .collect();
    for path in &paths {
        movie(path);
    }
    fs::write(&paths[4], b"unreadable MP4").unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    movie(&elsewhere.path().join("GX031234.MP4"));

    for (i, start) in [(0, 0.0), (1, 2.0), (2, 0.0), (3, 2.0)] {
        let (recording, actual) = for_file(&paths[i]).unwrap();
        assert_eq!(actual, start);
        let first = &paths[i - i % 2];
        assert_eq!(recording.first(), first);
        let playlist = crate::library::playlist::FolderPlaylist::for_file(&paths[i]);
        assert_eq!(playlist.current(), Some(first.as_path()));
        assert!(!playlist.items().contains(&paths[1]));
        assert!(!playlist.items().contains(&paths[3]));
    }
    for path in &paths[4..] {
        assert!(for_file(path).is_none(), "{path:?}");
    }
}

#[test]
fn selected_parts_collapse_in_order_and_current_stays_in_its_recording() {
    use crate::library::playlist::FolderPlaylist;

    let dir = tempfile::tempdir().unwrap();
    let [first, second, gap, other] = ["GX011234.MP4", "gx021234.mp4", "GX041234.MP4", "other.mp4"]
        .map(|name| dir.path().join(name));
    for path in [&first, &second, &gap, &other] {
        movie(path);
    }
    let elsewhere = tempfile::tempdir().unwrap();
    let other_second = elsewhere.path().join("gx021234.mp4");
    movie(&other_second);
    let alias = dir
        .path()
        .join("..")
        .join(dir.path().file_name().unwrap())
        .join(first.file_name().unwrap());

    let selection = [&other, &second, &gap, &alias, &other_second];
    let mut list = FolderPlaylist::from_selection(selection, Some(&alias));
    assert_eq!(
        list.items(),
        [&other, &first, &gap, &other_second].map(|p| p.clone())
    );
    assert_eq!(list.current(), Some(first.as_path()));
    assert_eq!(
        FolderPlaylist::from_selection(selection, Some(&second)).current(),
        Some(first.as_path())
    );
    list.set_current_path(&other_second);
    list.set_current_path(&gap);
    assert_eq!(list.current(), Some(first.as_path()));
    list.set_current_path(&second);
    assert_eq!(list.current(), Some(second.as_path()));
    list.set_current_path(&first);
    assert_eq!(list.current(), Some(first.as_path()));
}

#[test]
fn timeline_offsets_switch_parts_at_their_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("GX011234.MP4");
    let second = dir.path().join("GX021234.MP4");
    movie(&first);
    movie(&second);
    let (run, _) = for_file(&first).unwrap();
    assert_eq!(run.part_at(1.75), Some((first.as_path(), 1.75)));
    assert_eq!(run.part_at(2.0), Some((second.as_path(), 0.0)));
    assert_eq!(run.part_at(2.25), Some((second.as_path(), 0.25)));
    assert_eq!(run.part_at(4.0), None);
}

#[test]
fn edl_quotes_utf8_byte_lengths_and_uses_explicit_durations() {
    let first = Path::new("camera #1; café, = %/GX011234.MP4");
    let second = Path::new("camera #1; café, = %/GX021234.MP4");
    let a = std::path::absolute(first).unwrap();
    let b = std::path::absolute(second).unwrap();
    let a = a.to_str().unwrap();
    let b = b.to_str().unwrap();
    assert_eq!(
        edl([(first, 2.125), (second, 3.0)]).unwrap(),
        format!(
            "edl://!no_chapters;%{}%{a},length=2.125000000;%{}%{b},length=3.000000000",
            a.len(),
            b.len()
        )
    );
}

fn insta(name: &str, kind: u32, index: u32, identify: Option<&str>) -> Option<(Group, Position)> {
    let group = insta360::FileGroupInfo {
        kind,
        index,
        identify: identify.map(str::to_owned),
    };
    insta_part(name, &group)
}

/// Groups the parts like `recordings_matching` and returns the runs as lists of file names.
fn insta_runs(parts: &[(&str, u32, u32, Option<&str>)]) -> Vec<Vec<String>> {
    let mut groups = HashMap::<_, Vec<_>>::new();
    for &(name, kind, index, identify) in parts {
        if let Some((group, position)) = insta(name, kind, index, identify) {
            groups.entry(group).or_default().push((position, name));
        }
    }
    let mut out = Vec::new();
    for mut group in groups.into_values() {
        group.sort_unstable_by_key(|(position, _)| position.number);
        for run in contiguous_runs(&group).into_iter().filter(|r| r.len() > 1) {
            out.push(run.iter().map(|name| name.to_string()).collect());
        }
    }
    out.sort();
    out
}

const FIRST: &str = "VID_20231218_145319_00_012.insv";
const FIRST_PATH: &str = "/DCIM/Camera01/VID_20231218_145319_00_012.insv";

#[test]
fn insta360_parts_join_with_the_real_numbering() {
    // Each part adds 2 to the index and 1 to the file number; the times in the names differ.
    let parts = [
        (FIRST, 12, 0, Some(FIRST_PATH)),
        ("VID_20231218_145419_00_013.insv", 12, 2, Some(FIRST_PATH)),
        ("VID_20231218_145519_00_014.insv", 12, 4, Some(FIRST_PATH)),
    ];
    assert_eq!(
        insta_runs(&parts),
        [parts.map(|p| p.0.to_string()).to_vec()]
    );
    // The real eleventh part names the first one and has index 20.
    let (group, position) =
        insta("VID_20231218_150323_00_022.insv", 12, 20, Some(FIRST_PATH)).unwrap();
    assert_eq!(group, Group::Insta360(12, FIRST.to_ascii_lowercase()));
    assert_eq!((position.number, position.index), (22, 20));
}

#[test]
fn insta360_parts_join_with_a_step_of_one() {
    let parts = [
        (FIRST, 6, 0, Some(FIRST_PATH)),
        ("VID_20231218_145419_00_013.insv", 6, 1, Some(FIRST_PATH)),
        ("VID_20231218_145519_00_014.insv", 6, 2, Some(FIRST_PATH)),
    ];
    assert_eq!(insta_runs(&parts).len(), 1);
    assert_eq!(insta_runs(&parts)[0].len(), 3);
    // A step that changes inside the run splits it.
    let mixed = [
        (FIRST, 6, 0, Some(FIRST_PATH)),
        ("VID_20231218_145419_00_013.insv", 6, 1, Some(FIRST_PATH)),
        ("VID_20231218_145519_00_014.insv", 6, 3, Some(FIRST_PATH)),
    ];
    assert_eq!(
        insta_runs(&mixed),
        [vec![FIRST, "VID_20231218_145419_00_013.insv"]]
    );
}

#[test]
fn insta360_gaps_split_the_run() {
    let id = Some(FIRST_PATH);
    // Missing file number.
    let parts = [
        (FIRST, 12, 0, id),
        ("VID_20231218_145419_00_013.insv", 12, 2, id),
        ("VID_20231218_145619_00_015.insv", 12, 6, id),
        ("VID_20231218_145719_00_016.insv", 12, 8, id),
    ];
    assert_eq!(
        insta_runs(&parts),
        [
            vec![FIRST, "VID_20231218_145419_00_013.insv"],
            vec![
                "VID_20231218_145619_00_015.insv",
                "VID_20231218_145719_00_016.insv"
            ]
        ]
    );
    // Consecutive file numbers but a jump in the index.
    let jump = [
        (FIRST, 12, 0, id),
        ("VID_20231218_145419_00_013.insv", 12, 6, id),
    ];
    assert!(insta_runs(&jump).is_empty());
}

#[test]
fn insta360_first_part_may_lack_or_repeat_its_identify() {
    let later = ("VID_20231218_145419_00_013.insv", 12, 2, Some(FIRST_PATH));
    // No identify at all (X3 tilted, ONE X2), and one that names itself (X4, X5).
    for first in [
        None,
        Some(FIRST_PATH),
        Some("/dcim/camera01/vid_20231218_145319_00_012.INSV"),
    ] {
        let runs = insta_runs(&[(FIRST, 12, 0, first), later]);
        assert_eq!(runs, [vec![FIRST, later.0]], "{first:?}");
    }
    // A later part without identify cannot be placed.
    assert!(insta("VID_20231218_145419_00_013.insv", 12, 2, None).is_none());
}

#[test]
fn insta360_unrelated_recordings_never_join() {
    let none = [
        (FIRST, 6, 0, None),
        ("VID_20231218_160000_00_013.insv", 6, 0, None),
    ];
    assert!(insta_runs(&none).is_empty());
    let own = [
        (FIRST, 12, 0, Some(FIRST_PATH)),
        (
            "VID_20231218_160000_00_013.insv",
            12,
            0,
            Some("/DCIM/Camera01/VID_20231218_160000_00_013.insv"),
        ),
    ];
    assert!(insta_runs(&own).is_empty());
    // Another kind with the same first part does not mix.
    let kinds = [
        (FIRST, 12, 0, Some(FIRST_PATH)),
        ("VID_20231218_145419_00_013.insv", 6, 2, Some(FIRST_PATH)),
    ];
    assert!(insta_runs(&kinds).is_empty());
}

#[test]
fn insta360_names_and_identify_compare_ignoring_case() {
    let parts = [
        ("vid_20231218_145319_00_012.INSV", 12, 0, None),
        (
            "Vid_20231218_145419_00_013.insv",
            12,
            2,
            Some("/DCIM/CAMERA01/VID_20231218_145319_00_012.insv"),
        ),
    ];
    assert_eq!(insta_runs(&parts).len(), 1);
    assert_eq!(camera_file_name("C:\\DCIM\\A.INSV"), "a.insv");
}
