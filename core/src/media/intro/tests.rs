use super::fingerprint::{FPS, SAMPLE_RATE, fingerprint};
use super::*;

/// Small deterministic generator, so a failure repeats.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f32) / (1u64 << 31) as f32
    }
}

/// A made-up tune of `voices` voices, each changing its note at its own pace, over noise.
fn tune(seed: u64, seconds: f64, level: f32, noise: f32, voices: usize) -> Vec<f32> {
    let mut rng = Rng(seed);
    let total = (seconds * SAMPLE_RATE as f64) as usize;
    let mut out: Vec<f32> = (0..total).map(|_| noise * (rng.next() - 0.5)).collect();
    for voice in 0..voices {
        let note = SAMPLE_RATE * (2 + voice) / 10;
        let mut phase = 0.0f32;
        let mut freq = 440.0f32;
        for (i, sample) in out.iter_mut().enumerate() {
            if i % note == 0 {
                freq = 200.0 + rng.next() * 3000.0;
            }
            phase += 2.0 * std::f32::consts::PI * freq / SAMPLE_RATE as f32;
            *sample += level * phase.sin() / voices as f32;
        }
    }
    out
}

fn pcm(mix: &[f32]) -> Vec<i16> {
    mix.iter()
        .map(|v| (v.clamp(-1.0, 1.0) * 30000.0) as i16)
        .collect()
}

/// A background of `seconds`, with the intro added from `at` seconds when given.
fn episode(seed: u64, seconds: f64, intro: Option<(&[f32], f64)>) -> Vec<i16> {
    let mut audio = tune(seed, seconds, 0.05, 0.05, 2);
    if let Some((intro, at)) = intro {
        let from = (at * SAMPLE_RATE as f64) as usize;
        for (slot, v) in audio[from..].iter_mut().zip(intro) {
            *slot += v;
        }
    }
    pcm(&audio)
}

fn info() -> MarkInfo {
    MarkInfo {
        audio_index: 0,
        language: Some("eng".into()),
        episode_seconds: 60.0,
    }
}

fn mark_of(samples: &[i16], start: f64, end: f64) -> IntroMark {
    let stop = AtomicBool::new(false);
    let from = (start - 1.0).max(0.0);
    let lead = start - from;
    let a = (from * SAMPLE_RATE as f64) as usize;
    let b = (((end + 2.0) * SAMPLE_RATE as f64) as usize).min(samples.len());
    IntroMark::from_samples(&samples[a..b], lead, end - start, &info(), &stop).unwrap()
}

#[test]
fn an_intro_at_another_time_in_another_background_is_found_with_its_extent() {
    let intro = tune(7, 20.0, 0.9, 0.0, 6);
    let marked = episode(1, 80.0, Some((&intro, 12.0)));
    let mark = mark_of(&marked, 12.0, 32.0);
    let stop = AtomicBool::new(false);
    for (seed, at) in [(2, 5.0), (3, 25.0), (4, 41.5)] {
        let other = episode(seed, 80.0, Some((&intro, at)));
        let found = mark
            .find_in_samples(&other, &stop)
            .unwrap()
            .unwrap_or_else(|| panic!("intro at {at} not found"));
        assert!((found.start - at).abs() <= 1.0, "start {found:?} for {at}");
        assert!(
            (found.end - (at + 20.0)).abs() <= 1.0,
            "end {found:?} for {at}"
        );
        assert!(!found.partial);
    }
}

#[test]
fn an_episode_without_the_intro_offers_nothing() {
    let intro = tune(7, 20.0, 0.9, 0.0, 6);
    let marked = episode(1, 80.0, Some((&intro, 12.0)));
    let mark = mark_of(&marked, 12.0, 32.0);
    let stop = AtomicBool::new(false);
    for seed in [5, 6] {
        assert_eq!(
            mark.find_in_samples(&episode(seed, 80.0, None), &stop)
                .unwrap(),
            None
        );
    }
    // A different intro of the same length is not this one.
    let other_intro = tune(99, 20.0, 0.9, 0.0, 6);
    let other = episode(8, 80.0, Some((&other_intro, 20.0)));
    assert_eq!(mark.find_in_samples(&other, &stop).unwrap(), None);
}

#[test]
fn a_shorter_match_is_reported_as_partial() {
    let intro = tune(7, 20.0, 0.9, 0.0, 6);
    let marked = episode(1, 80.0, Some((&intro, 12.0)));
    let mark = mark_of(&marked, 12.0, 32.0);
    // Only the last 11 seconds of the intro are in this episode.
    let part = &intro[9 * SAMPLE_RATE..];
    let other = episode(3, 80.0, Some((part, 30.0)));
    let found = mark
        .find_in_samples(&other, &AtomicBool::new(false))
        .unwrap()
        .expect("the tail is found");
    assert!(found.partial);
    assert!((found.end - 41.0).abs() <= 1.5, "{found:?}");
}

#[test]
fn the_skip_ends_at_the_detected_frame_and_lead_in_does_not_count_toward_extent() {
    let mark = Fingerprint {
        hashes: (0..120).collect(),
        times: (60..180).collect(),
    };
    let target = Fingerprint {
        hashes: mark.hashes.clone(),
        times: mark.times.iter().map(|t| t + 313).collect(),
    };
    let found = matching::locate(&mark, 8.0, &target).unwrap();
    assert_eq!(found.end, (313.0 + 188.0) / FPS);
    assert_eq!(found.start, (313.0 + 51.0) / FPS - 0.5);
    assert!(found.partial);
}

#[test]
fn a_stopped_run_is_cancelled() {
    let audio = episode(1, 30.0, None);
    let stop = AtomicBool::new(true);
    assert!(fingerprint(&audio, &stop).is_none());
}

#[test]
fn a_mark_needs_sound_and_a_sensible_length() {
    let silence = vec![0i16; SAMPLE_RATE * 30];
    let stop = AtomicBool::new(false);
    assert_eq!(
        IntroMark::from_samples(&silence, 1.0, 20.0, &info(), &stop).unwrap_err(),
        IntroError::TooQuiet
    );
    let stop = Arc::new(AtomicBool::new(false));
    let missing = Path::new("no-such-file.mkv");
    assert_eq!(
        mark_file(Path::new("ffmpeg"), missing, 10.0, 12.0, &info(), &stop).unwrap_err(),
        IntroError::BadRange
    );
    assert_eq!(
        mark_file(
            Path::new("ffmpeg"),
            missing,
            10.0,
            10.0 + 400.0,
            &info(),
            &stop
        )
        .unwrap_err(),
        IntroError::BadRange
    );
}

#[test]
fn marks_are_kept_per_folder_and_survive_a_reload() {
    let intro = tune(7, 20.0, 0.9, 0.0, 6);
    let marked = episode(1, 80.0, Some((&intro, 12.0)));
    let mark = mark_of(&marked, 12.0, 32.0);
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("show a"), dir.path().join("show b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    save_at(dir.path(), &a, &mark, &AtomicBool::new(false)).unwrap();
    assert_eq!(load_mark(dir.path(), &a), Some(mark.clone()));
    assert_eq!(load_mark(dir.path(), &b), None);
    assert!(mark.hash_count() > 200 && mark.hash_count() < 20_000);
    clear_mark(dir.path(), &a).unwrap();
    assert_eq!(load_mark(dir.path(), &a), None);
}

fn stored_mark() -> IntroMark {
    IntroMark {
        version: MARK_VERSION,
        id: "0000000000000001".into(),
        seconds: MIN_MARK_SECONDS,
        episode_seconds: 90.0,
        language: Some("eng".into()),
        audio_index: 0,
        hashes: (0..100).collect(),
        times: (0..100).collect(),
    }
}

fn save_at(
    dir: &Path,
    folder: &Path,
    mark: &IntroMark,
    stop: &AtomicBool,
) -> Result<(), IntroError> {
    let media = folder.join("episode.mkv");
    if !media.exists() {
        std::fs::write(&media, b"episode").unwrap();
    }
    let episode = EpisodeIdentity::read(&media).unwrap();
    let found = Found {
        start: 5.0,
        end: 5.0 + mark.seconds,
        votes: 0,
        partial: false,
    };
    save_mark(dir, &media, &episode, mark, found, stop)
}

#[test]
fn bounded_mark_reads_reject_invalid_lengths_counts_and_frames() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("show");
    std::fs::create_dir(&folder).unwrap();
    let path = mark_path(dir.path(), &folder);
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    let original = stored_mark();
    for mut mark in [
        IntroMark {
            seconds: MAX_MARK_SECONDS + 1.0,
            ..original.clone()
        },
        IntroMark {
            episode_seconds: 2.0,
            ..original.clone()
        },
        IntroMark {
            times: vec![],
            ..original.clone()
        },
        IntroMark {
            hashes: vec![0; 10_000],
            times: vec![0; 10_000],
            ..original.clone()
        },
        original.clone(),
    ] {
        if mark == original {
            *mark.times.last_mut().unwrap() = u32::MAX;
        }
        std::fs::write(&path, serde_json::to_vec(&mark).unwrap()).unwrap();
        assert!(load_mark(dir.path(), &folder).is_none());
    }
    let mut oversized = serde_json::to_vec(&original).unwrap();
    oversized.resize(MARK_BYTES as usize + 1, b' ');
    std::fs::write(&path, oversized).unwrap();
    assert!(load_mark(dir.path(), &folder).is_none());
}

#[test]
fn bounded_cache_reads_reject_invalid_segments_and_keep_negative_answers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("result.json");
    let mark = stored_mark();
    let found = Found {
        start: 2.0,
        end: 7.0,
        votes: 100,
        partial: false,
    };
    for invalid in [
        Found {
            start: -1.0,
            ..found
        },
        Found { end: 1.0, ..found },
        Found { end: 20.0, ..found },
        Found {
            start: SEARCH_SECONDS,
            end: SEARCH_SECONDS + 1.0,
            ..found
        },
        Found {
            start: 100.0,
            end: 105.0,
            votes: 0,
            ..found
        },
    ] {
        keep_result(&path, Some(invalid));
        assert_eq!(read_result(&path, &mark), None);
    }
    keep_result(&path, Some(found));
    assert_eq!(read_result(&path, &mark), Some(Some(found)));
    keep_result(&path, None);
    assert_eq!(read_result(&path, &mark), Some(None));
    let mut oversized = std::fs::read(&path).unwrap();
    oversized.resize(RESULT_BYTES as usize + 1, b' ');
    std::fs::write(&path, oversized).unwrap();
    assert_eq!(read_result(&path, &mark), None);
    std::fs::write(&path, format!(r#"{{"version":{RESULT_VERSION}}}"#)).unwrap();
    assert_eq!(read_result(&path, &mark), None);
}

#[test]
fn replacing_an_episode_during_search_discards_the_result() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("episode.mkv");
    std::fs::write(&media, b"episode").unwrap();
    let before = EpisodeIdentity::read(&media).unwrap();
    let mark = stored_mark();
    let stop = AtomicBool::new(false);
    let result = search_and_keep(dir.path(), &media, &mark, &stop, || {
        std::fs::write(&media, b"new episode").unwrap();
        Ok(None)
    });
    assert_eq!(result, Err(IntroError::EpisodeChanged));
    assert!(!result_path(dir.path(), &media, &before, &mark).exists());
    let after = EpisodeIdentity::read(&media).unwrap();
    assert_ne!(before, after);
    assert!(!result_path(dir.path(), &media, &after, &mark).exists());
}

#[test]
fn a_legacy_marks_exact_range_survives_the_cache_layout_change() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("episode.mkv");
    std::fs::write(&media, b"episode").unwrap();
    let episode = EpisodeIdentity::read(&media).unwrap();
    let mark = IntroMark {
        version: LEGACY_MARK_VERSION,
        ..stored_mark()
    };
    let EpisodeIdentity(path, size, mtime) = &episode;
    let key =
        crate::speech::cache::cache_key(path, *size, *mtime, 0, &format!("intro-{}", mark.id));
    let flat = dir.path().join("results").join(format!("{key}.json"));
    std::fs::create_dir(flat.parent().unwrap()).unwrap();
    let found = Found {
        start: 5.0,
        end: 10.0,
        votes: 0,
        partial: false,
    };
    let kept = Kept {
        version: 1,
        found: Some(found),
    };
    std::fs::write(&flat, serde_json::to_vec(&kept).unwrap()).unwrap();

    let stop = AtomicBool::new(false);
    let (_, answer) = search_and_keep(dir.path(), &media, &mark, &stop, || {
        panic!("the marked source already has its exact range")
    })
    .unwrap();
    assert_eq!(answer, Some(found));
    assert_eq!(
        read_result(&result_path(dir.path(), &media, &episode, &mark), &mark),
        Some(Some(found))
    );
}

#[test]
fn cancelled_workers_cannot_restore_pruned_results_or_overwrite_a_newer_mark() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("show");
    let other = dir.path().join("other show");
    std::fs::create_dir(&folder).unwrap();
    std::fs::create_dir(&other).unwrap();
    let old = stored_mark();
    let new = IntroMark {
        id: "0000000000000002".into(),
        ..old.clone()
    };
    let stop = AtomicBool::new(false);
    save_at(dir.path(), &other, &old, &stop).unwrap();
    save_at(dir.path(), &folder, &old, &stop).unwrap();
    let media = folder.join("episode.mkv");
    let episode = EpisodeIdentity::read(&media).unwrap();
    let old_result = result_path(dir.path(), &media, &episode, &old);
    let new_result = result_path(dir.path(), &media, &episode, &new);
    assert!(old_result.is_file());
    stop.store(true, Ordering::SeqCst);
    save_at(dir.path(), &folder, &new, &AtomicBool::new(false)).unwrap();
    assert!(!old_result.exists());
    assert!(new_result.is_file());
    assert_eq!(
        save_at(dir.path(), &folder, &old, &stop),
        Err(IntroError::Cancelled)
    );
    assert_eq!(load_mark(dir.path(), &folder), Some(new));
    clear_mark(dir.path(), &folder).unwrap();
    prune_cached_results(dir.path(), &folder);
    assert!(!results_dir(dir.path(), &folder).exists());
    assert_eq!(
        save_at(dir.path(), &folder, &old, &stop),
        Err(IntroError::Cancelled)
    );
    assert_eq!(load_mark(dir.path(), &folder), None);
    let active = AtomicBool::new(false);
    save_at(dir.path(), &folder, &old, &active).unwrap();
    prune_cached_results(dir.path(), &folder);
    assert!(old_result.is_file());
    assert_eq!(
        std::fs::read_dir(results_dir(dir.path(), &other))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn cancellation_after_search_blocks_the_result_write_and_delete_errors_surface() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("episode.mkv");
    std::fs::write(&media, b"episode").unwrap();
    let stop = AtomicBool::new(false);
    let mark = stored_mark();
    assert_eq!(
        search_and_keep(dir.path(), &media, &mark, &stop, || {
            stop.store(true, Ordering::SeqCst);
            Ok(None)
        }),
        Err(IntroError::Cancelled)
    );
    assert!(!results_dir(dir.path(), dir.path()).exists());
    std::fs::create_dir_all(mark_path(dir.path(), dir.path())).unwrap();
    assert!(matches!(
        clear_mark(dir.path(), dir.path()),
        Err(IntroError::Store(_))
    ));
}

#[test]
fn the_stream_probe_returns_cancellation_and_probe_failures() {
    let dir = tempfile::tempdir().unwrap();
    let ffmpeg = dir.path().join("missing-ffmpeg");
    let media = dir.path().join("episode.mkv");
    let stopped = AtomicBool::new(true);
    assert_eq!(
        probe_audio(&ffmpeg, &media, &stopped),
        Err(IntroError::Cancelled)
    );
    assert!(
        matches!(probe_audio(&ffmpeg, &media, &AtomicBool::new(false)),
            Err(IntroError::Audio(error)) if error.contains("cannot run")
        )
    );
}

#[test]
fn stream_resolution_prefers_the_marked_index_among_language_matches_and_deduplicates() {
    let audio = audio_streams(
        "Input #0, mpegts, from 'file':\n\
        Stream #0:0[0x1](eng): Video: h264\n\
        Stream #0:4[0x5]: Audio: aac\n\
        Stream #0:1[0x2](eng): Audio: aac\n\
        Stream #0:3[0x4](ENG): Audio: aac\n\
        Stream #0:3[0x4](ENG): Audio: aac\n\
        Stream mapping:\n\
        Stream #0:0(eng): Audio: pcm_s16le",
    );
    let mut mark = stored_mark();
    assert_eq!(stream_candidates(&mark, &audio), ["0:1"]);
    mark.audio_index = 1;
    assert_eq!(stream_candidates(&mark, &audio), ["0:3", "0:1"]);
    mark.audio_index = 2;
    assert_eq!(stream_candidates(&mark, &audio), ["0:1", "0:4"]);
    mark.language = Some("ita".into());
    assert_eq!(stream_candidates(&mark, &audio), ["0:4", "0:1"]);
    assert_eq!(stream_candidates(&mark, &[]), ["0:a:2", "0:a:0"]);
}

#[test]
fn stream_search_tries_the_next_candidate_after_a_decode_error_or_no_match() {
    let found = Found {
        start: 5.0,
        end: 10.0,
        votes: 100,
        partial: false,
    };
    let mut tried = Vec::new();
    let result = search_streams(
        ["0:3", "0:2", "0:1"].map(str::to_owned).to_vec(),
        |stream| {
            tried.push(stream.to_owned());
            match stream {
                "0:3" => Ok(None),
                "0:2" => Err(IntroError::Audio("bad track".into())),
                _ => Ok(Some(found)),
            }
        },
    );
    assert_eq!(result, Ok(Some(found)));
    assert_eq!(tried, ["0:3", "0:2", "0:1"]);
}

#[test]
fn a_corrupt_mark_file_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("show");
    std::fs::create_dir_all(&folder).unwrap();
    let path = mark_path(dir.path(), &folder);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"{not json").unwrap();
    assert_eq!(load_mark(dir.path(), &folder), None);
}

#[test]
fn samples_are_read_across_chunk_edges() {
    let bytes: Vec<u8> = (0..100_001u32).map(|i| i as u8).collect();
    let samples = read_samples(&mut bytes.as_slice(), 1_000_000).unwrap();
    assert_eq!(samples.len(), 50_000);
    assert_eq!(samples[1], i16::from_le_bytes([2, 3]));
    let cut = read_samples(&mut bytes.as_slice(), 10).unwrap();
    assert_eq!(cut.len(), 10);
}

#[test]
fn the_frame_rate_matches_the_hop() {
    assert_eq!(FPS, 31.25);
}

#[test]
fn the_search_goes_forward_from_the_marked_file_then_wraps() {
    let items: Vec<PathBuf> = ["e1", "e2", "e3", "e4"].map(PathBuf::from).to_vec();
    let order = search_order(&items, Path::new("e2"));
    assert_eq!(order, ["e3", "e4", "e1"].map(PathBuf::from).to_vec());
    assert_eq!(search_order(&items, Path::new("other")), items);
}
