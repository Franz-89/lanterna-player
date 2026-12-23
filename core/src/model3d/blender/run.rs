//! Running Blender on one file: no window, low priority, tied to the application, stopped at once
//! when asked, when it takes too long, or when it writes too much.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::memory::Watch;
use super::{Job, blender_arguments};
use crate::common::util::temp_path;

/// The script Blender runs; written beside the user folders of the run.
const SCRIPT: &str = include_str!("convert.py");
/// The script that ends Blender when Lanterna is gone (where the system does not do it).
const WATCH_SCRIPT: &str = include_str!("watch.py");
/// The start of the name of the folder a run keeps its user folders and its scripts in.
pub(super) const HOME_PREFIX: &str = "blender-home";
/// How often the memory of the run is looked at.
const MEMORY_POLL: Duration = Duration::from_millis(500);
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
    /// The run (all its processes) used more memory than it may.
    OutOfMemory(u64),
    /// The Microsoft Store Blender ended well and its model is nowhere to be found: its files may go to the
    /// private folders of its package, which this build cannot be sure to read.
    StoreOutput,
    Io(String),
}

impl Failure {
    /// Whether the failure is about this file, so it is remembered and the file is not given to this
    /// Blender again: Blender stopped with an error or wrote nothing. Everything else (too long, too
    /// much, too much memory, cancelled, not started, a cache that cannot be written) says nothing of
    /// the file.
    pub(crate) fn is_about_the_file(&self) -> bool {
        matches!(self, Failure::Exit(..) | Failure::NoOutput)
    }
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
            Failure::OutOfMemory(limit) => {
                write!(f, "Blender used more than {} MB of memory", limit >> 20)
            }
            Failure::StoreOutput => f.write_str("the model of the Store Blender cannot be found"),
            Failure::Io(e) => write!(f, "cannot use the cache: {e}"),
        }
    }
}

/// Runs Blender on `job.source`, writing to `temp`.
pub(super) fn run(job: &Job, temp: &Path) -> Result<(), Failure> {
    if job.cancel.load(Ordering::SeqCst) {
        return Err(Failure::Cancelled);
    }
    // A folder of its own for each run: the clean-up of a run that was cancelled cannot take the
    // script of the next one with it.
    let home = temp_path(&job.slot.dir.join(HOME_PREFIX));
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
    let watch = home.join("watch.py");
    for (_, folder) in super::find::user_folders(home) {
        std::fs::create_dir_all(&folder).map_err(|e| Failure::Io(e.to_string()))?;
    }
    std::fs::write(&script, SCRIPT).map_err(|e| Failure::Io(e.to_string()))?;
    std::fs::write(&watch, WATCH_SCRIPT).map_err(|e| Failure::Io(e.to_string()))?;
    let blender = job.blender;
    let mut command = Command::new(blender.program());
    // The file is given by an absolute path in the form Blender reads (no `\\?\` prefix), and Blender
    // starts in the folder of this run, never in the folder of the model.
    let source = plain_absolute(job.source);
    // Where the system does not end Blender with its parent, a script does (not inside a Flatpak, which
    // has its own way, below).
    let watching = cfg!(unix) && blender.flatpak.is_none();
    let args = blender_arguments(
        blender,
        &source,
        watching.then_some(&watch),
        &script,
        output,
    );
    match &blender.flatpak {
        Some(app) => {
            command.args(flatpak_options(app, &source, &job.slot.dir, home));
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
        .current_dir(home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    prepare_process(&mut command);
    let mut child = command
        .spawn()
        .map_err(|e| Failure::Spawn(format!("{}: {e}", blender.program().display())))?;
    crate::common::process::children::adopt(&child);
    let pid = child.id();
    let memory = Watch::start(&child, pid, job.memory_limit);
    let out = child.stdout.take();
    let err = child.stderr.take();
    let readers: Vec<_> = [out.map(Pipe::Out), err.map(Pipe::Err)]
        .into_iter()
        .flatten()
        .map(|pipe| std::thread::spawn(move || pipe.read()))
        .collect();
    let started = Instant::now();
    let mut size_checked = Instant::now();
    let mut memory_checked = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if job.cancel.load(Ordering::SeqCst) => break Err(Failure::Cancelled),
            Ok(None) if started.elapsed() >= job.timeout => {
                break Err(Failure::TimedOut(job.timeout));
            }
            Ok(None) if memory_checked.elapsed() >= MEMORY_POLL => {
                memory_checked = Instant::now();
                if memory.peak().is_some_and(|used| used > job.memory_limit) {
                    break Err(Failure::OutOfMemory(job.memory_limit));
                }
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
    // A run that the system stopped for the memory it asked for is the memory's failure, not the file's
    // (it ends with an error or a signal, which would else be taken for the file's).
    if memory.peak().is_some_and(|used| used >= job.memory_limit) {
        return Err(Failure::OutOfMemory(job.memory_limit));
    }
    // Killed by a signal we did not send (our own kills end the run before this point): the system's
    // out-of-memory killer, whatever the looks at the memory saw.
    if killed_by_the_system(&status) {
        return Err(Failure::OutOfMemory(job.memory_limit));
    }
    if !status.success() {
        return Err(Failure::Exit(status.code(), printed));
    }
    if !output.is_file() && is_store_program(blender.program()) {
        // The packaged Blender may have written where its package keeps the files it makes.
        if let Some(found) = store_output(output) {
            move_file(&found, output).map_err(|e| Failure::Io(e.to_string()))?;
        } else {
            return Err(Failure::StoreOutput);
        }
    }
    match std::fs::metadata(output) {
        Ok(m) if m.is_file() && m.len() > 0 => {
            if m.len() > job.output_limit {
                Err(Failure::TooBig(job.output_limit))
            } else {
                Ok(())
            }
        }
        _ if is_store_program(blender.program()) => Err(Failure::StoreOutput),
        _ => Err(Failure::NoOutput),
    }
}

/// What goes before Blender's own arguments when it runs as a Flatpak: the sandbox may read the folder of the
/// file and write the folder of the slot, gets the user folders of the run, and ends with its parent
/// (the sandbox is a PID namespace of its own, so a script could not see our process id).
pub(super) fn flatpak_options(
    app: &str,
    source: &Path,
    slot_dir: &Path,
    home: &Path,
) -> Vec<String> {
    let mut options = vec!["run".to_string(), "--die-with-parent".to_string()];
    if let Some(dir) = source.parent() {
        options.push(format!("--filesystem={}:ro", dir.display()));
    }
    options.push(format!("--filesystem={}", slot_dir.display()));
    for (var, folder) in super::find::user_folders(home) {
        options.push(format!(
            "--env={}={}",
            var.to_string_lossy(),
            folder.display()
        ));
    }
    options.push(app.to_string());
    options
}

#[cfg(unix)]
fn killed_by_the_system(status: &std::process::ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    status.signal() == Some(libc::SIGKILL)
}

#[cfg(not(unix))]
fn killed_by_the_system(_status: &std::process::ExitStatus) -> bool {
    false
}

/// `path` made absolute, in the form Blender can open: on Windows without the `\\?\` prefix (a path in
/// that form is not understood by Blender).
pub(super) fn plain_absolute(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    match absolute.to_str().and_then(without_verbatim_prefix) {
        Some(plain) => PathBuf::from(plain),
        None => absolute,
    }
}

/// `\\?\C:\x` is `C:\x` and `\\?\UNC\server\share` is `\\server\share`; any other text has no such prefix.
pub(super) fn without_verbatim_prefix(path: &str) -> Option<String> {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        return Some(format!(r"\\{unc}"));
    }
    let drive = path.strip_prefix(r"\\?\")?;
    let mut chars = drive.chars();
    (chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':'))
        .then(|| drive.to_string())
}

/// Whether `program` is the Blender of the Microsoft Store (an app of the `WindowsApps` folder or its alias).
#[cfg(windows)]
pub(super) fn is_store_program(program: &Path) -> bool {
    program
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("WindowsApps"))
}

#[cfg(not(windows))]
pub(super) fn is_store_program(_program: &Path) -> bool {
    false
}

/// Where the Store Blender may have put `output` instead: under the private folder its package keeps
/// for the files it writes below `%LOCALAPPDATA%` (`Packages\BlenderFoundation.Blender_*\LocalCache\Local`).
#[cfg(windows)]
fn store_output(output: &Path) -> Option<PathBuf> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    store_copy_of(output, &local)
}

#[cfg(not(windows))]
fn store_output(_output: &Path) -> Option<PathBuf> {
    None
}

/// The file the package of the Store Blender holds in place of `output`, when `output` is under `local`.
#[cfg(windows)]
pub(super) fn store_copy_of(output: &Path, local: &Path) -> Option<PathBuf> {
    let relative = output.strip_prefix(local).ok()?;
    let packages = std::fs::read_dir(local.join("Packages")).ok()?;
    packages
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("BlenderFoundation.Blender_")
        })
        .map(|e| e.path().join("LocalCache").join("Local").join(relative))
        .find(|candidate| candidate.is_file())
}

/// Moves a file, by copying when the two places are not on one volume.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)?;
    let _ = std::fs::remove_file(from);
    Ok(())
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
