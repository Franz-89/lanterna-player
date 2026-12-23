//! Keeps the servers of the speech features from outliving Lanterna.

use std::process::{Child, Command, Stdio};

/// When the process `pid` started, as `ps` words it (one-second resolution), or `None` when there is
/// no such process. A pid that was reused by another process has another start time.
fn process_start(pid: u32) -> Option<String> {
    let out = Command::new("/bin/ps")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    // Only the line end goes: `ps` pads the text, and the shell's command substitution keeps the padding.
    let text = String::from_utf8_lossy(&out.stdout)
        .trim_end_matches(['\n', '\r'])
        .to_string();
    (out.status.success() && !text.trim().is_empty()).then_some(text)
}

/// The shell script of the watchdog: waits until Lanterna (`parent`) or the child is gone, then kills
/// the child with SIGKILL, but only while `child` still is the process that started at `start`. A pid
/// that was reused by an unrelated process is left alone, and the loop ends when it notices.
fn watchdog_script(parent: u32, child: u32, start: &str) -> String {
    let same = format!("[ \"$(LC_ALL=C /bin/ps -o lstart= -p {child} 2>/dev/null)\" = '{start}' ]");
    format!(
        "while kill -0 {parent} 2>/dev/null && {same}; do sleep 1; done; {same} && kill -9 {child} 2>/dev/null"
    )
}

/// Makes a child end with Lanterna, so that a crash or a forced quit cannot leave a server behind. macOS has no "die with the parent" flag: a small watchdog shell, detached from the
/// app, kills the child as soon as Lanterna is gone.
pub fn die_with_parent(child: &Child) {
    let Some(start) = process_start(child.id()) else {
        // Already gone: nothing to watch, and its pid may be reused at any time.
        return;
    };
    let script = watchdog_script(std::process::id(), child.id(), &start);
    let _ = Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|mut watchdog| {
            // Reaped once it ends; it only ends after the child or Lanterna is gone.
            let _ = std::thread::Builder::new()
                .name("lanterna-speech-watchdog".into())
                .spawn(move || {
                    let _ = watchdog.wait();
                });
        });
}

#[cfg(test)]
mod tests;
