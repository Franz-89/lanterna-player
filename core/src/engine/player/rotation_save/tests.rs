use super::*;

fn identity_of_len(len: usize) -> FileIdentity {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.jpg");
    std::fs::write(&path, vec![0u8; len]).unwrap();
    FileIdentity::of(&path).unwrap()
}

fn identity() -> FileIdentity {
    identity_of_len(1)
}

fn picture(generation: u64, name: &str, loaded: u8) -> SavedFile {
    SavedFile::new(generation, PathBuf::from(name), loaded, identity())
}

fn saved(inserted_at: u64, inserted: u64) -> SaveResult {
    Ok(Saved {
        identity: identity(),
        inserted_at,
        inserted,
        unchanged: false,
    })
}

const AT_ONCE: Duration = Duration::from_millis(1);

#[test]
fn a_turn_is_written_after_the_delay_without_another_turn() {
    let mut state = RotationState::default();
    let t = Instant::now();
    state.begin(Some(picture(1, "a.jpg", 1)));
    assert!(state.next_job(t, false).is_none(), "nothing turned");
    assert!(state.turned(1, 1, t));
    assert!(state.next_job(t + AT_ONCE, false).is_none(), "not yet");
    assert_eq!(state.next_due(t), Some(t + SAVE_DELAY));
    // Another turn starts the wait again.
    assert!(state.turned(1, 2, t + SAVE_DELAY / 2));
    assert!(state.next_job(t + SAVE_DELAY, false).is_none());
    let job = state
        .next_job(t + SAVE_DELAY / 2 + SAVE_DELAY, false)
        .expect("due");
    assert_eq!((job.generation, job.orientation), (1, 3), "the net turn");
    assert!(
        state.next_job(t + SAVE_DELAY * 3, false).is_none(),
        "one at a time"
    );
}

#[test]
fn the_net_turn_is_composed_with_the_orientation_the_picture_was_loaded_with() {
    for (loaded, turns, written) in [(1, 1, 6), (6, 1, 3), (8, 3, 3), (5, 1, 2), (2, 1, 7)] {
        let mut state = RotationState::default();
        state.begin(Some(picture(1, "a.jpg", loaded)));
        state.turned(1, turns, Instant::now());
        let job = state.next_job(Instant::now(), true).unwrap();
        assert_eq!(job.orientation, written, "{loaded} turned {turns}");
    }
}

#[test]
fn turning_back_to_the_start_writes_nothing() {
    let mut state = RotationState::default();
    let t = Instant::now();
    state.begin(Some(picture(1, "a.jpg", 6)));
    assert!(state.turned(1, 1, t));
    assert!(!state.turned(1, 0, t), "nothing waits any more");
    assert!(state.next_job(t + SAVE_DELAY * 2, true).is_none());
    assert_eq!(state.next_due(t), None);
    // Four quarter turns are none.
    assert!(!state.turned(1, 4, t));
    assert!(state.next_job(t, true).is_none());
}

#[test]
fn a_turn_made_while_a_save_runs_is_written_after_it() {
    let mut state = RotationState::default();
    let t = Instant::now();
    state.begin(Some(picture(1, "a.jpg", 1)));
    state.turned(1, 1, t);
    let first = state.next_job(t + SAVE_DELAY, false).unwrap();
    assert_eq!(first.orientation, 6);
    // Turned again while the worker writes: waits, and nothing starts beside the worker.
    assert!(state.turned(1, 2, t + SAVE_DELAY));
    assert!(state.next_job(t + SAVE_DELAY * 9, true).is_none());
    assert_eq!(state.next_due(t), None);
    let after = identity_of_len(5);
    let result = Ok(Saved {
        identity: after,
        inserted_at: 0,
        inserted: 0,
        unchanged: false,
    });
    assert_eq!(state.finish(&first, result, t + SAVE_DELAY * 2), None);
    let second = state.next_job(t + SAVE_DELAY * 2, false).expect("next");
    assert_eq!(second.orientation, 3);
    // The file is the one the first save left.
    assert_eq!(second.identity, after);
}

#[test]
fn a_file_that_is_left_is_written_at_once() {
    let mut state = RotationState::default();
    let t = Instant::now();
    state.begin(Some(picture(1, "a.jpg", 1)));
    state.turned(1, 1, t);
    state.begin(Some(picture(2, "b.jpg", 1)));
    assert_eq!(state.next_due(t), Some(t));
    let job = state.next_job(t, false).expect("a.jpg is left");
    assert_eq!(
        (job.generation, job.path.as_path()),
        (1, Path::new("a.jpg"))
    );
    // The picture on screen now waits for its own turn.
    state.finish(&job, saved(0, 0), t);
    state.turned(2, 1, t);
    assert!(state.next_job(t, false).is_none());
    assert!(state.next_job(t + SAVE_DELAY, false).is_some());
}

#[test]
fn a_picture_that_is_not_saved_never_waits() {
    let mut state = RotationState::default();
    state.begin(None);
    assert!(!state.turned(1, 1, Instant::now()));
    assert!(state.next_job(Instant::now(), true).is_none());
    // A turn of the picture before is not taken for this one's.
    state.begin(Some(picture(3, "a.jpg", 1)));
    assert!(!state.turned(2, 1, Instant::now()));
}

#[test]
fn a_file_left_while_it_is_written_goes_on_with_its_next_turn_after_it() {
    let mut state = RotationState::default();
    let t = Instant::now();
    state.begin(Some(picture(1, "a.jpg", 1)));
    state.turned(1, 1, t);
    let job = state.next_job(t + SAVE_DELAY, false).unwrap();
    state.turned(1, 2, t + SAVE_DELAY);
    state.begin(Some(picture(2, "b.jpg", 1)));
    state.finish(&job, saved(0, 0), t);
    let next = state
        .next_job(t, false)
        .expect("the turn made during the save");
    assert_eq!((next.generation, next.orientation), (1, 3));
    state.finish(&next, saved(0, 0), t);
    assert!(
        state.next_job(t, true).is_none(),
        "nothing is left to write"
    );
}

#[test]
fn a_failed_save_is_told_and_not_tried_again_until_another_turn() {
    let mut state = RotationState::default();
    let t = Instant::now();
    state.begin(Some(picture(1, "a.jpg", 1)));
    state.turned(1, 1, t);
    let job = state.next_job(t + SAVE_DELAY, false).unwrap();
    state.finish(&job, Err(SaveError::ReadOnly), t);
    assert_eq!(std::mem::take(&mut state.reports), [false]);
    assert!(state.next_job(t + SAVE_DELAY * 9, true).is_none());
    assert_eq!(state.next_due(t), None);
    // Leaving it does not try again either.
    state.begin(Some(picture(2, "b.jpg", 1)));
    assert!(state.next_job(t, true).is_none());
    // Another turn of a picture that failed does.
    state.turned(2, 1, t);
    let job = state.next_job(t, true).unwrap();
    state.finish(&job, Err(SaveError::Changed), t);
    state.turned(2, 2, t);
    assert!(state.next_job(t + SAVE_DELAY, false).is_some());
}

#[test]
fn a_save_is_told_once_and_a_save_of_nothing_not_at_all() {
    let mut state = RotationState::default();
    let t = Instant::now();
    state.begin(Some(picture(1, "a.jpg", 1)));
    state.turned(1, 1, t);
    let job = state.next_job(t, true).unwrap();
    state.finish(&job, saved(0, 0), t);
    assert_eq!(std::mem::take(&mut state.reports), [true]);
    state.turned(1, 2, t);
    let job = state.next_job(t, true).unwrap();
    let nothing = Ok(Saved {
        identity: identity(),
        inserted_at: 0,
        inserted: 0,
        unchanged: true,
    });
    state.finish(&job, nothing, t);
    assert!(state.reports.is_empty());
}

#[test]
fn the_offsets_after_the_inserted_bytes_move_with_them() {
    let mut state = RotationState::default();
    let t = Instant::now();
    state.begin(Some(picture(7, "a.jpg", 1)));
    state.turned(7, 1, t);
    let job = state.next_job(t, true).unwrap();
    let shift = state.finish(&job, saved(2, 36), t).unwrap();
    assert_eq!(shift.generation, 7);
    assert_eq!(shift.apply(1), 1);
    assert_eq!(shift.apply(2), 38);
    assert_eq!(shift.apply(10_000), 10_036);
    // Written in place: nothing moves.
    state.turned(7, 2, t);
    let job = state.next_job(t, true).unwrap();
    assert_eq!(state.finish(&job, saved(0, 0), t), None);
}
