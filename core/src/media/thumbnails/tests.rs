use super::*;
use crate::video360::test_support::existing_camera_sample;

#[test]
fn find_frame_accepts_any_frame_number_and_clear_removes_old_frames() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("00000001.jpg");
    std::fs::write(&old, b"old").unwrap();
    std::fs::write(dir.path().join("notes.txt"), b"keep").unwrap();
    clear_frames(dir.path());
    assert!(!old.exists());
    assert!(dir.path().join("notes.txt").exists());
    assert_eq!(find_frame(dir.path()), None);

    let second = dir.path().join("00000002.jpg");
    std::fs::write(&second, b"frame").unwrap();
    assert_eq!(find_frame(dir.path()), Some(second.clone()));

    std::fs::write(dir.path().join("00000001.jpg"), b"older").unwrap();
    assert_eq!(find_frame(dir.path()), Some(second));
}

fn lens(u: f64, v: f64, radius: f64, roll: f64) -> FisheyeLens {
    FisheyeLens {
        u,
        v,
        radius,
        yaw: 0.0,
        pitch: 0.0,
        roll,
        half_fov: 95.0,
        k: [0.0; 5],
    }
}

#[test]
fn an_upright_lens_gives_a_16_9_crop_of_60_percent_of_the_circle() {
    // Circle of radius 500 in a 1000 x 1000 picture: 576 wide (a multiple of 32 below 600), 324 high.
    let f = fisheye_crop_filter(&lens(0.25, 0.5, 0.5, 0.0), false, true, 1000, 1000);
    assert_eq!(f.as_deref(), Some("crop=576:324:212:338,scale=320:-2"));
    // The second lens of a pair file sits in its own picture at the same place.
    let g = fisheye_crop_filter(&lens(0.75, 0.5, 0.5, 0.0), true, true, 1000, 1000);
    assert_eq!(g, f);
}

#[test]
fn the_crop_of_a_side_by_side_preview_stays_in_the_left_half() {
    let f = fisheye_crop_filter(&lens(0.25, 0.5, 0.475, 0.0), false, false, 736, 368).unwrap();
    // Centre x = 0.25 * 736 = 184, radius = 0.475 * 368 = 174.8: 192 x 108 around (184, 184).
    assert_eq!(f, "crop=192:108:88:130,scale=320:-2");
}

#[test]
fn a_turned_lens_is_cropped_sideways_and_turned_back() {
    let crop =
        |roll| fisheye_crop_filter(&lens(0.25, 0.5, 0.5, roll), false, true, 1000, 1000).unwrap();
    assert_eq!(crop(91.9), "crop=324:576:338:212,transpose=1,scale=320:-2");
    assert_eq!(crop(-90.2), "crop=324:576:338:212,transpose=2,scale=320:-2");
    assert_eq!(crop(179.4), "crop=576:324:212:338,hflip,vflip,scale=320:-2");
    assert_eq!(
        crop(-179.3),
        "crop=576:324:212:338,hflip,vflip,scale=320:-2"
    );
    assert_eq!(crop(44.0), "crop=576:324:212:338,scale=320:-2");
}

#[test]
fn a_crop_never_leaves_the_picture_and_nonsense_gives_no_filter() {
    let f = fisheye_crop_filter(&lens(0.04, 0.5, 0.7, 0.0), false, true, 400, 400).unwrap();
    // Centre x = 0.04 * 400 = 16 with radius 280: the crop is pushed back inside the 400 x 400 picture.
    assert!(f.starts_with("crop=320:180:0:110,"), "{f}");
    assert_eq!(
        fisheye_crop_filter(&lens(0.25, 0.5, 0.5, 0.0), false, true, 10, 10),
        None
    );
    assert_eq!(
        fisheye_crop_filter(&lens(f64::NAN, 0.5, 0.5, 0.0), false, true, 1000, 1000),
        None
    );
}

#[test]
fn only_insta360_thumbnails_get_a_versioned_cache_name() {
    assert_eq!(
        thumbnail_version_tag(Path::new("a/VID_1_00_001.insv")),
        "-i360v1"
    );
    assert_eq!(
        thumbnail_version_tag(Path::new("a/LRV_1_11_001.LRV")),
        "-i360v1"
    );
    assert_eq!(thumbnail_version_tag(Path::new("a/movie.mp4")), "");
    assert_eq!(
        thumbnail_version_tag(Path::new("a/CAM_1_0003_D.OSV")),
        "-osvv3"
    );
}

#[test]
fn the_filter_is_computed_once_per_file() {
    // Paths that are not on disk have the empty identity.
    let mut cache = Some((
        PathBuf::from("a.insv"),
        String::new(),
        Some("kept".to_string()),
    ));
    assert_eq!(
        cached_filter(&mut cache, Path::new("a.insv")).as_deref(),
        Some("kept")
    );
    // Another file replaces the remembered one.
    assert_eq!(cached_filter(&mut cache, Path::new("b.mp4")), None);
    assert_eq!(cache, Some((PathBuf::from("b.mp4"), String::new(), None)));
}

#[test]
fn a_file_replaced_in_place_gets_its_filter_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mp4");
    std::fs::write(&path, b"one").unwrap();
    let key = file_key(&path).unwrap();
    let mut cache = Some((path.clone(), key, Some("stale".to_string())));
    std::fs::write(&path, b"another, longer file").unwrap();
    assert_eq!(cached_filter(&mut cache, &path), None);
}

#[test]
fn the_front_lens_is_the_one_looking_nearest_to_yaw_0() {
    let mut g = DualFisheye::nominal(200.0);
    assert_eq!(front_lens(&g), 0);
    g.lenses[0].yaw = -179.56;
    g.lenses[1].yaw = 0.52;
    assert_eq!(front_lens(&g), 1);
    g.lenses[0].yaw = 181.0;
    g.lenses[1].yaw = 3.0;
    assert_eq!(front_lens(&g), 1);
    g.lenses[0].yaw = 359.0;
    assert_eq!(front_lens(&g), 0);
}

#[test]
fn a_real_osmo_360_thumbnail_crops_the_front_lens_from_its_own_track() {
    let Some(p) = existing_camera_sample("dji-osmo360/CAM_20250715191201_0003_D.OSV") else {
        return;
    };
    let f = insta360_filter(&p).expect("filter");
    // Track 1 (vid 2) holds the front lens; its circle is centred near (1911, 1916) of 3840 x 3840.
    assert!(f.starts_with("vid=2,vf="), "{f}");
    assert!(f.contains("crop="), "{f}");
    let sample = Path::new("../samples/insta360/CAM_20990101000000_0001_D.OSV");
    if let Some(f) = insta360_filter(sample) {
        // No calibration: the nominal lens 1 (track 0), as before.
        assert!(!f.starts_with("vid="), "{f}");
    }
}

#[test]
fn a_real_osmo_360_ii_thumbnail_crops_the_front_lens_from_the_first_track() {
    let Some(p) = existing_camera_sample("dji-osmo360-ii/CAM_20260822131942_0016_D_1.osv") else {
        return;
    };
    // Track 0 holds the front lens, which is lens 1: no `vid`, the player's default first track.
    let f = insta360_filter(&p).expect("filter");
    assert!(f.starts_with("vf="), "{f}");
    assert!(f.contains("crop="), "{f}");
}

#[test]
fn other_files_get_no_filter() {
    assert_eq!(insta360_filter(Path::new("movie.mp4")), None);
    assert_eq!(
        insta360_filter(Path::new("Z:/missing/VID_1_00_001.insv")),
        None
    );
}

#[test]
fn a_remote_cover_job_loads_with_the_restricted_protocols_and_no_references() {
    let remote = cover_options(true);
    assert!(remote.contains("access-references=no"), "{remote}");
    assert!(remote.contains(&address::load_options()), "{remote}");
    // A local file keeps the plain options: nothing to restrict.
    let local = cover_options(false);
    assert!(!local.contains("access-references") && !local.contains("protocol_whitelist"));
    assert!(local.starts_with("vid=no,"));
}

#[test]
fn buckets_are_five_seconds() {
    assert_eq!(bucket_of(0.0), 0);
    assert_eq!(bucket_of(4.99), 0);
    assert_eq!(bucket_of(5.0), 1);
    assert_eq!(bucket_of(-3.0), 0);
    assert_eq!(bucket_of(f64::NAN), 0);
}
