use super::*;

#[test]
fn subnet_requires_matching_destination_and_private_peer() {
    let local = Ipv4Addr::new(192, 168, 10, 7);
    let subnet = RemoteNetwork::new(local, 25).unwrap();
    assert!(subnet.allows(local.into(), "192.168.10.126".parse().unwrap()));
    assert!(!subnet.allows(local.into(), "192.168.10.128".parse().unwrap()));
    assert!(!subnet.allows(local.into(), "8.8.8.8".parse().unwrap()));
    assert!(!subnet.allows("192.168.10.8".parse().unwrap(), local.into()));
    assert!(subnet.allows(Ipv4Addr::LOCALHOST.into(), Ipv4Addr::LOCALHOST.into()));
    assert!(!subnet.allows(Ipv4Addr::LOCALHOST.into(), local.into()));
    assert!(RemoteNetwork::new(local, 0).is_none());
}

#[test]
fn wrong_code_quota_is_per_peer_and_expires() {
    let mut budget = WrongCodes::default();
    let now = Instant::now();
    let peer = Ipv4Addr::new(10, 0, 0, 1).into();
    for _ in 0..WRONG_LIMIT {
        assert_eq!(budget.check(peer, now, || false), Err(404));
    }
    assert_eq!(
        budget.check(peer, now, || panic!("blocked peers cannot test a code")),
        Err(429)
    );
    assert_eq!(
        budget.check(Ipv4Addr::new(10, 0, 0, 2).into(), now, || false),
        Err(404)
    );
    assert_eq!(budget.check(peer, now + WRONG_WINDOW, || true), Ok(()));
}

#[test]
fn full_wrong_code_table_still_accepts_the_right_code_and_evicts_the_oldest() {
    let mut budget = WrongCodes::default();
    let start = Instant::now();
    let peer = |n: u32| IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + n));
    for n in 0..MAX_WRONG_PEERS as u32 {
        let at = start + Duration::from_millis(u64::from(n));
        assert_eq!(budget.check(peer(n), at, || false), Err(404));
    }
    let now = start + Duration::from_secs(1);
    assert_eq!(budget.check(peer(1000), now, || true), Ok(()));
    assert_eq!(budget.0.len(), MAX_WRONG_PEERS);
    assert_eq!(budget.check(peer(1001), now, || false), Err(404));
    assert_eq!(budget.0.len(), MAX_WRONG_PEERS);
    assert!(
        !budget.0.contains_key(&peer(0)),
        "the oldest entry is evicted"
    );
    assert!(budget.0.contains_key(&peer(1001)));
}

#[test]
fn commands_validate_numbers_and_track_ids() {
    for command in [
        RemoteCommand::SeekTo(-1.0),
        RemoteCommand::SeekTo(f64::INFINITY),
        RemoteCommand::SeekRelative(-601.0),
        RemoteCommand::Volume(131.0),
        RemoteCommand::Speed(0.0),
        RemoteCommand::Audio(0),
        RemoteCommand::Subtitle(Some(-1)),
    ] {
        assert!(!command.valid(), "{command:?}");
    }
    for command in [
        RemoteCommand::SeekTo(3600.0),
        RemoteCommand::SeekRelative(-10.0),
        RemoteCommand::Volume(130.0),
        RemoteCommand::Speed(1.25),
        RemoteCommand::Subtitle(None),
    ] {
        assert!(command.valid(), "{command:?}");
    }
}

#[test]
fn qr_holds_the_longest_pairing_link_and_nothing_longer() {
    let address = "http://192.168.10.77:65432/r/00112233445566778899aabbccddeeff/";
    assert!(qr::encode(address).is_some());
    assert!(qr::encode(&"a".repeat(78)).is_some());
    assert!(qr::encode(&"a".repeat(79)).is_none());
}
