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
    save_mark(dir.path(), &a, &mark).unwrap();
    assert_eq!(load_mark(dir.path(), &a), Some(mark.clone()));
    assert_eq!(load_mark(dir.path(), &b), None);
    assert!(mark.hash_count() > 200 && mark.hash_count() < 20_000);
    clear_mark(dir.path(), &a);
    assert_eq!(load_mark(dir.path(), &a), None);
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
