use super::*;

#[test]
fn snapshots_are_numbered_under_the_lock_so_the_observer_can_drop_stale_ones() {
    struct Quiet;
    impl CastObserver for Quiet {
        fn on_snapshot(&self, _: CastSnapshot) {}
        fn on_notice(&self, _: CastNotice) {}
        fn on_left(&self, _: CastLeft) {}
        fn on_play_new_file(&self) {}
        fn on_known_tvs(&self, _: Vec<KnownTv>) {}
    }
    let shared = Shared::new(Arc::new(Quiet), None, Arc::new(Vec::new));
    let runs: Vec<Vec<u64>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    (0..200)
                        .map(|_| shared.snapshot().seq)
                        .collect::<Vec<u64>>()
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).collect()
    });
    // Each thread sees its own snapshots in increasing order, and no number is given twice.
    assert!(runs.iter().all(|r| r.windows(2).all(|w| w[0] < w[1])));
    let mut all: Vec<u64> = runs.into_iter().flatten().collect();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), 1200);
}
