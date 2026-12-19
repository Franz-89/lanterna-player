#[test]
fn snapshots_are_numbered_under_the_lock_so_the_observer_can_drop_stale_ones() {
    struct Quiet;
    impl CastObserver for Quiet {
        fn on_snapshot(&self, _: CastSnapshot) {}
        fn on_notice(&self, _: CastNotice) {}
        fn on_left(&self, _: CastLeft) {}
        fn on_known_tvs(&self, _: Vec<KnownTv>) {}
    }
    let shared = Shared::new(
        Arc::new(Quiet),
        PathBuf::from("/nonexistent"),
        Box::new(Vec::new),
    );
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
    // A leave is numbered from the same counter, so it orders against the snapshots around it.
    let mut state = shared.lock();
    assert!(
        shared
            .end_cast(&mut state, CastResume::Restore, 0.0, None, false)
            .is_none(),
        "nothing to leave"
    );
    drop(state);
    assert_eq!(shared.snapshot().seq, 1201);
}

use super::*;

fn adapter(name: &str, flags: &[&str], addresses: &[&str]) -> AdapterInfo {
    AdapterInfo {
        name: name.into(),
        up: !flags.contains(&"down"),
        loopback: flags.contains(&"loopback"),
        point_to_point: flags.contains(&"p2p"),
        addresses: addresses.iter().map(|a| a.parse().unwrap()).collect(),
    }
}

#[test]
fn adapters_keep_real_lan_interfaces_only() {
    let adapters = vec![
        adapter("en0", &[], &["192.168.50.218", "169.254.3.4"]),
        adapter("en7", &[], &["10.0.0.7"]),
        adapter("lo0", &["loopback"], &["127.0.0.1"]),
        adapter("utun4", &["p2p"], &["10.5.0.2"]),
        adapter("bridge100", &[], &["192.168.64.1"]),
        adapter("vmnet8", &[], &["192.168.80.1"]),
        adapter("awdl0", &[], &["192.168.9.9"]),
        adapter("en1", &["down"], &["192.168.1.5"]),
        adapter("en", &[], &["192.168.7.7"]),
        adapter("en0x", &[], &["192.168.7.8"]),
    ];
    assert_eq!(
        usable_addresses(&adapters),
        vec![ip("192.168.50.218"), ip("10.0.0.7")]
    );
}

#[test]
fn only_private_ranges_are_searched() {
    let adapters = vec![adapter(
        "en0",
        &[],
        &[
            "8.8.8.8",
            "172.16.0.9",
            "172.31.255.1",
            "172.32.0.1",
            "100.64.0.1",
            "10.1.1.1",
            "192.168.0.2",
            "10.1.1.1",
        ],
    )];
    assert_eq!(
        usable_addresses(&adapters),
        vec![
            ip("172.16.0.9"),
            ip("172.31.255.1"),
            ip("10.1.1.1"),
            ip("192.168.0.2")
        ]
    );
    assert!(usable_addresses(&[]).is_empty());
}

#[test]
fn this_mac_lists_its_interfaces_without_failing() {
    let adapters = local_adapters();
    assert!(
        adapters.iter().any(|a| a.loopback),
        "the loopback interface is always there: {adapters:?}"
    );
    let _ = usable_addresses(&adapters);
}

fn ip(s: &str) -> Ipv4Addr {
    s.parse().unwrap()
}

#[test]
fn phases_and_notices_map_to_the_swift_enums() {
    assert_eq!(CastPhase::from(Phase::Connecting), CastPhase::Connecting);
    assert_eq!(CastPhase::from(Phase::Waiting), CastPhase::Waiting);
    assert_eq!(CastPhase::from(Phase::Playing), CastPhase::Playing);
    assert_eq!(CastPhase::from(Phase::Paused), CastPhase::Paused);
    assert_eq!(CastPhase::from(Phase::Error), CastPhase::Error);
    assert_eq!(CastNotice::from(Notice::AcceptHint), CastNotice::AcceptHint);
    assert_eq!(
        CastNotice::from(Notice::NoConnection),
        CastNotice::NoConnection
    );
    assert_eq!(
        CastNotice::from(Notice::SubtitleUnavailable),
        CastNotice::SubtitleUnavailable
    );
    assert_eq!(
        CastNotice::from(Notice::ColorsDiffer),
        CastNotice::ColorsDiffer
    );
}
