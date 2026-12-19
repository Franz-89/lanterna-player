use super::*;
use std::time::Instant;

#[test]
fn a_missing_ffmpeg_is_a_failure_not_a_panic() {
    let stop = AtomicBool::new(false);
    let err = extract_chunk(
        Path::new("Z:/no/ffmpeg.exe"),
        Path::new("a.mkv"),
        0.0,
        30.0,
        0,
        &stop,
        Duration::from_secs(1),
    );
    assert!(matches!(err, Err(ExtractError::Failed(text)) if text.contains("cannot run")));
}

/// When the job refuses the process it is killed, not left running outside it.
#[test]
fn a_process_the_job_refuses_is_killed() {
    let system = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:/Windows".into());
    let mut child = Command::new(system.join("System32").join("PING.EXE"))
        .args(["-n", "30", "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0)
        .spawn()
        .unwrap();
    assert!(join_job_and_resume(&mut child, HANDLE::default()).is_err());
    assert!(matches!(child.try_wait(), Ok(Some(_))), "the child is gone");
}

/// A long-running program stands in for the server: the job must end it when the slot is killed.
#[test]
fn killing_the_slot_ends_the_process_and_a_dead_one_is_noticed() {
    let system = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:/Windows".into());
    let ping = system.join("System32").join("PING.EXE");
    let args: Vec<OsString> = ["-n", "30", "127.0.0.1"].map(Into::into).to_vec();
    let slot = ServerSlot::default();
    assert!(slot.exited(), "an empty slot counts as gone");
    slot.set(Server::start(&ping, &args, &[], None).unwrap());
    assert!(slot.is_running() && !slot.exited());
    slot.kill();
    assert!(!slot.is_running());

    // A process that ends by itself is seen as exited.
    let quick: Vec<OsString> = ["-n", "1", "127.0.0.1"].map(Into::into).to_vec();
    slot.set(Server::start(&ping, &quick, &[], None).unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !slot.exited() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(slot.exited());
    slot.kill();
}

/// A cancellation that empties the slot must not return before the child has let go of its files.
#[test]
fn killing_the_slot_returns_only_when_the_child_released_its_file() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("model.gguf");
    std::fs::write(&model, b"model").unwrap();
    let held = std::fs::OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(&model)
        .unwrap();
    let system = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:/Windows".into());
    let args: Vec<OsString> = ["-n", "30", "127.0.0.1"].map(Into::into).to_vec();
    let slot = ServerSlot::default();
    slot.set(
        Server::start(
            &system.join("System32").join("PING.EXE"),
            &args,
            &[],
            Some(held),
        )
        .unwrap(),
    );
    assert!(
        std::fs::remove_file(&model).is_err(),
        "the child holds the file"
    );
    slot.stop_and_wait();
    assert!(
        std::fs::remove_file(&model).is_ok(),
        "the slot is empty and the child is gone"
    );
}

#[test]
fn a_started_server_sees_the_given_environment_and_not_the_parents() {
    struct EnvGuard {
        key: &'static str,
        prev: Option<OsString>,
    }
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            // SAFETY: restoring a test-only env override after the child processes have exited.
            unsafe {
                match &self.prev {
                    Some(v) => std::env::set_var(self.key, v),
                    None => std::env::remove_var(self.key),
                }
            }
        }
    }

    let key = "GGML_VK_VISIBLE_DEVICES";
    let _guard = EnvGuard {
        key,
        prev: std::env::var_os(key),
    };
    // SAFETY: isolated to this test; no other test reads `GGML_VK_VISIBLE_DEVICES`.
    unsafe { std::env::set_var(key, "9") };

    let dir = tempfile::tempdir().unwrap();
    let system = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:/Windows".into());
    let cmd = system.join("System32").join("cmd.exe");
    let args: Vec<OsString> = ["/C", "set"].map(Into::into).to_vec();

    let run_and_find = |name: &str, envs: &[(OsString, Option<OsString>)]| -> Option<String> {
        let log_path = dir.path().join(name);
        let log = File::create(&log_path).unwrap();
        let mut server = Server::start(&cmd, &args, envs, Some(log)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !server.exited() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(server.exited(), "cmd.exe did not finish in time");
        drop(server);
        let output = std::fs::read_to_string(&log_path).unwrap();
        output.lines().find_map(|line| {
            let (k, v) = line.split_once('=')?;
            k.eq_ignore_ascii_case(key)
                .then(|| v.trim_end().to_string())
        })
    };

    // Explicit value overrides the parent's "9".
    let pinned = run_and_find(
        "pinned.log",
        &[(OsString::from(key), Some(OsString::from("1")))],
    );
    assert_eq!(pinned.as_deref(), Some("1"));

    // `None` removes the variable so the parent's "9" is not inherited.
    let removed = run_and_find("removed.log", &[(OsString::from(key), None)]);
    assert_eq!(removed, None);
}
