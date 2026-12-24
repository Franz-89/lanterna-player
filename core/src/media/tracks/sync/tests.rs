use super::*;

#[test]
fn voice_spans_of_silence_is_empty() {
    let silence = vec![0u8; FRAME_SAMPLES * 2 * 20];
    let stop = AtomicBool::new(false);
    let progress: Progress = Arc::new(|_| {});
    let spans = voice_spans(silence.as_slice(), 0.6, &stop, &progress).unwrap();
    assert!(spans.is_empty());
}

#[test]
fn progress_comes_in_steps_and_never_goes_back() {
    let stop = Arc::new(AtomicBool::new(false));
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = Arc::clone(&heard);
    let progress = stepped_progress(&stop, move |p| sink.lock().unwrap().push(p));
    for p in [0, 1, 3, 3, 19, 20, 22, 24, 25, 23, 99, 100] {
        progress(p);
    }
    assert_eq!(*heard.lock().unwrap(), [2, 18, 20, 25, 95, 100]);
}

#[test]
fn progress_is_silent_once_stopped() {
    let stop = Arc::new(AtomicBool::new(false));
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = Arc::clone(&heard);
    let progress = stepped_progress(&stop, move |p| sink.lock().unwrap().push(p));
    progress(10);
    stop.store(true, Ordering::Relaxed);
    progress(50);
    assert_eq!(*heard.lock().unwrap(), [10]);
}

#[test]
fn worker_hands_back_its_result() {
    let (tx, rx) = std::sync::mpsc::channel();
    spawn_worker(|| Ok(7), move |result| tx.send(result).unwrap()).unwrap();
    assert_eq!(rx.recv().unwrap(), Ok(7));
}

#[test]
fn worker_panic_arrives_as_an_error() {
    let (tx, rx) = std::sync::mpsc::channel();
    spawn_worker(
        || -> Result<u8, SyncError> { panic!("boom") },
        move |result| tx.send(result).unwrap(),
    )
    .unwrap();
    assert_eq!(
        rx.recv().unwrap(),
        Err(SyncError::Failed("worker panicked".into()))
    );
}
