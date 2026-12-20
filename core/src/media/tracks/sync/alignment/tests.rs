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
    assert_eq!(audio_window(&cues, 900.0), Err(SyncError::Unreliable));
    assert_eq!(
        align(&cues, &[], 0.0, 900.0, &AtomicBool::new(false), &progress),
        Err(SyncError::Unreliable)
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
            if value > 78 {
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    });
    assert_eq!(
        align(&cues, &speech, 0.0, 900.0, &stop, &progress),
        Err(SyncError::Cancelled)
    );
}
