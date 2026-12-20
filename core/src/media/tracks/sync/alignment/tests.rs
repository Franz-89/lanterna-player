use std::sync::Arc;

use super::*;

/// Uneven lengths and pauses keep a different passage from looking like the right one.
fn speech() -> Vec<(f64, f64)> {
    let mut time = 40.0;
    (0..96)
        .map(|i| {
            time += 1.0 + f64::from((i * 197 + i * i * 31) % 739) / 100.0;
            (time, time + 0.6 + f64::from((i * 47) % 210) / 100.0)
        })
        .collect()
}

fn verify(damage: impl Fn(usize, f64) -> f64, expected_variable: bool) {
    let speech = speech();
    let cues: Vec<_> = speech
        .iter()
        .enumerate()
        .map(|(i, &(a, b))| Cue::new(damage(i, a), damage(i, b), format!("Cue {i}")))
        .collect();
    let window_start = 13.0;
    let vad: Vec<_> = speech
        .iter()
        .map(|&(a, b)| (a - window_start, b - window_start))
        .collect();
    let progress: Progress = Arc::new(|_| {});
    let (fixed, correction) = align(
        &cues,
        &vad,
        window_start,
        900.0,
        &AtomicBool::new(false),
        &progress,
    )
    .unwrap();
    assert_eq!(fixed.len(), cues.len());
    assert_eq!(correction.variable, expected_variable);
    for ((a, b), (got, original)) in speech.into_iter().zip(fixed.iter().zip(&cues)) {
        assert_eq!(got.text, original.text);
        assert!(
            (got.start - a).abs() < 0.12,
            "{}: {} vs {a}",
            got.text,
            got.start
        );
        assert!((got.end - b).abs() < 0.12);
    }
}

#[test]
fn corrects_a_fixed_shift() {
    verify(|_, time| time + 7.25, false);
}

#[test]
fn corrects_pal_drift_with_a_shift() {
    verify(|_, time| time * (24_000.0 / 1001.0 / 25.0) + 2.5, true);
}

#[test]
fn corrects_a_cut_in_the_middle() {
    verify(|i, time| if i >= 48 { time + 30.0 } else { time }, true);
}

#[test]
fn rejects_silence_and_a_track_outside_the_video() {
    let cues: Vec<_> = speech()
        .into_iter()
        .map(|(a, b)| Cue::new(a + 1500.0, b + 1500.0, "test"))
        .collect();
    let progress: Progress = Arc::new(|_| {});
    assert_eq!(audio_window(&cues, 900.0), Err(Refusal::CueRange.into()));
    assert_eq!(
        align(&cues, &[], 0.0, 900.0, &AtomicBool::new(false), &progress),
        Err(Refusal::NoSpeech.into())
    );
}

#[test]
fn retains_a_fit_across_a_weak_passage_and_rejects_unrelated_speech() {
    let speech = speech();
    let cues: Vec<_> = speech
        .iter()
        .map(|&(a, b)| Cue::new(a + 4.0, b + 4.0, "test"))
        .collect();
    let sparse: Vec<_> = speech
        .iter()
        .enumerate()
        .filter_map(|(i, &span)| (!(32..64).contains(&i) || i % 4 == 0).then_some(span))
        .collect();
    let progress: Progress = Arc::new(|_| {});
    let stop = AtomicBool::new(false);
    let (_, correction) = align(&cues, &sparse, 0.0, 900.0, &stop, &progress).unwrap();
    assert!((correction.shift_ms + 4000).abs() < 150, "{correction:?}");
    // Regular noise bursts have essentially the same overlap at the fit and the nearby timings.
    let noise: Vec<_> = (0..900)
        .map(|i| (f64::from(i), f64::from(i) + 0.75))
        .collect();
    assert_eq!(
        align(&cues, &noise, 0.0, 900.0, &stop, &progress),
        Err(Refusal::PoorMatch.into())
    );
}

#[test]
fn clamps_partial_cues_and_drops_isolated_cues_beyond_the_video() {
    let speech = speech();
    let mut cues = vec![Cue::new(1.0, 2.0, "before"), Cue::new(3.0, 4.5, "partial")];
    cues.extend(
        speech
            .iter()
            .map(|&(a, b)| Cue::new(a + 4.0, b + 4.0, "test")),
    );
    let progress: Progress = Arc::new(|_| {});
    let stop = AtomicBool::new(false);
    let (fixed, _) = align(&cues, &speech, 0.0, 900.0, &stop, &progress).unwrap();
    assert!(
        fixed
            .iter()
            .all(|cue| (0.0..=900.0).contains(&cue.end) && cue.start >= 0.0)
    );
    assert!(fixed.iter().all(|cue| cue.text != "before"));
    assert!(
        fixed
            .iter()
            .any(|cue| cue.text == "partial" && cue.start == 0.0)
    );
    for i in 0..8 {
        cues.push(Cue::new(
            910.0 + f64::from(i),
            910.5 + f64::from(i),
            "after",
        ));
    }
    assert_eq!(
        align(&cues, &speech, 0.0, 900.0, &stop, &progress),
        Err(Refusal::CueRange.into())
    );
}

#[test]
fn checks_cancellation_during_alignment() {
    let speech = speech();
    let cues: Vec<_> = speech
        .iter()
        .map(|&(a, b)| Cue::new(a, b, "test"))
        .collect();
    let stop = Arc::new(AtomicBool::new(false));
    let progress: Progress = Arc::new({
        let stop = Arc::clone(&stop);
        move |value| {
            if value > 84 {
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    });
    assert_eq!(
        align(&cues, &speech, 0.0, 900.0, &stop, &progress),
        Err(SyncError::Cancelled)
    );
}
