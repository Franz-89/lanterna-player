//! The command line of the app: the app's program runs the commands when it is started for them.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use lanterna_cli::Host;

/// Runs the command in `args`, which come without the name of the program, with the libmpv and
/// `ffmpeg` of the app, and gives the exit code. Files for the player are opened in `bundle`.
#[uniffi::export]
pub fn run_command(
    args: Vec<String>,
    libmpv: String,
    ffmpeg: Option<String>,
    bundle: String,
) -> i32 {
    // A closed pipe is no error. A Rust program ignores the signal on its own, this one is not.
    // SAFETY: only the way one signal is handled changes, before any thread of the command starts.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    let host = Host {
        libmpv: libmpv.into(),
        ffmpeg: ffmpeg.map(PathBuf::from),
        open: Box::new(move |files| open(&bundle, files)),
    };
    let code = lanterna_cli::run(args.into_iter().map(Into::into).collect(), host);
    // The program that called does not flush what Rust still holds.
    let _ = io::stdout().flush();
    code
}

/// Starts the app of `bundle` with `files`; a running one takes them.
fn open(bundle: &str, files: &[PathBuf]) -> io::Result<()> {
    if open_command(bundle, files)?.status()?.success() {
        Ok(())
    } else {
        Err(io::Error::other("Lanterna.app could not be opened"))
    }
}

/// The command that opens `files` in `bundle`. Paths are made whole, so that none reads as an
/// option; addresses stay as they are.
fn open_command(bundle: &str, files: &[PathBuf]) -> io::Result<Command> {
    let mut command = Command::new("/usr/bin/open");
    command.arg("-a").arg(bundle).stdin(Stdio::null());
    for file in files {
        if is_address(file) {
            command.arg(file);
        } else {
            command.arg(std::path::absolute(file)?);
        }
    }
    Ok(command)
}

fn is_address(file: &Path) -> bool {
    file.to_str().is_some_and(|text| text.contains("://"))
}

#[cfg(test)]
mod tests;
