//! The commands of Lanterna, with no window: `convert`, `info`, `subtitles` and `transcribe`.
//! The programs that answer to `lanterna` in a terminal call [`run`].

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;

use clap::Parser;

pub mod args;
pub mod awake;
pub mod convert;
pub mod dirs;
pub mod files;
mod info;
mod mpv;
mod open;
pub mod output;
mod running;
pub mod sandbox;
pub mod stop;
mod words;

/// Everything asked for was done.
pub const DONE: i32 = 0;
/// Something could not be done.
pub const FAILED: i32 = 1;
/// The command was not written as it must be.
pub const USAGE: i32 = 2;
/// The command was stopped before it ended.
pub const STOPPED: i32 = 130;

/// Opens the player with these files and addresses, or with nothing.
pub type Open = Box<dyn Fn(&[PathBuf]) -> io::Result<()>>;

/// What the commands take from the program they run in.
pub struct Host {
    /// The libmpv that the app of this system plays with.
    pub libmpv: PathBuf,
    /// The `ffmpeg` shipped with the app, or found on the system.
    pub ffmpeg: Option<PathBuf>,
    pub open: Open,
}

/// Whether the first argument is for [`run`] and not a file for the player.
pub fn is_command(first: &OsStr) -> bool {
    [
        "convert",
        "info",
        "subtitles",
        "transcribe",
        "help",
        "-h",
        "--help",
        "-V",
        "--version",
    ]
    .iter()
    .any(|command| first == *command)
}

/// Runs the command in `args`, which come without the name of the program, and gives the exit
/// code. Arguments that are no command are for the player.
pub fn run(args: Vec<OsString>, host: Host) -> i32 {
    if !args.first().is_some_and(|first| is_command(first)) {
        return open::open_files(&args, &host.open);
    }
    let program = std::iter::once(OsString::from("lanterna"));
    match args::Cli::try_parse_from(program.chain(args)) {
        Ok(cli) => {
            // Before the first `ffmpeg`: it must not outlive the command.
            #[cfg(windows)]
            lanterna_core::speech::host::tie_children();
            dispatch(cli.command, &host)
        }
        // Help and version too, which go to standard output and are no failure.
        Err(e) => {
            let _ = e.print();
            e.exit_code()
        }
    }
}

fn dispatch(command: args::Command, host: &Host) -> i32 {
    use args::Command;
    // Until the command ends, the Windows player leaves its update for later.
    let _running = running::Running::mark();
    let mut out = output::Output::new(command.common().json, command.common().quiet);
    match command {
        Command::Convert(args) => convert::command(&args, host, &mut out),
        Command::Info(args) => info::run(&args, host, &mut out),
        Command::Subtitles(_) | Command::Transcribe(_) => {
            let message = "this command is not ready yet";
            out.message(&format!("lanterna: {message}"));
            out.document(&serde_json::json!({
                "made": [],
                "failed": [{"source": null, "reason": "not_ready", "message": message}],
            }));
            FAILED
        }
    }
}
