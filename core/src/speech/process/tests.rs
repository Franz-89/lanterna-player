use super::super::model_policy::GIB;
use super::*;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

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
    ChunkRequest {
        ffmpeg,
        media: Path::new("a.mkv"),
        start: 0.0,
        duration: 30.0,
        audio_index: 0,
        timeout,
    }
}

#[test]
fn a_missing_ffmpeg_is_a_failure_not_a_panic() {
    let stop = AtomicBool::new(false);
    let err = extract_chunk_cancellable(
        &request(Path::new("/no/such/ffmpeg"), Duration::from_secs(1)),
        &stop,
        |c| c.spawn(),
    );
    assert!(matches!(err, Err(ExtractError::Failed(text)) if text.contains("cannot run")));
}

#[cfg(unix)]
#[test]
fn a_stopped_extraction_kills_ffmpeg_at_once() {
    // `sleep` stands in for an ffmpeg that takes long.
    let stop = AtomicBool::new(true);
    let began = Instant::now();
    let err = extract_chunk_cancellable(
        &request(Path::new("/bin/sleep"), Duration::from_secs(60)),
        &stop,
        |c| c.spawn(),
    );
    assert_eq!(err, Err(ExtractError::Stopped));
    assert!(began.elapsed() < Duration::from_secs(5));
}

/// A script stands in for ffmpeg: it prints `bytes` bytes and ends with `code`.
#[cfg(unix)]
fn fake_ffmpeg(dir: &Path, bytes: usize, code: i32) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("ffmpeg");
    std::fs::write(
        &path,
        format!("#!/bin/sh\nhead -c {bytes} /dev/zero\nexit {code}\n"),
    )
    .unwrap();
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
    let err = extract_chunk_cancellable(&request(&slow, Duration::from_millis(200)), &stop, |c| {
        c.spawn()
    });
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
        extract_chunk_cancellable(&request(&ffmpeg, Duration::from_secs(10)), &stop, |c| {
            c.spawn()
        })
    };
    assert_eq!(
        run(44, 0),
        Err(ExtractError::Empty),
        "a WAV header alone has no sound"
    );
    assert!(
        matches!(run(1000, 1), Err(ExtractError::Failed(text)) if text.contains("ffmpeg failed"))
    );
    assert_eq!(run(45, 0).map(|wav| wav.len()), Ok(45));
}

#[cfg(unix)]
#[test]
fn the_spawn_argument_decides_how_ffmpeg_starts() {
    let stop = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    let ffmpeg = fake_ffmpeg(dir.path(), 100, 0);
    let prepared = AtomicBool::new(false);
    let result =
        extract_chunk_cancellable(&request(&ffmpeg, Duration::from_secs(10)), &stop, |c| {
            // The command arrives with the arguments of the chunk already set.
            prepared.store(c.get_args().count() > 0, Ordering::SeqCst);
            c.spawn()
        });
    assert!(prepared.load(Ordering::SeqCst) && result.is_ok());
    let refused =
        extract_chunk_cancellable(&request(&ffmpeg, Duration::from_secs(10)), &stop, |_| {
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
    slot.set(Fake {
        dead: false,
        kills: Arc::clone(&kills),
        drops: Arc::clone(&drops),
    });
    assert!(slot.is_running() && !slot.exited());
    slot.kill();
    slot.kill();
    assert!(!slot.is_running());
    assert_eq!(
        (kills.load(Ordering::SeqCst), drops.load(Ordering::SeqCst)),
        (1, 1)
    );
}

#[test]
fn a_dead_server_is_noticed_and_stop_and_wait_drops_it_without_the_detached_kill() {
    let (kills, drops) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let slot = ServerSlot::<Fake>::default();
    slot.set(Fake {
        dead: true,
        kills: Arc::clone(&kills),
        drops: Arc::clone(&drops),
    });
    assert!(
        slot.exited(),
        "a process that ended by itself is seen as exited"
    );
    slot.stop_and_wait();
    assert!(!slot.is_running());
    assert_eq!(
        (kills.load(Ordering::SeqCst), drops.load(Ordering::SeqCst)),
        (0, 1)
    );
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
    assert!(
        gone.load(Ordering::SeqCst),
        "is_running waited for the lock the kill held"
    );
    killer.join().unwrap();
}

#[test]
fn server_arguments_bind_to_loopback_and_force_the_processor_on_request() {
    let args = server_args(Path::new("/m/ggml.bin"), 8123, 6, false);
    let line: Vec<_> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        line.join(" "),
        "-m /m/ggml.bin --host 127.0.0.1 --port 8123 -t 6"
    );
    let cpu = server_args(Path::new("m"), 1, 2, true);
    assert_eq!(cpu.last().unwrap(), "-ng");
    assert_eq!(
        (thread_count(1), thread_count(12), thread_count(64)),
        (2, 6, 8)
    );
}

fn args(placement: Placement, threads: u32) -> String {
    llama_args(Path::new("/m/hy-mt3.gguf"), 8200, placement, threads)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn llama_args_for_the_graphics_card_offload_every_layer() {
    assert_eq!(
        args(Placement::Gpu, 6),
        "-m /m/hy-mt3.gguf --host 127.0.0.1 --port 8200 -ngl 99 -c 4096 -np 1 --no-webui"
    );
}

#[test]
fn llama_args_for_the_processor_offload_nothing_and_set_the_threads() {
    assert_eq!(
        args(Placement::Cpu, thread_count(12)),
        "-m /m/hy-mt3.gguf --host 127.0.0.1 --port 8200 -ngl 0 --device none -t 6 -c 4096 -np 1 --no-webui"
    );
}

fn card(kind: Gpu, index: u32) -> GpuInfo {
    GpuInfo {
        kind,
        name: "card".into(),
        vram: 8 * GIB,
        index,
    }
}

#[test]
fn the_servers_are_pinned_to_the_chosen_card_and_the_processor_path_hides_every_card() {
    let pin = |index: &str| {
        vec![(
            OsString::from("GGML_VK_VISIBLE_DEVICES"),
            Some(OsString::from(index)),
        )]
    };
    let unset = vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), None)];
    // A hybrid laptop: the integrated card is index 0, the chosen discrete one index 1.
    assert_eq!(
        server_env(&card(Gpu::Discrete, 1), Placement::Gpu),
        pin("1")
    );
    assert_eq!(
        server_env(&card(Gpu::Integrated, 0), Placement::Gpu),
        pin("0")
    );
    assert_eq!(server_env(&card(Gpu::Discrete, 1), Placement::Cpu), unset);
    assert_eq!(server_env(&card(Gpu::None, 0), Placement::Gpu), unset);
    assert_eq!(server_env(&card(Gpu::None, 0), Placement::Cpu), unset);
}

#[test]
fn hybrid_laptop_pins_the_discrete_index_and_the_cpu_path_hides_every_gpu() {
    // Integrated GPU at Vulkan index 0, discrete GPU chosen at index 1.
    let gpu = GpuInfo {
        kind: Gpu::Discrete,
        name: "NVIDIA RTX 4060".into(),
        vram: 8 * GIB,
        index: 1,
    };

    // GPU path pins the discrete card's Vulkan index.
    assert_eq!(
        server_env(&gpu, Placement::Gpu),
        vec![(
            OsString::from("GGML_VK_VISIBLE_DEVICES"),
            Some(OsString::from("1"))
        )]
    );
    let gpu_llama: Vec<_> = llama_args(Path::new("m.gguf"), 8200, Placement::Gpu, 6)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(gpu_llama.windows(2).any(|w| w == ["-ngl", "99"]));
    assert!(!gpu_llama.iter().any(|a| a == "--device"));

    // CPU path clears the env override and explicitly disables GPU offloading so the iGPU is never picked up.
    assert_eq!(
        server_env(&gpu, Placement::Cpu),
        vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), None)]
    );
    let cpu_llama: Vec<_> = llama_args(Path::new("m.gguf"), 8200, Placement::Cpu, 6)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(cpu_llama.windows(2).any(|w| w == ["-ngl", "0"]));
    assert!(cpu_llama.windows(2).any(|w| w == ["--device", "none"]));
    assert!(cpu_llama.windows(2).any(|w| w == ["-t", "6"]));
    let cpu_whisper = server_args(Path::new("w.bin"), 8123, 6, true);
    assert!(cpu_whisper.iter().any(|a| a == "-ng"));
}

#[test]
fn whisper_args_are_unchanged_for_the_gpu() {
    let args = server_args(Path::new("/m/ggml-turbo.bin"), 8123, 6, false);
    let line: Vec<_> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        line.join(" "),
        "-m /m/ggml-turbo.bin --host 127.0.0.1 --port 8123 -t 6"
    );
    assert!(!line.iter().any(|a| a == "-ng"));
}

#[test]
fn the_translation_server_binds_to_loopback_and_uses_the_graphics_card() {
    let line: Vec<_> = llama_args(Path::new("/m/g.gguf"), 8200, Placement::Gpu, 6)
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        line.join(" "),
        "-m /m/g.gguf --host 127.0.0.1 --port 8200 -ngl 99 -c 4096 -np 1 --no-webui"
    );
}

#[test]
fn the_processor_count_gives_half_the_threads_between_2_and_8() {
    assert_eq!(
        [
            thread_count(1),
            thread_count(4),
            thread_count(8),
            thread_count(16),
            thread_count(64)
        ],
        [2, 2, 4, 8, 8]
    );
}

#[cfg(unix)]
#[test]
fn the_first_line_ffmpeg_complains_about_reaches_the_failure_text() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let ffmpeg = dir.path().join("ffmpeg");
    std::fs::write(
        &ffmpeg,
        "#!/bin/sh\necho >&2\necho 'Invalid data found when processing input' >&2\necho 'second line' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&ffmpeg, std::fs::Permissions::from_mode(0o755)).unwrap();
    let stop = AtomicBool::new(false);
    let err = extract_chunk_cancellable(&request(&ffmpeg, Duration::from_secs(10)), &stop, |c| {
        c.spawn()
    });
    assert!(
        matches!(&err, Err(ExtractError::Failed(t)) if t.contains("Invalid data found") && !t.contains("second")),
        "{err:?}"
    );
}

#[test]
fn the_translation_server_can_get_an_api_key() {
    let line: Vec<_> =
        llama_args_with_key(Path::new("/m/g.gguf"), 8200, Placement::Gpu, 6, Some("abc"))
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
    assert_eq!(&line[line.len() - 2..], ["--api-key", "abc"]);
    assert!(!args(Placement::Gpu, 6).contains("--api-key"));
}

#[test]
fn api_keys_are_long_hex_and_differ() {
    let (a, b) = (generate_api_key(), generate_api_key());
    assert_eq!(a.len(), 32);
    assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a, b);
}

#[test]
fn a_start_whose_port_was_taken_is_repeated_on_another_port() {
    let mut ports = Vec::new();
    let got = start_with_fresh_port(3, |port| {
        ports.push(port);
        if ports.len() < 3 {
            Err(PortStartError::<()>::PortTaken)
        } else {
            Ok(port)
        }
    });
    assert_eq!(got, Ok(ports[2]));
    assert_eq!(ports.len(), 3);
}

#[test]
fn a_start_that_loses_every_port_or_fails_otherwise_stops() {
    let mut tries = 0;
    let got: Result<u16, _> = start_with_fresh_port(2, |_| {
        tries += 1;
        Err(PortStartError::<()>::PortTaken)
    });
    assert_eq!((got, tries), (Err(PortStartError::PortTaken), 2));
    let mut tries = 0;
    let got: Result<u16, _> = start_with_fresh_port(3, |_| {
        tries += 1;
        Err(PortStartError::Failed("boom"))
    });
    assert_eq!((got, tries), (Err(PortStartError::Failed("boom")), 1));
}

#[test]
fn a_port_counts_as_ours_only_when_the_child_lives_and_something_holds_it() {
    let settle = Duration::from_millis(30);
    // The child died (could not bind: an impostor holds the port).
    let impostor = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let taken = impostor.local_addr().unwrap().port();
    assert!(!confirm_port_is_ours(taken, || true, settle));
    // The child lives and the port is held (by it).
    assert!(confirm_port_is_ours(taken, || false, settle));
    // The child lives but nothing holds the port.
    drop(impostor);
    assert!(!confirm_port_is_ours(taken, || false, settle));
}

/// Whether the process `pid` exists (a killed one does until it is waited for).
#[cfg(unix)]
fn alive(pid: u32) -> bool {
    let pid = rustix::process::Pid::from_raw(pid as i32).unwrap();
    rustix::process::test_kill_process(pid).is_ok()
}

#[cfg(unix)]
fn sleeper<T: Send + 'static>(secs: &str, tie: T) -> TiedChild<T> {
    let args = [secs.into()];
    let launch = ServerLaunch {
        exe: Path::new("/bin/sleep"),
        args: &args,
        envs: &[],
        log: None,
    };
    TiedChild::new(launch.command().spawn().unwrap(), tie)
}

#[cfg(unix)]
#[test]
fn killing_the_slot_ends_the_server_without_waiting_and_a_dead_one_is_noticed() {
    let slot = ServerSlot::default();
    assert!(slot.exited(), "an empty slot counts as gone");
    let server = sleeper("30", ());
    let pid = server.pid();
    slot.set(server);
    assert!(slot.is_running() && !slot.exited() && alive(pid));
    let began = Instant::now();
    slot.kill();
    assert!(began.elapsed() < Duration::from_secs(1) && !slot.is_running());
    // It is waited for on a thread of its own, so it takes a moment.
    let deadline = Instant::now() + Duration::from_secs(10);
    while alive(pid) {
        assert!(Instant::now() < deadline, "killed and waited for");
        std::thread::sleep(Duration::from_millis(10));
    }
    // A server that ends by itself is seen as gone.
    slot.set(sleeper("0", ()));
    while !slot.exited() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
#[test]
fn stopping_a_server_waits_for_its_end_and_lets_its_tie_go() {
    struct Tie(std::sync::Arc<AtomicBool>);
    impl Drop for Tie {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let released = std::sync::Arc::new(AtomicBool::new(false));
    let slot = ServerSlot::default();
    let server = sleeper("30", Tie(std::sync::Arc::clone(&released)));
    let pid = server.pid();
    slot.set(server);
    slot.stop_and_wait();
    assert!(!alive(pid) && released.load(Ordering::SeqCst));
}

#[cfg(unix)]
#[test]
fn a_server_runs_in_its_folder_with_its_environment_and_its_log() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (exe, log) = (dir.path().join("server"), dir.path().join("server.log"));
    // Written by another process: an executable this one had open could be inherited by a child
    // forked meanwhile and refuse to run.
    let script = "#!/bin/sh\necho \"$1 $SET ${HOME:-none}\"; echo err >&2; ls\n";
    let written = Command::new("sh")
        .args(["-c", "printf '%s' \"$1\" > \"$2\"", "sh", script])
        .arg(&exe)
        .status()
        .unwrap();
    assert!(written.success());
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let args = ["one".into()];
    let envs = [("SET".into(), Some("two".into())), ("HOME".into(), None)];
    let launch = ServerLaunch {
        exe: &exe,
        args: &args,
        envs: &envs,
        log: Some(&log),
    };
    assert!(launch.command().status().unwrap().success());
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.starts_with("one two none\n"), "{text}");
    assert!(
        text.contains("err") && text.contains("server.log"),
        "{text}"
    );
}
