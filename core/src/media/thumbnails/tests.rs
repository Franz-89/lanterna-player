use super::*;
use crate::video360::test_support::existing_camera_sample;
use std::io::Write;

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

/// A generator whose mpv never starts: whatever it makes, it makes without libmpv.
fn generator_without_mpv(cache: &Path) -> ThumbnailGenerator {
    let work = cache.join(format!("{}test", cache::WORK_PREFIX));
    ThumbnailGenerator::spawn(Engine::unavailable(work), cache).unwrap()
}

fn write_model(path: &Path, size: f32) {
    let triangles = crate::model3d::testing::cube()
        .into_iter()
        .map(|t| t.map(|v| v.map(|c| c * size)))
        .collect::<Vec<_>>();
    std::fs::write(
        path,
        crate::model3d::testing::binary_stl(b"model", &triangles),
    )
    .unwrap();
}

#[test]
fn a_model_gets_a_jpeg_without_mpv_whatever_the_time() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("part.stl");
    write_model(&model, 1.0);
    let generator = generator_without_mpv(&dir.path().join("cache"));
    let first = generator.thumbnail_at(&model, 0.0).unwrap();
    assert_eq!(first.file_name().unwrap(), MODEL_FILE);
    let bytes = std::fs::read(&first).unwrap();
    assert_eq!(&bytes[..3], &[0xFF, 0xD8, 0xFF]);
    let (w, h) = {
        use ::image::ImageDecoder;
        ::image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(&bytes))
            .unwrap()
            .dimensions()
    };
    assert_eq!((w, h), (MODEL_WIDTH, MODEL_HEIGHT));
    // Another time is the same picture, from the cache.
    assert_eq!(generator.thumbnail_at(&model, 3600.0).unwrap(), first);
    // A model has no cover.
    assert_eq!(generator.cover_art(&model).unwrap(), None);
    // What needs mpv fails, and does not break the next model.
    let video = dir.path().join("clip.mp4");
    std::fs::write(&video, b"not a video").unwrap();
    assert!(matches!(
        generator.thumbnail_at(&video, 1.0),
        Err(CoreError::Unsupported(_))
    ));
    assert_eq!(generator.thumbnail_at(&model, 0.0).unwrap(), first);
}

#[test]
fn the_picture_of_a_model_is_kept_until_the_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("part.stl");
    write_model(&model, 1.0);
    let generator = generator_without_mpv(&dir.path().join("cache"));
    let first = generator.thumbnail_at(&model, 0.0).unwrap();
    let made = std::fs::metadata(&first).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(generator.thumbnail_at(&model, 0.0).unwrap(), first);
    assert_eq!(std::fs::metadata(&first).unwrap().modified().unwrap(), made);

    // A new file under the same name (another size and time) has its own folder and picture.
    write_model(&model, 2.0);
    std::fs::OpenOptions::new()
        .append(true)
        .open(&model)
        .unwrap()
        .write_all(&[0; 50])
        .unwrap();
    let second = generator.thumbnail_at(&model, 0.0).unwrap();
    assert_ne!(second.parent(), first.parent());
    assert!(second.is_file() && first.is_file());
}

#[test]
fn a_huge_or_broken_model_is_refused_without_a_picture() {
    let dir = tempfile::tempdir().unwrap();
    let generator = generator_without_mpv(&dir.path().join("cache"));
    let huge = dir.path().join("huge.stl");
    let file = std::fs::File::create(&huge).unwrap();
    file.set_len(MAX_MODEL_BYTES + 1).unwrap();
    drop(file);
    assert!(matches!(
        generator.thumbnail_at(&huge, 0.0),
        Err(CoreError::Unsupported(_))
    ));
    let broken = dir.path().join("broken.obj");
    std::fs::write(&broken, b"f 1 2 3\n").unwrap();
    assert!(generator.thumbnail_at(&broken, 0.0).is_err());
    let missing = dir.path().join("missing.glb");
    assert!(generator.thumbnail_at(&missing, 0.0).is_err());
    // Nothing is left in the cache but the folders of finished pictures.
    let leftovers = std::fs::read_dir(dir.path().join("cache"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter(|e| {
            std::fs::read_dir(e.path())
                .unwrap()
                .flatten()
                .any(|f| f.file_name().to_string_lossy().ends_with(".tmp"))
        })
        .count();
    assert_eq!(leftovers, 0);
}

#[test]
fn a_newer_request_cancels_the_waiting_ones_of_its_file_only() {
    let mut queue = Queue::default();
    let mut push = |file: &str, request| {
        let (tx, rx) = channel();
        queue.push(Job {
            path: file.into(),
            source: file.into(),
            out: "out.jpg".into(),
            request,
            tx,
        });
        rx
    };
    let old = push("a.stl", Request::Model);
    let other = push("b.mp4", Request::Thumbnail(5.0));
    let new = push("a.stl", Request::Model);
    assert_eq!(old.try_recv().unwrap(), Err(CoreError::Cancelled));
    assert!(other.try_recv().is_err() && new.try_recv().is_err());
    let waiting: Vec<_> = queue.jobs.iter().map(|j| j.path.clone()).collect();
    assert_eq!(waiting, [PathBuf::from("b.mp4"), PathBuf::from("a.stl")]);
}

#[test]
fn a_model_at_an_address_has_no_picture_and_never_reaches_mpv() {
    let dir = tempfile::tempdir().unwrap();
    let generator = generator_without_mpv(&dir.path().join("cache"));
    let result = generator.thumbnail_at(Path::new("https://example.com/part.glb"), 0.0);
    assert!(
        matches!(&result, Err(CoreError::Unsupported(m)) if m.contains("address")),
        "{result:?}"
    );
    assert!(!generator.unavailable());
}

#[test]
fn the_generator_says_when_its_mpv_cannot_start_and_only_then() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("part.stl");
    write_model(&model, 1.0);
    let generator = generator_without_mpv(&dir.path().join("cache"));
    // Models need no mpv: a generator that only serves them is not unavailable.
    generator.thumbnail_at(&model, 0.0).unwrap();
    assert!(!generator.unavailable());
    let video = dir.path().join("clip.mp4");
    std::fs::write(&video, b"not a video").unwrap();
    assert!(generator.thumbnail_at(&video, 1.0).is_err());
    assert!(generator.unavailable());
}

#[test]
fn a_model_with_a_missing_file_gets_a_picture_that_is_drawn_again_later() {
    let dir = tempfile::tempdir().unwrap();
    let obj = dir.path().join("part.obj");
    std::fs::write(
        &obj,
        "mtllib part.mtl\nusemtl red\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .unwrap();
    let generator = generator_without_mpv(&dir.path().join("cache"));
    let first = generator.thumbnail_at(&obj, 0.0).unwrap();
    assert_eq!(first.file_name().unwrap(), MODEL_PARTIAL_FILE);
    // Served as it is while it is fresh.
    assert_eq!(generator.thumbnail_at(&obj, 0.0).unwrap(), first);
    let made = std::fs::metadata(&first).unwrap().modified().unwrap();
    // Once the library exists and the partial picture is old, the real one is made.
    std::fs::write(dir.path().join("part.mtl"), "newmtl red\nKd 1 0 0\n").unwrap();
    let old = made - PARTIAL_TTL - Duration::from_secs(1);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&first)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let second = generator.thumbnail_at(&obj, 0.0).unwrap();
    assert_eq!(second.file_name().unwrap(), MODEL_FILE);
    // The final picture takes over at once, whatever the age of the partial one.
    assert_eq!(generator.thumbnail_at(&obj, 0.0).unwrap(), second);
}

#[test]
fn buckets_are_five_seconds() {
    assert_eq!(bucket_of(0.0), 0);
    assert_eq!(bucket_of(4.99), 0);
    assert_eq!(bucket_of(5.0), 1);
    assert_eq!(bucket_of(-3.0), 0);
    assert_eq!(bucket_of(f64::NAN), 0);
}
