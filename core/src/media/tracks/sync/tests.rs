use super::*;

#[test]
fn voice_spans_of_silence_is_empty() {
    let silence = vec![0u8; FRAME_SAMPLES * 2 * 20];
    let stop = AtomicBool::new(false);
    let progress: Progress = Arc::new(|_| {});
    let spans = voice_spans(silence.as_slice(), 0.6, &stop, &progress).unwrap();
    assert!(spans.is_empty());
}
