use super::*;
use lanterna_core::speech::process::{ManagedChild, ServerLaunch};
use lanterna_core::speech::run::Handle;
use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

fn system(program: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .map_or_else(|| "C:/Windows".into(), PathBuf::from)
        .join("System32")
        .join(program)
}

/// A program that stands in for the server and runs for about `secs` seconds.
fn ping(secs: u32) -> Command {
    let mut command = Command::new(system("PING.EXE"));
    command
        .args(["-n", &secs.to_string(), "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    command
}

/// When the job refuses the process it is killed, not left running outside it.
#[test]
fn a_process_the_job_refuses_is_killed() {
    let mut child = ping(30)
        .creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0)
        .spawn()
        .unwrap();
    assert!(join_job_and_resume(&mut child, HANDLE::default()).is_err());
    assert!(matches!(child.try_wait(), Ok(Some(_))), "the child is gone");
}

#[test]
fn killing_the_slot_ends_the_process_and_a_dead_one_is_noticed() {
    let slot = Handle::new().slot;
    slot.set(start_in_job(ping(30)).unwrap());
    assert!(slot.is_running() && !slot.exited());
    slot.kill();
    assert!(!slot.is_running());
    // A process that ends by itself is seen as exited.
    slot.set(start_in_job(ping(1)).unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !slot.exited() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(slot.exited());
}

/// A stop that empties the slot must not return before the child has let go of its files.
#[test]
fn stopping_the_server_returns_only_when_it_released_its_file() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("model.gguf");
    let held = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .share_mode(0)
        .open(&model)
        .unwrap();
    let mut command = ping(30);
    command.stdout(Stdio::from(held));
    let slot = Handle::new().slot;
    slot.set(start_in_job(command).unwrap());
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
fn a_started_server_sees_the_given_environment() {
    let dir = tempfile::tempdir().unwrap();
    let (exe, log) = (system("cmd.exe"), dir.path().join("server.log"));
    let args: [OsString; 2] = ["/C".into(), "set".into()];
    let envs: [(OsString, Option<OsString>); 2] = [
        ("GGML_VK_VISIBLE_DEVICES".into(), Some("1".into())),
        ("PATHEXT".into(), None),
    ];
    let launch = ServerLaunch {
        exe: Path::new(&exe),
        args: &args,
        envs: &envs,
        log: Some(&log),
    };
    let mut server = start_in_job(launch.command()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !server.exited() {
        assert!(Instant::now() < deadline, "cmd.exe did not finish in time");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(server);
    let output = std::fs::read_to_string(&log).unwrap();
    let value = |name: &str| {
        output.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim_end())
        })
    };
    assert_eq!(value("GGML_VK_VISIBLE_DEVICES"), Some("1"));
    assert_ne!(value("SystemRoot"), None, "the rest is inherited");
}
