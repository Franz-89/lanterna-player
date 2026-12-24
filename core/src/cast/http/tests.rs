use super::*;

#[test]
fn range_forms() {
    assert_eq!(parse_range("bytes=5-"), Some(RangeSpec::From(5)));
    assert_eq!(parse_range("bytes=5-9"), Some(RangeSpec::FromTo(5, 9)));
    assert_eq!(parse_range("bytes=-7"), Some(RangeSpec::Suffix(7)));
    assert_eq!(parse_range("Bytes= 0-0 "), Some(RangeSpec::FromTo(0, 0)));
}

#[test]
fn range_invalid_and_multiple() {
    for bad in [
        "",
        "bytes=",
        "bytes=-",
        "bytes=9-5",
        "bytes=a-b",
        "items=0-1",
        "0-1",
    ] {
        assert_eq!(parse_range(bad), None, "{bad}");
    }
    // Multiple ranges: the first one is used.
    assert_eq!(parse_range("bytes=0-1, 5-9"), Some(RangeSpec::FromTo(0, 1)));
}

#[test]
fn range_resolution() {
    assert_eq!(resolve_range(RangeSpec::From(5), 10), Some((5, 9)));
    assert_eq!(resolve_range(RangeSpec::FromTo(5, 99), 10), Some((5, 9)));
    assert_eq!(resolve_range(RangeSpec::Suffix(3), 10), Some((7, 9)));
    assert_eq!(resolve_range(RangeSpec::Suffix(30), 10), Some((0, 9)));
    assert_eq!(resolve_range(RangeSpec::From(10), 10), None);
    assert_eq!(resolve_range(RangeSpec::Suffix(0), 10), None);
    assert_eq!(resolve_range(RangeSpec::From(0), 0), None);
}

#[test]
fn live_start_forms() {
    assert_eq!(live_start(None, 1000), Some((0, false)));
    assert_eq!(
        live_start(Some(RangeSpec::From(10)), 1000),
        Some((10, true))
    );
    assert_eq!(
        live_start(Some(RangeSpec::FromTo(10, 20)), 1000),
        Some((10, true))
    );
    assert_eq!(
        live_start(Some(RangeSpec::Suffix(100)), 1000),
        Some((900, true))
    );
    assert_eq!(live_start(Some(RangeSpec::From(1000)), 1000), None);
}

#[test]
fn offset_mapping_and_hint() {
    assert_eq!(offset_to_time(100.0, 1000, 500, None), 50.0);
    assert_eq!(offset_to_time(100.0, 1000, 0, None), 0.0);
    let fresh = Some((30.0, Duration::from_secs(1)));
    let stale = Some((30.0, Duration::from_secs(4)));
    assert_eq!(offset_to_time(100.0, 1000, 500, fresh), 30.0);
    assert_eq!(offset_to_time(100.0, 1000, 500, stale), 50.0);
    assert_eq!(offset_to_time(100.0, 0, 5, None), 0.0);
}

#[test]
fn probe_zone_and_hint_matching() {
    assert!(is_probe_zone(850, 1000));
    assert!(is_probe_zone(900, 1000));
    assert!(!is_probe_zone(849, 1000));
    assert!(!is_probe_zone(0, 0));
    // A hint of 90 s on a 100 s stream is at 90 %: a request near that byte is the seek.
    assert!(hint_matches(90.0, 100.0, 1000, 900));
    assert!(hint_matches(90.0, 100.0, 1000, 925));
    assert!(!hint_matches(90.0, 100.0, 1000, 950));
    assert!(!hint_matches(10.0, 100.0, 1000, 900));
    assert!(!hint_matches(10.0, 0.0, 1000, 900));
}

#[test]
fn tail_probe() {
    assert!(is_tail_probe(990, 1000));
    assert!(is_tail_probe(999, 1000));
    assert!(!is_tail_probe(989, 1000));
    assert!(!is_tail_probe(0, 0));
}

#[test]
fn head_building() {
    let h = String::from_utf8(build_head(206, &[("Content-Length", "5".into())])).unwrap();
    assert!(h.starts_with("HTTP/1.1 206 Partial Content\r\n"));
    assert!(h.contains("Content-Length: 5\r\n"));
    assert!(h.ends_with("Connection: close\r\n\r\n"));
}

#[test]
fn peer_filter() {
    let allowed = [IpAddr::from([192, 168, 1, 5])];
    assert!(peer_allowed(&allowed, IpAddr::from([192, 168, 1, 5])));
    assert!(!peer_allowed(&allowed, IpAddr::from([192, 168, 1, 6])));
    let mapped: IpAddr = "::ffff:192.168.1.5".parse().unwrap();
    assert!(peer_allowed(&allowed, mapped));
}

#[test]
fn tokens_are_distinct_hex() {
    let (a, b) = (random_token(), random_token());
    assert_eq!(a.len(), 32);
    assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, b);
}

#[test]
fn refuse_gives_up_on_a_client_that_trickles_bytes() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let client = thread::spawn(move || {
        let mut c = TcpStream::connect(addr).unwrap();
        // One byte every 50 ms for 5 s: 100 bytes, far under the byte cap.
        for _ in 0..100 {
            if c.write_all(b"x").is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
    });
    let (stream, _) = listener.accept().unwrap();
    let started = Instant::now();
    refuse(stream, 403);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "the drain has a total deadline: {:?}",
        started.elapsed()
    );
    drop(listener);
    let _ = client.join();
}

/// A writer that times out `stalls` times, then takes at most 3 bytes per call.
struct Stalling {
    stalls: usize,
    got: Vec<u8>,
}

impl Write for Stalling {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.stalls > 0 {
            self.stalls -= 1;
            return Err(io::ErrorKind::TimedOut.into());
        }
        let n = data.len().min(3);
        self.got.extend_from_slice(&data[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn write_patiently_survives_a_paused_tv() {
    let cancel = AtomicBool::new(false);
    let mut w = Stalling {
        stalls: 5,
        got: Vec::new(),
    };
    write_patiently(&mut w, b"0123456789", &cancel, Duration::from_secs(60)).unwrap();
    assert_eq!(w.got, b"0123456789");
}

#[test]
fn write_patiently_stops_on_cancel_and_after_the_stall_limit() {
    let cancel = AtomicBool::new(true);
    let mut w = Stalling {
        stalls: 5,
        got: Vec::new(),
    };
    let e = write_patiently(&mut w, b"abc", &cancel, Duration::from_secs(60)).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::TimedOut);
    let cancel = AtomicBool::new(false);
    let mut w = Stalling {
        stalls: usize::MAX,
        got: Vec::new(),
    };
    let e = write_patiently(&mut w, b"abc", &cancel, Duration::ZERO).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::TimedOut);
}

#[test]
fn refusers_are_capped_and_slots_come_back() {
    let counter = AtomicUsize::new(0);
    for _ in 0..3 {
        assert!(try_acquire(&counter, 3));
    }
    assert!(
        !try_acquire(&counter, 3),
        "over the cap: drop the connection"
    );
    assert_eq!(
        counter.load(Ordering::SeqCst),
        3,
        "a refused try takes no slot"
    );
    counter.fetch_sub(1, Ordering::SeqCst);
    assert!(try_acquire(&counter, 3));
}

#[test]
fn remote_connections_have_their_own_budget() {
    let server = CastServer::bind(
        ServerConfig {
            bind_ip: Ipv4Addr::LOCALHOST.into(),
            allowed_peers: Vec::new(),
        },
        true,
    )
    .unwrap();
    let inner = &server.inner;
    for _ in 0..MAX_REMOTE_CONNECTIONS {
        assert!(inner.admit(false));
    }
    assert!(!inner.admit(false), "the remote budget is bounded");
    for _ in 0..MAX_CONNECTIONS {
        assert!(inner.admit(true), "the TV keeps all of its slots");
    }
    assert!(!inner.admit(true));
    inner.release(false);
    assert!(inner.admit(false));
}
