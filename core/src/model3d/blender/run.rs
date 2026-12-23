//! Running Blender on one file: no window, low priority, tied to the application, stopped at once
//! when asked, when it takes too long, or when it writes too much.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::{Job, blender_arguments};

/// The script Blender runs; written beside the user folders of the run.
const SCRIPT: &str = include_str!("convert.py");
/// How much of what Blender prints is kept, for the log.
const LOG_LIMIT: u64 = 16 * 1024;
/// How often the run is looked at.
const POLL: Duration = Duration::from_millis(10);
/// How often the size of the output is looked at.
const SIZE_POLL: Duration = Duration::from_millis(100);

/// Why a run did not give a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failure {
    /// Asked to stop (another file was opened, the file was closed, the application quit).
    Cancelled,
    TimedOut(Duration),
    /// The output went past the limit.
    TooBig(u64),
    /// Blender could not be started.
    Spawn(String),
    /// Blender ended with a failure; what it printed last.
    Exit(Option<i32>, String),
    /// Blender ended well and wrote nothing.
    NoOutput,
    Io(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Cancelled => f.write_str("cancelled"),
            Failure::TimedOut(after) => write!(f, "Blender took more than {} s", after.as_secs()),
            Failure::TooBig(limit) => write!(f, "Blender wrote more than {} MB", limit >> 20),
            Failure::Spawn(e) => write!(f, "cannot start Blender: {e}"),
            Failure::Exit(code, text) => {
                let code = code.map_or_else(|| "a signal".to_string(), |c| c.to_string());
                write!(f, "Blender stopped with {code}: {text}")
            }
            Failure::NoOutput => f.write_str("Blender wrote no model"),
            Failure::Io(e) => write!(f, "cannot use the cache: {e}"),
        }
    }
}

/// Runs Blender on `job.source`, writing to `temp`.
pub(super) fn run(job: &Job, temp: &Path) -> Result<(), Failure> {
    if job.cancel.load(Ordering::SeqCst) {
        return Err(Failure::Cancelled);
    }
    let home = job.slot.dir.join("blender-home");
    // Blender names the file itself when the one it is given has no extension it knows.
    let output = PathBuf::from(format!("{}.glb", temp.display()));
    let result = run_to(job, &home, &output);
    if result.is_ok() {
        if let Err(e) = std::fs::rename(&output, temp) {
            let _ = std::fs::remove_file(&output);
            return Err(Failure::Io(e.to_string()));
        }
    } else {
        let _ = std::fs::remove_file(&output);
    }
    let _ = std::fs::remove_dir_all(&home);
    result
}

fn run_to(job: &Job, home: &Path, output: &Path) -> Result<(), Failure> {
    let script = home.join("convert.py");
    for (_, folder) in super::find::user_folders(home) {
        std::fs::create_dir_all(&folder).map_err(|e| Failure::Io(e.to_string()))?;
    }
    std::fs::write(&script, SCRIPT).map_err(|e| Failure::Io(e.to_string()))?;
    let blender = job.blender;
    let mut command = Command::new(blender.program());
    let args = blender_arguments(blender, job.source, &script, output);
    match &blender.flatpak {
        Some(app) => {
            command.arg("run");
            if let Some(dir) = job.source.parent() {
                command.arg(format!("--filesystem={}:ro", dir.display()));
            }
            command.arg(format!("--filesystem={}", job.slot.dir.display()));
            for (var, folder) in super::find::user_folders(home) {
                command.arg(format!(
                    "--env={}={}",
                    var.to_string_lossy(),
                    folder.display()
                ));
            }
            command.arg(format!("--env=LANTERNA_PARENT_PID={}", std::process::id()));
            command.arg(app);
        }
        None => {
            for (var, folder) in super::find::user_folders(home) {
                command.env(var, folder);
            }
            command.env("LANTERNA_PARENT_PID", std::process::id().to_string());
        }
    }
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    prepare_process(&mut command);
    let mut child = command
        .spawn()
        .map_err(|e| Failure::Spawn(format!("{}: {e}", blender.program().display())))?;
    crate::common::process::children::adopt(&child);
    let pid = child.id();
    let out = child.stdout.take();
    let err = child.stderr.take();
    let readers: Vec<_> = [out.map(Pipe::Out), err.map(Pipe::Err)]
        .into_iter()
        .flatten()
        .map(|pipe| std::thread::spawn(move || pipe.read()))
        .collect();
    let started = Instant::now();
    let mut size_checked = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if job.cancel.load(Ordering::SeqCst) => break Err(Failure::Cancelled),
            Ok(None) if started.elapsed() >= job.timeout => {
                break Err(Failure::TimedOut(job.timeout));
            }
            Ok(None) if size_checked.elapsed() >= SIZE_POLL => {
                size_checked = Instant::now();
                if std::fs::metadata(output).is_ok_and(|m| m.len() > job.output_limit) {
                    break Err(Failure::TooBig(job.output_limit));
                }
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(e) => break Err(Failure::Io(e.to_string())),
        }
    };
    let status = match ended {
        Ok(status) => status,
        Err(failure) => {
            kill_tree(&mut child, pid);
            // The readers end when the pipes close with the process.
            for reader in readers {
                let _ = reader.join();
            }
            return Err(failure);
        }
    };
    let mut printed = String::new();
    for reader in readers {
        if let Ok(text) = reader.join()
            && !text.is_empty()
        {
            printed.push_str(&text);
            printed.push('\n');
        }
    }
    let printed = tail(&printed);
    if !status.success() {
        return Err(Failure::Exit(status.code(), printed));
    }
    match std::fs::metadata(output) {
        Ok(m) if m.is_file() && m.len() > 0 => {
            if m.len() > job.output_limit {
                Err(Failure::TooBig(job.output_limit))
            } else {
                Ok(())
            }
        }
        _ => Err(Failure::NoOutput),
    }
}

enum Pipe {
    Out(std::process::ChildStdout),
    Err(std::process::ChildStderr),
}

impl Pipe {
    /// Everything up to the limit is kept; the rest is read and dropped so Blender never waits on a full pipe.
    fn read(self) -> String {
        match self {
            Pipe::Out(p) => drain(p),
            Pipe::Err(p) => drain(p),
        }
    }
}

fn drain(mut pipe: impl Read) -> String {
    let mut kept = Vec::new();
    let _ = pipe.by_ref().take(LOG_LIMIT).read_to_end(&mut kept);
    let _ = std::io::copy(&mut pipe, &mut std::io::sink());
    String::from_utf8_lossy(&kept).into_owned()
}

/// The last lines of what Blender printed, for the log.
fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let from = lines.len().saturating_sub(4);
    lines[from..].join(" | ")
}

#[cfg(windows)]
fn prepare_process(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    command.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn prepare_process(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // Its own group, so everything it starts goes with it; a lower priority than the player.
    command.process_group(0);
    crate::common::process::pdeathsig::die_with_parent(command);
    // SAFETY: the closure runs between fork and exec and calls only `setpriority`, which is
    // async-signal-safe.
    unsafe {
        command.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
            Ok(())
        });
    }
}

#[cfg(windows)]
fn kill_tree(child: &mut std::process::Child, _pid: u32) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn kill_tree(child: &mut std::process::Child, pid: u32) {
    // SAFETY: `killpg` takes a process group id; ours is the one the child made for itself.
    unsafe {
        libc::killpg(pid as libc::pid_t, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}
