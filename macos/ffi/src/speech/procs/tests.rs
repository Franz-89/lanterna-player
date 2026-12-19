use super::*;

fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

#[test]
fn killing_the_slot_does_not_wait_for_the_process() {
    // A signal the process ignores cannot stop `kill`, but SIGKILL still ends it; the call returns
    // at once whatever the process does.
    let slot = ServerSlot::default();
    slot.set(Server::start(Path::new("/bin/sleep"), &["30".into()], None).unwrap());
    let began = Instant::now();
    slot.kill();
    assert!(began.elapsed() < Duration::from_secs(1));
}

#[test]
fn a_free_port_can_be_bound_again() {
    // Other tests ask for ports at the same time and may take this one first: try a few times.
    let bound = (0..5).any(|_| {
        let port = free_port().unwrap();
        port > 0 && std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
    });
    assert!(bound);
}

#[test]
fn a_missing_ffmpeg_is_a_failure_not_a_panic() {
    let stop = AtomicBool::new(false);
    let err = extract_chunk(
        Path::new("/no/such/ffmpeg"),
        Path::new("a.mkv"),
        0.0,
        30.0,
        0,
        &stop,
        Duration::from_secs(1),
    );
    assert!(matches!(err, Err(ExtractError::Failed(text)) if text.contains("cannot run")));
}

#[test]
fn a_stopped_extraction_kills_ffmpeg_at_once() {
    // `sleep` stands in for an ffmpeg that takes long.
    let stop = AtomicBool::new(true);
    let began = Instant::now();
    let err = extract_chunk(
        Path::new("/bin/sleep"),
        Path::new("a.mkv"),
        0.0,
        30.0,
        0,
        &stop,
        Duration::from_secs(60),
    );
    assert_eq!(err, Err(ExtractError::Stopped));
    assert!(began.elapsed() < Duration::from_secs(5));
}

/// A long-running program stands in for the server: it must end when the slot is killed.
#[test]
fn killing_the_slot_ends_the_process_and_a_dead_one_is_noticed() {
    let args: Vec<OsString> = vec!["30".into()];
    let slot = ServerSlot::default();
    assert!(slot.exited(), "an empty slot counts as gone");
    let server = Server::start(Path::new("/bin/sleep"), &args, None).unwrap();
    let pid = server.pid();
    slot.set(server);
    assert!(slot.is_running() && !slot.exited() && alive(pid));
    slot.kill();
    assert!(!slot.is_running());
    // Reaped by a thread of its own, so it takes a moment.
    let gone = Instant::now() + Duration::from_secs(5);
    while alive(pid) && Instant::now() < gone {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(pid), "the process was killed and reaped");

    // A process that ends by itself is seen as exited.
    slot.set(Server::start(Path::new("/bin/sleep"), &["0".into()], None).unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !slot.exited() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(slot.exited());
    slot.kill();
}
