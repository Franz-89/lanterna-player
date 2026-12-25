use super::*;

#[test]
fn run_capture_reports_a_missing_program() {
    let missing = run_capture(
        Path::new("Z:/no/such/ffmpeg.exe"),
        &[],
        Duration::from_secs(1),
    );
    assert!(missing.unwrap_err().contains("cannot run"));
}

#[test]
fn the_probe_keeps_stream_lines_after_large_metadata_and_still_drains_stderr() {
    let stream = b"\nStream #0:1(eng): Audio: aac\n";
    let mut bytes = vec![b'x'; STDERR_LIMIT as usize + 1];
    bytes.extend(stream);
    bytes.resize(PROBE_STDERR_LIMIT as usize + 1, b'x');
    let mut input = std::io::Cursor::new(bytes);
    let stderr = read_stderr(&mut input, PROBE_STDERR_LIMIT);
    assert_eq!(stderr.len() as u64, PROBE_STDERR_LIMIT);
    assert!(stderr.contains(std::str::from_utf8(stream).unwrap()));
    assert_eq!(input.position(), PROBE_STDERR_LIMIT + 1);
}

#[cfg(windows)]
#[test]
fn run_capture_cancellable_stops_a_running_process_when_the_flag_is_set() {
    let ping = Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| "C:/Windows".into()))
        .join("System32")
        .join("PING.EXE");
    let args: Vec<OsString> = ["-n", "30", "127.0.0.1"].map(OsString::from).to_vec();
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&cancel);
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        flag.store(true, Ordering::SeqCst);
    });
    let t = Instant::now();
    assert_eq!(
        run_capture_cancellable(&ping, &args, Duration::from_secs(60), &cancel),
        Err(CANCELLED.to_string())
    );
    assert!(t.elapsed() < Duration::from_secs(5));
    stopper.join().unwrap();
    // A flag that is already set kills it before it can finish.
    assert_eq!(
        run_capture_cancellable(
            &ping,
            &args,
            Duration::from_secs(60),
            &AtomicBool::new(true)
        ),
        Err(CANCELLED.to_string())
    );
}

#[test]
fn run_capture_kills_a_slow_process_and_returns_output_of_a_fast_one() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let ffmpeg = if cfg!(windows) {
        root.join("vendor/libmpv/ffmpeg.exe")
    } else {
        std::env::var_os("PATH")
            .and_then(|p| {
                std::env::split_paths(&p)
                    .map(|d| d.join("ffmpeg"))
                    .find(|c| c.is_file())
            })
            .unwrap_or_default()
    };
    let sample = root.join("samples/h264-1080p.mp4");
    if !ffmpeg.is_file() || !sample.is_file() {
        eprintln!("SKIPPED: ffmpeg or the sample is missing");
        return;
    }
    let args = |re: bool| -> Vec<OsString> {
        let mut a: Vec<OsString> = ["-nostdin", "-v", "error"].map(OsString::from).to_vec();
        if re {
            a.push("-re".into());
        }
        a.extend(["-i".into(), sample.clone().into_os_string()]);
        a.extend(["-t", "2", "-c", "copy", "-f", "mpegts", "pipe:1"].map(OsString::from));
        a
    };
    // At the input's own pace the 2 s of video take 2 s: the timeout wins.
    let t = Instant::now();
    let err = run_capture(&ffmpeg, &args(true), Duration::from_millis(300)).unwrap_err();
    assert!(err.contains("timed out"), "{err}");
    assert!(t.elapsed() < Duration::from_secs(2));
    // At full speed it finishes well within the timeout and the bytes come back.
    let out = run_capture(&ffmpeg, &args(false), Duration::from_secs(20)).unwrap();
    assert!(
        out.len() > 1000 && out[0] == 0x47,
        "MPEG-TS starts with the sync byte"
    );
    // Setting the flag ends the run at once instead of waiting for the timeout.
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&cancel);
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        flag.store(true, Ordering::SeqCst);
    });
    let t = Instant::now();
    assert_eq!(
        run_capture_cancellable(&ffmpeg, &args(true), Duration::from_secs(30), &cancel),
        Err(CANCELLED.to_string())
    );
    assert!(t.elapsed() < Duration::from_secs(3));
    stopper.join().unwrap();
}

/// Any program that stays for some seconds, and its arguments.
pub(super) fn idle() -> (std::path::PathBuf, Vec<OsString>) {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:/Windows".into());
        let ping = Path::new(&root).join("System32").join("PING.EXE");
        (ping, ["-n", "8", "127.0.0.1"].map(OsString::from).to_vec())
    } else {
        ("sleep".into(), vec!["8".into()])
    }
}

/// As with a process inside a driver, which the system ends only when that returns.
pub(super) const NOT_KILLED: Ending = Ending {
    kill: |_| Ok(()),
    patience: Duration::from_millis(300),
};

#[test]
fn a_process_that_does_not_end_is_left_behind() {
    let (program, args) = idle();
    for cancelled in [false, true] {
        let cancel = AtomicBool::new(false);
        let limits = Limits {
            timeout: Duration::from_millis(if cancelled { 60_000 } else { 300 }),
            stderr: STDERR_LIMIT,
            ending: NOT_KILLED,
        };
        let read =
            |mut out: std::process::ChildStdout| std::io::copy(&mut out, &mut std::io::sink());
        let start = Instant::now();
        let result = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(300));
                cancel.store(cancelled, Ordering::SeqCst);
            });
            run_pipes(&program, &args, limits, &cancel, read, spawn_adopted)
        });
        let why = result.map(|_| ()).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(3), "{why}");
        assert_eq!(why == CANCELLED, cancelled, "{why}");
    }
}
