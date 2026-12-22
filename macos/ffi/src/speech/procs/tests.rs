use super::*;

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
