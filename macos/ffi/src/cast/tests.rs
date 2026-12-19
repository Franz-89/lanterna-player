#[test]
fn snapshots_are_numbered_under_the_lock_so_the_observer_can_drop_stale_ones() {
    struct Quiet;
    impl CastObserver for Quiet {
        fn on_snapshot(&self, _: CastSnapshot) {}
        fn on_notice(&self, _: CastNotice) {}
        fn on_left(&self, _: CastLeft) {}
        fn on_known_tvs(&self, _: Vec<KnownTv>) {}
    }
    let shared = Shared::new(Arc::new(Quiet), PathBuf::from("/nonexistent"), Box::new(Vec::new));
    let runs: Vec<Vec<u64>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..6).map(|_| scope.spawn(|| (0..200).map(|_| shared.snapshot().seq).collect::<Vec<u64>>())).collect();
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
    assert!(shared.end_cast(&mut state, CastResume::Restore, 0.0, None, false).is_none(), "nothing to leave");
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
    assert_eq!(usable_addresses(&adapters), vec![ip("192.168.50.218"), ip("10.0.0.7")]);
}

#[test]
fn only_private_ranges_are_searched() {
    let adapters = vec![adapter(
        "en0",
        &[],
        &["8.8.8.8", "172.16.0.9", "172.31.255.1", "172.32.0.1", "100.64.0.1", "10.1.1.1", "192.168.0.2", "10.1.1.1"],
    )];
    assert_eq!(usable_addresses(&adapters), vec![ip("172.16.0.9"), ip("172.31.255.1"), ip("10.1.1.1"), ip("192.168.0.2")]);
    assert!(usable_addresses(&[]).is_empty());
}

#[test]
fn this_mac_lists_its_interfaces_without_failing() {
    let adapters = local_adapters();
    assert!(adapters.iter().any(|a| a.loopback), "the loopback interface is always there: {adapters:?}");
    let _ = usable_addresses(&adapters);
}

fn ip(s: &str) -> Ipv4Addr {
    s.parse().unwrap()
}

fn device(key: &str, name: &str) -> CastDevice {
    let info = RendererInfo {
        location: format!("http://192.168.1.9/{key}"),
        server: String::new(),
        friendly_name: name.into(),
        manufacturer: String::new(),
        model_name: "OLED55C31LA".into(),
        model_number: String::new(),
        model_description: String::new(),
        udn: key.into(),
        url_base: None,
        av_transport: lc::cast::dlna::ServiceInfo { service_type: String::new(), control_url: String::new() },
        rendering_control: None,
        connection_manager: None,
    };
    describe_device(info, "192.168.1.9".parse().unwrap())
}

#[test]
fn device_names_and_models() {
    let d = device("uuid:1", "[LG] webOS TV");
    assert_eq!((d.name.as_str(), d.model.as_str(), d.key.as_str()), ("[LG] webOS TV", "OLED55C31LA", "uuid:1"));
    let d = device("uuid:2", "OLED55C31LA");
    assert_eq!(d.model, "", "the model is not repeated");
    let d = device("uuid:3", "  ");
    assert_eq!(d.name, "OLED55C31LA");
}

#[test]
fn devices_merge_by_identity_and_expire() {
    let t0 = Instant::now();
    let mut known = Vec::new();
    let mut next = 1;
    merge_devices(&mut known, vec![device("a", "TV A"), device("b", "TV B")], t0, &mut next);
    assert_eq!(known.iter().map(|k| k.id).collect::<Vec<_>>(), vec![1, 2]);
    // A is seen again (renamed), B is missed once: both stay, ids are stable.
    merge_devices(&mut known, vec![device("a", "TV A2")], t0 + Duration::from_secs(300), &mut next);
    assert_eq!(known.len(), 2);
    assert_eq!((known[0].id, known[0].device.name.as_str()), (1, "TV A2"));
    // B is not seen for longer than the TTL: gone. A new TV gets a new id.
    merge_devices(&mut known, vec![device("c", "TV C"), device("a", "TV A2")], t0 + Duration::from_secs(800), &mut next);
    let ids: Vec<_> = known.iter().map(|k| (k.id, k.device.key.as_str())).collect();
    assert_eq!(ids, vec![(1, "a"), (3, "c")]);
    merge_devices(&mut known, Vec::new(), t0 + Duration::from_secs(800 + 700), &mut next);
    assert!(known.is_empty());
}

fn found(udn: &str, name: &str, location: &str) -> CastDevice {
    let mut d = device(udn, name);
    d.info.udn = udn.into();
    d.info.location = location.into();
    d
}

fn tv(udn: &str, location: &str) -> CoreKnownTv {
    CoreKnownTv { location: location.into(), udn: udn.into(), name: udn.into() }
}

#[test]
fn a_tv_missing_from_the_search_is_listed_when_its_probe_answers() {
    let known = vec![tv("u1", "http://10.0.0.9:1819/")];
    let (devices, list) = merge_found(Vec::new(), vec![found("u1", "LG", "http://10.0.0.9:1819/")], &known);
    assert_eq!(devices.len(), 1);
    assert_eq!(list, vec![CoreKnownTv { location: "http://10.0.0.9:1819/".into(), udn: "u1".into(), name: "LG".into() }]);
    let (devices, list) = merge_found(Vec::new(), Vec::new(), &known);
    assert!(devices.is_empty(), "a TV that does not answer is not listed");
    assert_eq!(list, known, "but it stays remembered");
}

#[test]
fn the_search_wins_updates_location_and_moves_to_the_front() {
    let known = vec![tv("u2", "http://10.0.0.2/"), tv("u1", "http://10.0.0.9/")];
    let (devices, list) = merge_found(
        vec![found("u1", "New", "http://10.0.0.10/")],
        vec![found("u1", "Old", "http://10.0.0.9/")],
        &known,
    );
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "New");
    assert_eq!(list.iter().map(|t| (t.udn.as_str(), t.location.as_str())).collect::<Vec<_>>(), vec![("u1", "http://10.0.0.10/"), ("u2", "http://10.0.0.2/")]);
}

#[test]
fn the_remembered_list_is_capped() {
    let known: Vec<_> = (0..MAX_KNOWN_TVS).map(|i| tv(&format!("k{i}"), "http://x/")).collect();
    let (_, list) = merge_found(vec![found("new", "N", "http://n/")], Vec::new(), &known);
    assert_eq!(list.len(), MAX_KNOWN_TVS);
    assert_eq!(list[0].udn, "new");
    assert_eq!(list[MAX_KNOWN_TVS - 1].udn, format!("k{}", MAX_KNOWN_TVS - 2));
}

#[test]
fn host_of_a_location() {
    assert_eq!(host_ip("http://192.168.50.9:1819/"), Some(ip("192.168.50.9")));
    assert_eq!(host_ip("http://tv.local/x"), None);
    assert_eq!(host_ip("http://[fe80::1]:80/x"), None);
}

// ---- the cast mode

fn playing_machine(t: Instant) -> Machine {
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    m.on_tv(Tv::State(TransportState::Transitioning), t);
    m.on_tv(Tv::State(TransportState::Playing), t);
    m
}

#[test]
fn a_new_session_connects_then_waits_then_plays() {
    let t = Instant::now();
    let mut m = Machine::new(12.0, 100.0);
    assert_eq!((m.phase(), m.position(), m.duration()), (CastPhase::Connecting, 12.0, Some(100.0)));
    m.started(t);
    assert_eq!(m.phase(), CastPhase::Waiting);
    assert!(m.on_tv(Tv::State(TransportState::Transitioning), t).is_empty());
    assert_eq!(m.phase(), CastPhase::Waiting);
    m.on_tv(Tv::State(TransportState::Playing), t);
    assert_eq!(m.phase(), CastPhase::Playing);
    m.on_tv(Tv::State(TransportState::Paused), t);
    assert_eq!(m.phase(), CastPhase::Paused);
    m.on_tv(Tv::Position(Some(30.5), Some(120.0)), t);
    assert_eq!((m.position(), m.duration()), (30.5, Some(120.0)));
}

#[test]
fn four_seconds_of_transitioning_after_the_load_ask_to_accept_once() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    m.on_tv(Tv::State(TransportState::Transitioning), t + Duration::from_millis(500));
    assert!(m.tick(t + Duration::from_secs(3)).is_empty());
    assert_eq!(m.tick(t + Duration::from_secs(4)), vec![Effect::Hint(CastNotice::AcceptHint)]);
    assert!(m.tick(t + Duration::from_secs(5)).is_empty(), "only once");
    // Once playing, a later transition (a seek) does not bring the hint back.
    m.on_tv(Tv::State(TransportState::Playing), t + Duration::from_secs(6));
    m.on_tv(Tv::State(TransportState::Transitioning), t + Duration::from_secs(10));
    assert!(m.tick(t + Duration::from_secs(20)).is_empty());
}

#[test]
fn no_hint_when_the_tv_starts_in_time() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    m.on_tv(Tv::State(TransportState::Playing), t + Duration::from_secs(2));
    assert!(m.tick(t + Duration::from_secs(10)).is_empty());
}

#[test]
fn stopped_near_the_end_after_playing_leaves_as_ended() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.on_tv(Tv::Position(Some(98.0), Some(100.0)), t);
    assert_eq!(m.on_tv(Tv::State(TransportState::Stopped), t), vec![Effect::Leave(Leave::Ended)]);
    assert!(m.on_tv(Tv::State(TransportState::NoMedia), t).is_empty(), "leaves once");
    assert!(m.tick(t + Duration::from_secs(10)).is_empty());
}

#[test]
fn stopped_in_the_middle_leaves_only_if_it_lasts() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.on_tv(Tv::Position(Some(40.0), Some(100.0)), t);
    assert!(m.on_tv(Tv::State(TransportState::Stopped), t).is_empty());
    assert!(m.tick(t + Duration::from_secs(1)).is_empty());
    // A seek went through the stopped state and the TV plays again.
    m.on_tv(Tv::State(TransportState::Playing), t + Duration::from_millis(1500));
    assert!(m.tick(t + Duration::from_secs(5)).is_empty());
    // This time it stays stopped.
    m.on_tv(Tv::State(TransportState::Stopped), t + Duration::from_secs(6));
    assert_eq!(m.tick(t + Duration::from_secs(8)), vec![Effect::Leave(Leave::StoppedOnTv)]);
}

#[test]
fn the_stop_of_a_reload_is_not_the_end() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.on_tv(Tv::Position(Some(99.0), Some(100.0)), t);
    m.reload(t + Duration::from_secs(1)); // another audio track: the TV stops and loads again
    assert!(m.on_tv(Tv::State(TransportState::Stopped), t + Duration::from_secs(1)).is_empty());
    assert!(m.tick(t + Duration::from_secs(9)).iter().all(|e| !matches!(e, Effect::Leave(_))));
}

#[test]
fn a_late_started_does_not_undo_what_the_tv_already_reported() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    // The TV plays before the "started" report reaches the machine.
    m.on_tv(Tv::Loaded, t);
    m.on_tv(Tv::State(TransportState::Playing), t);
    m.started(t + Duration::from_secs(1));
    assert_eq!(m.phase(), CastPhase::Playing);
    assert!(m.tick(t + Duration::from_secs(30)).is_empty(), "no accept hint for a TV that plays");
    // A stop on the TV remote is still noticed.
    m.on_tv(Tv::State(TransportState::Stopped), t + Duration::from_secs(31));
    assert_eq!(m.tick(t + Duration::from_secs(34)), vec![Effect::Leave(Leave::StoppedOnTv)]);
}

#[test]
fn a_reload_waits_again_even_after_playing() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.reload(t);
    assert_eq!(m.phase(), CastPhase::Waiting);
    assert_eq!(m.tick(t + ACCEPT_HINT_AFTER), vec![Effect::Hint(CastNotice::AcceptHint)]);
    m.on_tv(Tv::Loaded, t);
    m.started(t + Duration::from_secs(5));
    assert_eq!(m.phase(), CastPhase::Playing);
}

#[test]
fn a_stop_before_anything_played_is_ignored() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    assert!(m.on_tv(Tv::State(TransportState::Stopped), t).is_empty());
    assert!(m.on_tv(Tv::State(TransportState::NoMedia), t).is_empty());
}

#[test]
fn repeated_poll_errors_mean_the_network_is_lost() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    assert!(m.on_tv(Tv::Error(CommandKind::Poll), t).is_empty());
    // The TV answered in between: the count starts again.
    m.on_tv(Tv::Position(Some(10.0), None), t);
    assert!(m.on_tv(Tv::Error(CommandKind::Poll), t).is_empty());
    assert_eq!(m.on_tv(Tv::Error(CommandKind::Poll), t), vec![Effect::Leave(Leave::Lost)]);
}

#[test]
fn command_errors() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    assert_eq!(m.on_tv(Tv::Error(CommandKind::Seek), t), vec![Effect::CommandFailed]);
    assert!(m.on_tv(Tv::Error(CommandKind::SetVolume), t).is_empty());
    assert_eq!(m.on_tv(Tv::Error(CommandKind::Load), t), vec![Effect::Leave(Leave::LoadFailed)]);
}

#[test]
fn warnings_from_the_controller() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    assert_eq!(m.on_tv(Tv::NoConnection, t), vec![Effect::Hint(CastNotice::NoConnection)]);
    assert_eq!(m.phase(), CastPhase::Error);
    m.on_tv(Tv::State(TransportState::Playing), t);
    assert_eq!(m.phase(), CastPhase::Playing, "it recovers when the TV plays");
    assert_eq!(m.on_tv(Tv::SubtitleUnavailable, t), vec![Effect::Hint(CastNotice::SubtitleUnavailable)]);
}

#[test]
fn lossy_hdr_conversions_warn_about_colors() {
    use lc::cast::Hdr;
    assert_eq!(plan_notice(&[Reason::AudioTrackNotDefault, Reason::HdrToneMapClipped(Hdr::Hdr10)]), Some(CastNotice::ColorsDiffer));
    assert_eq!(plan_notice(&[Reason::HdrToneMapFlat(Hdr::Hlg)]), Some(CastNotice::ColorsDiffer));
    assert_eq!(plan_notice(&[Reason::HdrToneMapped(Hdr::Hdr10), Reason::ImageSubtitles]), None);
    assert_eq!(plan_notice(&[]), None);
}
