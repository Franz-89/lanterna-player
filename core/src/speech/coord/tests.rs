use super::*;
use std::sync::Arc;
use std::time::Instant;

#[test]
fn only_the_newest_run_of_an_entry_writes_and_a_stopped_one_never_does() {
    let stop = AtomicBool::new(false);
    let old = Claim::new("entry-a");
    assert_eq!(old.write(&stop, || 1), Some(1));
    let new = Claim::new("entry-a");
    assert_eq!(old.write(&stop, || 2), None, "superseded");
    assert_eq!(new.write(&stop, || 3), Some(3));
    let other = Claim::new("entry-b");
    assert_eq!(other.write(&stop, || 4), Some(4), "entries are independent");
    assert_eq!(new.write(&stop, || 5), Some(5));
    stop.store(true, Ordering::SeqCst);
    assert_eq!(new.write(&stop, || 6), None, "stopped");
}

#[test]
fn a_new_run_waits_for_a_write_in_progress() {
    let stop = Arc::new(AtomicBool::new(false));
    let old = Claim::new("entry-c");
    let (started, finished) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (s, f, st) = (
        Arc::clone(&started),
        Arc::clone(&finished),
        Arc::clone(&stop),
    );
    let writer = std::thread::spawn(move || {
        old.write(&st, || {
            s.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(200));
            f.store(true, Ordering::SeqCst);
        })
    });
    while !started.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let _new = Claim::new("entry-c");
    assert!(
        finished.load(Ordering::SeqCst),
        "the claim came after the write ended"
    );
    assert!(writer.join().unwrap().is_some());
}

#[test]
fn the_feed_wakes_a_waiter_and_tells_whether_the_text_can_still_grow() {
    let feed = Arc::new(Feed::default());
    assert!(!feed.active_for("k"));
    let first = feed.started();
    assert!(
        feed.active_for("k"),
        "a run that has not named its entry yet may be the one"
    );
    feed.entry(first, "other");
    assert!(!feed.active_for("k") && feed.active_for("other"));
    feed.entry(first, "k");
    let seen = feed.version();
    let waker = Arc::clone(&feed);
    let thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        waker.grew();
    });
    let began = Instant::now();
    let now = feed.wait_change(seen, Duration::from_secs(10));
    assert!(now > seen && began.elapsed() < Duration::from_secs(5));
    thread.join().unwrap();
    assert_eq!(
        feed.wait_change(now, Duration::from_millis(50)),
        now,
        "nothing happened: the wait times out"
    );
    // A run that ends after a newer one began does not end the newer one.
    let second = feed.started();
    feed.ended(first);
    assert!(feed.active_for("k"));
    feed.ended(second);
    assert!(!feed.active_for("k"));
}
