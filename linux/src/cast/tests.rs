use super::*;

fn iface(name: &str, up: bool, address: &str) -> Interface {
    Interface {
        name: name.into(),
        up,
        loopback: false,
        point_to_point: false,
        address: address.parse().unwrap(),
    }
}

fn ip(s: &str) -> Ipv4Addr {
    s.parse().unwrap()
}

#[test]
fn interfaces_keep_real_lan_ones_only() {
    let mut lo = iface("lo", true, "127.0.0.1");
    lo.loopback = true;
    let mut vpn = iface("ppp0", true, "10.8.0.2");
    vpn.point_to_point = true;
    let all = [
        iface("enp3s0", true, "192.168.1.20"),
        iface("wlp2s0", true, "10.0.0.7"),
        iface("enp4s0", false, "192.168.5.5"),
        lo,
        vpn,
        iface("docker0", true, "172.17.0.1"),
        iface("br-1a2b3c", true, "172.18.0.1"),
        iface("virbr0", true, "192.168.122.1"),
        iface("veth12", true, "172.19.0.1"),
        iface("tailscale0", true, "100.64.0.1"),
        iface("wg0", true, "10.9.0.1"),
        iface("tun0", true, "10.10.0.1"),
        iface("enp3s0", true, "192.168.1.20"),
    ];
    assert_eq!(
        usable_addresses(&all),
        vec![ip("192.168.1.20"), ip("10.0.0.7")]
    );
}

#[test]
fn only_private_ranges_are_searched() {
    let all = [
        iface("eth0", true, "8.8.8.8"),
        iface("eth1", true, "169.254.3.4"),
        iface("eth2", true, "172.16.5.1"),
        iface("eth3", true, "172.32.0.1"),
        iface("eth4", true, "192.168.0.9"),
        iface("eth5", true, "10.255.0.1"),
    ];
    assert_eq!(
        usable_addresses(&all),
        vec![ip("172.16.5.1"), ip("192.168.0.9"), ip("10.255.0.1")]
    );
}

#[test]
fn virtual_names_are_recognised_whatever_the_case() {
    for name in [
        "docker0",
        "br-ab12",
        "virbr1",
        "vethabc",
        "vnet3",
        "tun0",
        "tap1",
        "wg0",
        "tailscale0",
        "zt5u4abc",
        "vmnet8",
        "vboxnet0",
        "lxcbr0",
        "lxdbr0",
        "podman1",
        "cni0",
        "flannel.1",
        "DOCKER0",
    ] {
        assert!(is_virtual(name), "{name}");
    }
    for name in [
        "eth0", "enp3s0", "wlan0", "wlp2s0", "br0", "bond0", "eno1", "enx0123",
    ] {
        assert!(!is_virtual(name), "{name}");
    }
}

#[test]
fn this_computer_lists_its_interfaces_without_failing() {
    let all = local_interfaces();
    println!("{all:#?}");
    println!("usable: {:?}", usable_addresses(&all));
    assert!(
        all.iter().any(|i| i.loopback),
        "the loopback interface is there"
    );
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lanterna-ffmpeg-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make(dir: &Path, name: &str, mode: u32) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

#[test]
fn ffmpeg_beside_the_program_wins_over_the_path() {
    let root = scratch("order");
    let (beside, bin, other) = (root.join("app"), root.join("bin"), root.join("other"));
    for d in [&beside, &bin, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    let near = make(&beside, "ffmpeg", 0o755);
    let on_path = make(&bin, "ffmpeg", 0o755);
    let path_var = std::env::join_paths([&other, &bin]).unwrap();
    assert_eq!(pick_ffmpeg(Some(&beside), Some(&path_var)), Some(near));
    assert_eq!(pick_ffmpeg(Some(&other), Some(&path_var)), Some(on_path));
    assert_eq!(pick_ffmpeg(None, Some(&path_var)), Some(bin.join("ffmpeg")));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_missing_or_not_runnable_ffmpeg_is_none() {
    let root = scratch("none");
    make(&root, "ffmpeg", 0o644);
    let path_var = std::env::join_paths([&root]).unwrap();
    assert_eq!(
        pick_ffmpeg(Some(&root), Some(&path_var)),
        None,
        "not executable"
    );
    assert_eq!(pick_ffmpeg(Some(&root.join("nowhere")), None), None);
    assert_eq!(pick_ffmpeg(None, None), None);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn no_encoder_without_ffmpeg_says_so() {
    assert_eq!(failure_of(&CastError::NoEncoder, true), Failure::NoFfmpeg);
    assert_eq!(failure_of(&CastError::NoEncoder, false), Failure::NoEncoder);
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
        av_transport: lanterna_core::cast::dlna::ServiceInfo {
            service_type: String::new(),
            control_url: String::new(),
        },
        rendering_control: None,
        connection_manager: None,
    };
    describe_device(info, "192.168.1.9".parse().unwrap())
}

#[test]
fn device_names_and_models() {
    let d = device("uuid:1", "[LG] webOS TV");
    assert_eq!(
        (d.name.as_str(), d.model.as_str(), d.key.as_str()),
        ("[LG] webOS TV", "OLED55C31LA", "uuid:1")
    );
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
    merge_devices(
        &mut known,
        vec![device("a", "TV A"), device("b", "TV B")],
        t0,
        &mut next,
    );
    assert_eq!(known.iter().map(|k| k.id).collect::<Vec<_>>(), vec![1, 2]);
    // A is seen again (renamed), B is missed once: both stay, ids are stable.
    merge_devices(
        &mut known,
        vec![device("a", "TV A2")],
        t0 + Duration::from_secs(300),
        &mut next,
    );
    assert_eq!(known.len(), 2);
    assert_eq!((known[0].id, known[0].device.name.as_str()), (1, "TV A2"));
    // B is not seen for longer than the TTL: gone. A new TV gets a new id.
    merge_devices(
        &mut known,
        vec![device("c", "TV C"), device("a", "TV A2")],
        t0 + Duration::from_secs(800),
        &mut next,
    );
    let ids: Vec<_> = known
        .iter()
        .map(|k| (k.id, k.device.key.as_str()))
        .collect();
    assert_eq!(ids, vec![(1, "a"), (3, "c")]);
    merge_devices(
        &mut known,
        Vec::new(),
        t0 + Duration::from_secs(800 + 700),
        &mut next,
    );
    assert!(known.is_empty());
}

fn found(udn: &str, name: &str, location: &str) -> CastDevice {
    let mut d = device(udn, name);
    d.info.udn = udn.into();
    d.info.location = location.into();
    d
}

fn tv(udn: &str, location: &str) -> KnownTv {
    KnownTv {
        location: location.into(),
        udn: udn.into(),
        name: udn.into(),
    }
}

#[test]
fn a_tv_missing_from_the_search_is_listed_when_its_probe_answers() {
    let known = vec![tv("u1", "http://10.0.0.9:1819/")];
    let (devices, list) = merge_found(
        Vec::new(),
        vec![found("u1", "LG", "http://10.0.0.9:1819/")],
        &known,
    );
    assert_eq!(devices.len(), 1);
    assert_eq!(
        list,
        vec![KnownTv {
            location: "http://10.0.0.9:1819/".into(),
            udn: "u1".into(),
            name: "LG".into()
        }]
    );
    let (devices, list) = merge_found(Vec::new(), Vec::new(), &known);
    assert!(
        devices.is_empty(),
        "a TV that does not answer is not listed"
    );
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
    assert_eq!(
        list.iter()
            .map(|t| (t.udn.as_str(), t.location.as_str()))
            .collect::<Vec<_>>(),
        vec![("u1", "http://10.0.0.10/"), ("u2", "http://10.0.0.2/")]
    );
}

#[test]
fn the_remembered_list_is_capped() {
    let known: Vec<_> = (0..MAX_KNOWN_TVS)
        .map(|i| tv(&format!("k{i}"), "http://x/"))
        .collect();
    let (_, list) = merge_found(vec![found("new", "N", "http://n/")], Vec::new(), &known);
    assert_eq!(list.len(), MAX_KNOWN_TVS);
    assert_eq!(list[0].udn, "new");
    assert_eq!(
        list[MAX_KNOWN_TVS - 1].udn,
        format!("k{}", MAX_KNOWN_TVS - 2)
    );
}

#[test]
fn host_of_a_location() {
    assert_eq!(
        host_ip("http://192.168.50.9:1819/"),
        Some(ip("192.168.50.9"))
    );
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
    assert_eq!(
        (m.phase(), m.position(), m.duration()),
        (Phase::Connecting, 12.0, Some(100.0))
    );
    m.started(t);
    assert_eq!(m.phase(), Phase::Waiting);
    assert!(
        m.on_tv(Tv::State(TransportState::Transitioning), t)
            .is_empty()
    );
    assert_eq!(m.phase(), Phase::Waiting);
    m.on_tv(Tv::State(TransportState::Playing), t);
    assert_eq!(m.phase(), Phase::Playing);
    m.on_tv(Tv::State(TransportState::Paused), t);
    assert_eq!(m.phase(), Phase::Paused);
    m.on_tv(Tv::Position(Some(30.5), Some(120.0)), t);
    assert_eq!((m.position(), m.duration()), (30.5, Some(120.0)));
    assert_eq!(Phase::Playing.key(), Key::CastStatePlaying);
}

#[test]
fn four_seconds_of_transitioning_after_the_load_ask_to_accept_once() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    m.on_tv(
        Tv::State(TransportState::Transitioning),
        t + Duration::from_millis(500),
    );
    assert!(m.tick(t + Duration::from_secs(3)).is_empty());
    assert_eq!(
        m.tick(t + Duration::from_secs(4)),
        vec![Effect::Hint(Key::CastHintAccept)]
    );
    assert!(m.tick(t + Duration::from_secs(5)).is_empty(), "only once");
    // Once playing, a later transition (a seek) does not bring the hint back.
    m.on_tv(
        Tv::State(TransportState::Playing),
        t + Duration::from_secs(6),
    );
    m.on_tv(
        Tv::State(TransportState::Transitioning),
        t + Duration::from_secs(10),
    );
    assert!(m.tick(t + Duration::from_secs(20)).is_empty());
}

#[test]
fn no_hint_when_the_tv_starts_in_time() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    m.on_tv(
        Tv::State(TransportState::Playing),
        t + Duration::from_secs(2),
    );
    assert!(m.tick(t + Duration::from_secs(10)).is_empty());
}

#[test]
fn stopped_near_the_end_after_playing_leaves_as_ended() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.on_tv(Tv::Position(Some(98.0), Some(100.0)), t);
    assert_eq!(
        m.on_tv(Tv::State(TransportState::Stopped), t),
        vec![Effect::Leave(Leave::Ended)]
    );
    assert!(
        m.on_tv(Tv::State(TransportState::NoMedia), t).is_empty(),
        "leaves once"
    );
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
    m.on_tv(
        Tv::State(TransportState::Playing),
        t + Duration::from_millis(1500),
    );
    assert!(m.tick(t + Duration::from_secs(5)).is_empty());
    // This time it stays stopped.
    m.on_tv(
        Tv::State(TransportState::Stopped),
        t + Duration::from_secs(6),
    );
    assert_eq!(
        m.tick(t + Duration::from_secs(8)),
        vec![Effect::Leave(Leave::StoppedOnTv)]
    );
}

#[test]
fn the_stop_of_a_reload_is_not_the_end() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.on_tv(Tv::Position(Some(99.0), Some(100.0)), t);
    m.reload(t + Duration::from_secs(1)); // another audio track: the TV stops and loads again
    assert!(
        m.on_tv(
            Tv::State(TransportState::Stopped),
            t + Duration::from_secs(1)
        )
        .is_empty()
    );
    assert!(
        m.tick(t + Duration::from_secs(9))
            .iter()
            .all(|e| !matches!(e, Effect::Leave(_)))
    );
}

#[test]
fn a_late_started_does_not_undo_what_the_tv_already_reported() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    // The TV plays before the "started" report reaches the machine.
    m.on_tv(Tv::Loaded, t);
    m.on_tv(Tv::State(TransportState::Playing), t);
    m.started(t + Duration::from_secs(1));
    assert_eq!(m.phase(), Phase::Playing);
    assert!(
        m.tick(t + Duration::from_secs(30)).is_empty(),
        "no accept hint for a TV that plays"
    );
    // A stop on the TV remote is still noticed.
    m.on_tv(
        Tv::State(TransportState::Stopped),
        t + Duration::from_secs(31),
    );
    assert_eq!(
        m.tick(t + Duration::from_secs(34)),
        vec![Effect::Leave(Leave::StoppedOnTv)]
    );
}

#[test]
fn a_reload_waits_again_even_after_playing() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    m.reload(t);
    assert_eq!(m.phase(), Phase::Waiting);
    assert_eq!(
        m.tick(t + ACCEPT_HINT_AFTER),
        vec![Effect::Hint(Key::CastHintAccept)]
    );
    m.on_tv(Tv::Loaded, t);
    m.started(t + Duration::from_secs(5));
    assert_eq!(m.phase(), Phase::Playing);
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
    assert_eq!(
        m.on_tv(Tv::Error(CommandKind::Poll), t),
        vec![Effect::Leave(Leave::Lost)]
    );
}

#[test]
fn command_errors() {
    let t = Instant::now();
    let mut m = playing_machine(t);
    assert_eq!(
        m.on_tv(Tv::Error(CommandKind::Seek), t),
        vec![Effect::CommandFailed]
    );
    assert!(m.on_tv(Tv::Error(CommandKind::SetVolume), t).is_empty());
    assert_eq!(
        m.on_tv(Tv::Error(CommandKind::Load), t),
        vec![Effect::Leave(Leave::LoadFailed)]
    );
}

#[test]
fn warnings_from_the_controller() {
    let t = Instant::now();
    let mut m = Machine::new(0.0, 100.0);
    m.started(t);
    assert_eq!(
        m.on_tv(Tv::NoConnection, t),
        vec![Effect::Hint(Key::CastHintNoConnection)]
    );
    assert_eq!(m.phase(), Phase::Error);
    m.on_tv(Tv::State(TransportState::Playing), t);
    assert_eq!(m.phase(), Phase::Playing, "it recovers when the TV plays");
    assert_eq!(
        m.on_tv(Tv::SubtitleUnavailable, t),
        vec![Effect::Hint(Key::CastSubtitleUnavailable)]
    );
}

#[test]
fn lossy_hdr_conversions_warn_about_colors() {
    use lanterna_core::cast::Hdr;
    assert_eq!(
        plan_notice(&[
            Reason::AudioTrackNotDefault,
            Reason::HdrToneMapClipped(Hdr::Hdr10)
        ]),
        Some(Key::CastColorsDiffer)
    );
    assert_eq!(
        plan_notice(&[Reason::HdrToneMapFlat(Hdr::Hlg)]),
        Some(Key::CastColorsDiffer)
    );
    assert_eq!(
        plan_notice(&[Reason::HdrToneMapped(Hdr::Hdr10), Reason::ImageSubtitles]),
        None
    );
    assert_eq!(plan_notice(&[]), None);
}
