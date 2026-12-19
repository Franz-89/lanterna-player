use super::*;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

#[test]
fn a_free_port_can_be_bound_again() {
    // Other tests ask for ports at the same time and may take this one first: try a few times.
    let bound = (0..5).any(|_| {
        let port = free_port().unwrap();
        port > 0 && std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
    });
    assert!(bound);
}

fn request<'a>(ffmpeg: &'a Path, timeout: Duration) -> ChunkRequest<'a> {
    ChunkRequest { ffmpeg, media: Path::new("a.mkv"), start: 0.0, duration: 30.0, audio_index: 0, timeout }
}

#[test]
fn a_missing_ffmpeg_is_a_failure_not_a_panic() {
    let stop = AtomicBool::new(false);
    let err = extract_chunk_cancellable(&request(Path::new("/no/such/ffmpeg"), Duration::from_secs(1)), &stop, |c| {
        c.spawn()
    });
    assert!(matches!(err, Err(ExtractError::Failed(text)) if text.contains("cannot run")));
}

#[cfg(unix)]
#[test]
fn a_stopped_extraction_kills_ffmpeg_at_once() {
    // `sleep` stands in for an ffmpeg that takes long.
    let stop = AtomicBool::new(true);
    let began = Instant::now();
    let err = extract_chunk_cancellable(&request(Path::new("/bin/sleep"), Duration::from_secs(60)), &stop, |c| c.spawn());
    assert_eq!(err, Err(ExtractError::Stopped));
    assert!(began.elapsed() < Duration::from_secs(5));
}

/// A script stands in for ffmpeg: it prints `bytes` bytes and ends with `code`.
#[cfg(unix)]
fn fake_ffmpeg(dir: &Path, bytes: usize, code: i32) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("ffmpeg");
    std::fs::write(&path, format!("#!/bin/sh\nhead -c {bytes} /dev/zero\nexit {code}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn a_chunk_that_runs_too_long_is_killed_and_reported() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let slow = dir.path().join("slow");
    std::fs::write(&slow, "#!/bin/sh\nexec sleep 30\n").unwrap();
    std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
    let stop = AtomicBool::new(false);
    let began = Instant::now();
    let err = extract_chunk_cancellable(&request(&slow, Duration::from_millis(200)), &stop, |c| c.spawn());
    assert!(matches!(err, Err(ExtractError::Failed(text)) if text.contains("timed out")));
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[cfg(unix)]
#[test]
fn a_header_only_wav_is_empty_a_failing_ffmpeg_fails_and_audio_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let run = |bytes, code| {
        let ffmpeg = fake_ffmpeg(dir.path(), bytes, code);
        extract_chunk_cancellable(&request(&ffmpeg, Duration::from_secs(10)), &stop, |c| c.spawn())
    };
    assert_eq!(run(44, 0), Err(ExtractError::Empty), "a WAV header alone has no sound");
    assert!(matches!(run(1000, 1), Err(ExtractError::Failed(text)) if text.contains("ffmpeg failed")));
    assert_eq!(run(45, 0).map(|wav| wav.len()), Ok(45));
}

#[cfg(unix)]
#[test]
fn the_spawn_argument_decides_how_ffmpeg_starts() {
    let stop = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    let ffmpeg = fake_ffmpeg(dir.path(), 100, 0);
    let prepared = AtomicBool::new(false);
    let result = extract_chunk_cancellable(&request(&ffmpeg, Duration::from_secs(10)), &stop, |c| {
        // The command arrives with the arguments of the chunk already set.
        prepared.store(c.get_args().count() > 0, Ordering::SeqCst);
        c.spawn()
    });
    assert!(prepared.load(Ordering::SeqCst) && result.is_ok());
    let refused = extract_chunk_cancellable(&request(&ffmpeg, Duration::from_secs(10)), &stop, |_| {
        Err(io::Error::other("refused"))
    });
    assert!(matches!(refused, Err(ExtractError::Failed(text)) if text.contains("refused")));
}

/// A child that only counts what is done to it.
struct Fake {
    dead: bool,
    kills: Arc<AtomicUsize>,
    drops: Arc<AtomicUsize>,
}

impl ManagedChild for Fake {
    const WAITS_FOR_EXIT: bool = false;
    fn exited(&mut self) -> bool {
        self.dead
    }
    fn kill(self) {
        self.kills.fetch_add(1, Ordering::SeqCst);
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn an_empty_slot_counts_as_gone_and_killing_takes_the_server_out_once() {
    let (kills, drops) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let slot = ServerSlot::<Fake>::default();
    assert!(slot.exited(), "an empty slot counts as gone");
    assert!(!slot.is_running());
    slot.set(Fake { dead: false, kills: Arc::clone(&kills), drops: Arc::clone(&drops) });
    assert!(slot.is_running() && !slot.exited());
    slot.kill();
    slot.kill();
    assert!(!slot.is_running());
    assert_eq!((kills.load(Ordering::SeqCst), drops.load(Ordering::SeqCst)), (1, 1));
}

#[test]
fn a_dead_server_is_noticed_and_stop_and_wait_drops_it_without_the_detached_kill() {
    let (kills, drops) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let slot = ServerSlot::<Fake>::default();
    slot.set(Fake { dead: true, kills: Arc::clone(&kills), drops: Arc::clone(&drops) });
    assert!(slot.exited(), "a process that ended by itself is seen as exited");
    slot.stop_and_wait();
    assert!(!slot.is_running());
    assert_eq!((kills.load(Ordering::SeqCst), drops.load(Ordering::SeqCst)), (0, 1));
}

/// A child whose kill waits for the exit: the slot stays locked meanwhile.
struct Blocking(Arc<AtomicBool>);

impl ManagedChild for Blocking {
    const WAITS_FOR_EXIT: bool = true;
    fn exited(&mut self) -> bool {
        false
    }
    fn kill(self) {
        std::thread::sleep(Duration::from_millis(300));
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn a_slot_of_waiting_children_stays_locked_until_the_child_is_gone() {
    let gone = Arc::new(AtomicBool::new(false));
    let slot = Arc::new(ServerSlot::<Blocking>::default());
    slot.set(Blocking(Arc::clone(&gone)));
    let killer = {
        let slot = Arc::clone(&slot);
        std::thread::spawn(move || slot.kill())
    };
    std::thread::sleep(Duration::from_millis(100));
    // Another thread that sees the slot empty knows the child is gone.
    assert!(!slot.is_running());
    assert!(gone.load(Ordering::SeqCst), "is_running waited for the lock the kill held");
    killer.join().unwrap();
}
