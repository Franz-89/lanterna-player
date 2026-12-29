use std::time::Duration;

use super::*;
use crate::speech::model_policy::GIB;
use crate::speech::run::Handle;

fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

fn run_watchdog(parent: u32, child: u32, start: &str) {
    let status = Command::new("/bin/sh")
        .arg("-c")
        .arg(watchdog_script(parent, child, start))
        .status()
        .unwrap();
    // `kill` not being reached is the answer of the script when the pid is not ours.
    let _ = status;
}

#[test]
fn the_watchdog_leaves_a_process_that_reused_the_pid_alone() {
    let mut other = Command::new("/bin/sleep").arg("30").spawn().unwrap();
    // The recorded start time is not this process's: as if the pid had been reused.
    run_watchdog(std::process::id(), other.id(), "Thu Jan  1 00:00:00 1970");
    assert!(alive(other.id()), "an unrelated process must not be killed");
    let _ = other.kill();
    let _ = other.wait();
}

#[test]
fn the_watchdog_kills_the_child_once_lanterna_is_gone() {
    let mut child = Command::new("/bin/sleep").arg("30").spawn().unwrap();
    let start = process_start(child.id()).expect("start time");
    // A parent pid that does not exist: Lanterna is already gone.
    run_watchdog(2_000_000_000, child.id(), &start);
    assert_eq!(child.wait().unwrap().code(), None, "ended by a signal");
}

#[test]
fn apple_silicon_counts_as_a_full_gpu() {
    assert_eq!(
        probe().gpu.kind == Gpu::Discrete,
        cfg!(target_arch = "aarch64")
    );
}

#[test]
fn the_gpu_may_use_two_thirds_of_the_ram() {
    assert_eq!(gpu_budget(8 * GIB), 8 * GIB / 3 * 2);
    assert!(gpu_budget(16 * GIB) > 10 * GIB && gpu_budget(16 * GIB) < 11 * GIB);
    assert_eq!(gpu_budget(0), 0);
}

#[test]
fn an_intel_mac_has_no_gpu_for_the_engines() {
    let intel = hardware_from(false, "Intel(R) Core(TM) i7".into(), 16 * GIB);
    assert_eq!(
        (intel.gpu, intel.cpu.ram_total),
        (GpuInfo::none(), 16 * GIB)
    );
    let apple = hardware_from(true, "Apple M2".into(), 16 * GIB);
    assert_eq!(
        (apple.gpu.kind, apple.gpu.vram),
        (Gpu::Discrete, gpu_budget(16 * GIB))
    );
    assert_eq!(apple.gpu.name, "Apple M2");
}

#[test]
fn this_mac_is_read() {
    let hw = probe();
    assert!(hw.cpu.ram_total >= 2 * GIB);
    if cfg!(target_arch = "aarch64") {
        assert!(hw.gpu.name.starts_with("Apple"), "{}", hw.gpu.name);
    }
}

/// A long-running program stands in for the server: it runs in its own folder with its own
/// environment, and ends when it is dropped.
#[test]
fn a_server_is_started_and_ends_with_its_slot() {
    let args = ["30".into()];
    let launch = ServerLaunch {
        exe: Path::new("/bin/sleep"),
        args: &args,
        envs: &[],
        log: None,
    };
    let handle = Handle::<TiedChild>::new();
    let server = start_server(&launch).unwrap();
    let pid = server.pid() as libc::pid_t;
    handle.slot.set(server);
    // SAFETY: signal 0 only checks that the process exists.
    let alive = || unsafe { libc::kill(pid, 0) == 0 };
    assert!(alive() && !handle.slot.exited());
    handle.slot.stop_and_wait();
    assert!(!alive());
}

#[test]
fn a_server_gets_no_vulkan_variable() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("server.log");
    let name = "GGML_VK_VISIBLE_DEVICES";
    let launch = ServerLaunch {
        exe: Path::new("/usr/bin/env"),
        args: &[],
        envs: &[(name.into(), Some("0".into()))],
        log: Some(&log),
    };
    let slot = Handle::<TiedChild>::new().slot;
    slot.set(start_server(&launch).unwrap());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !slot.exited() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let environment = std::fs::read_to_string(&log).unwrap();
    assert!(environment.contains("PATH=") && !environment.contains(name));
}

/// Ctrl+C in a terminal signals every process of the group of the program. The test runs itself
/// again in a group of its own, which it can signal without ending the other tests.
#[test]
fn the_watchdog_is_not_ended_by_ctrl_c() {
    use std::os::unix::process::CommandExt;

    const INSIDE: &str = "LANTERNA_WATCHDOG_TEST";
    if std::env::var_os(INSIDE).is_none() {
        let name = std::thread::current().name().unwrap().to_owned();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([name.as_str(), "--exact"])
            .env(INSIDE, "1")
            .process_group(0)
            .status()
            .unwrap();
        assert!(status.success(), "{status:?}");
        return;
    }
    extern "C" fn stay(_: libc::c_int) {}
    // SAFETY: the handler does nothing; a child of this process gets the default one back.
    unsafe { libc::signal(libc::SIGINT, stay as *const () as libc::sighandler_t) };
    // The server, out of the way of the signal as one that pays it no heed.
    let mut server = Command::new("/bin/sleep")
        .arg("30")
        .process_group(0)
        .spawn()
        .unwrap();
    let start = process_start(server.id()).unwrap();
    let script = watchdog_script(std::process::id(), server.id(), &start);
    let mut watchdog = watchdog(&script).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    // SAFETY: the group of this process holds it and the watchdog, and no other test.
    unsafe { libc::killpg(libc::getpgrp(), libc::SIGINT) };
    std::thread::sleep(Duration::from_millis(300));
    let ended = watchdog.try_wait().unwrap();
    let _ = watchdog.kill();
    let _ = watchdog.wait();
    let _ = server.kill();
    let _ = server.wait();
    assert!(ended.is_none(), "{ended:?}");
}
