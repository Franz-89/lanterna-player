use std::sync::{Mutex, mpsc};

use super::*;
use crate::MediaKind;
use crate::library::recent_tracker::RecentTracker;

fn worker(
    dir: &std::path::Path,
) -> (
    Worker,
    mpsc::Receiver<(u64, Vec<RecentEntry>)>,
    mpsc::Receiver<()>,
) {
    let (list_tx, list_rx) = mpsc::channel();
    let list_tx = Mutex::new(list_tx);
    let (stop_tx, stop_rx) = mpsc::channel();
    let worker = Worker::start(
        dir.to_path_buf(),
        move |generation, entries| {
            let _ = list_tx.lock().unwrap().send((generation, entries));
        },
        move || {
            let _ = stop_tx.send(());
        },
    )
    .unwrap();
    (worker, list_rx, stop_rx)
}

fn progress_of(path: &std::path::Path) -> Progress {
    RecentTracker::default()
        .loaded_file(
            path.to_str().unwrap(),
            MediaKind::Video,
            100.0,
            Some(30.0),
            true,
            Duration::ZERO,
        )
        .current
        .unwrap()
}

#[test]
fn an_address_is_stored_as_it_is_and_a_relative_file_becomes_absolute() {
    let address = PathBuf::from("https://user:pw@example.com/v/a.mp4?t=1");
    assert_eq!(absolute_media_path(address.clone()), address);
    assert!(absolute_media_path(PathBuf::from("clip.mkv")).is_absolute());
}

#[test]
fn the_clock_never_goes_back() {
    let first = now();
    assert!(now() >= first);
}

#[test]
fn touch_saves_and_answers_with_its_generation_then_clear_empties() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.mkv");
    std::fs::write(&file, b"x").unwrap();
    let (worker, answers, stopped) = worker(dir.path());
    worker.send(Request::Touch(progress_of(&file), 3));
    let (generation, entries) = answers.recv().unwrap();
    assert_eq!((generation, entries.len()), (3, 1));
    assert_eq!(entries[0].path, file);
    assert_eq!(RecentList::load(dir.path()).existing_entries().len(), 1);
    worker.send(Request::Clear(4));
    let (generation, entries) = answers.recv().unwrap();
    assert_eq!((generation, entries.len()), (4, 0));
    worker.stop().unwrap().join().unwrap();
    assert!(stopped.try_recv().is_ok());
}

#[test]
fn refresh_keeps_the_list_and_stop_waits_for_what_came_before() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.mkv");
    std::fs::write(&file, b"x").unwrap();
    let (worker, answers, _stopped) = worker(dir.path());
    worker.send(Request::Touch(progress_of(&file), 1));
    worker.send(Request::Refresh(2));
    worker.stop().unwrap().join().unwrap();
    let heard: Vec<u64> = answers.try_iter().map(|(g, _)| g).collect();
    assert_eq!(heard, [1, 2]);
}
