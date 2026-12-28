use std::process::Command;

use super::hold;

/// The command line of the process `pid`, empty once it has ended and been waited for.
fn command_line(pid: u32) -> String {
    let out = Command::new("ps")
        .args(["-o", "command=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Whether the system lets this session keep it awake: not over a remote login, or in a container.
fn allowed() -> bool {
    !cfg!(target_os = "linux")
        || Command::new("systemd-inhibit")
            .args(["--what=sleep", "true"])
            .stdin(std::process::Stdio::null())
            .output()
            .is_ok_and(|out| out.status.success())
}

#[test]
fn the_helper_lives_as_long_as_the_guard() {
    if !allowed() {
        eprintln!("SKIPPED: this session cannot keep the computer awake");
        return;
    }
    let awake = hold();
    let pid = awake.helper().expect("nothing was started");
    let line = command_line(pid);
    let expected = if cfg!(target_os = "macos") {
        format!("caffeinate -i -w {}", std::process::id())
    } else {
        "systemd-inhibit --what=sleep --who=Lanterna".to_owned()
    };
    assert!(line.contains(&expected), "{line}");
    drop(awake);
    assert_eq!(command_line(pid), "");
}
