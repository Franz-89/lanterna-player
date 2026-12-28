//! The commands as a program of their own. It is built as `lanterna-cli`, since `lanterna` is the
//! player's name in the build folder.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use lanterna_cli::Host;

fn main() {
    let args = std::env::args_os().skip(1).collect();
    std::process::exit(lanterna_cli::run(args, host()));
}

/// The folder the player is installed in: one up from this program's, as it is packed in
/// `bin`, or its own in a build folder.
#[cfg(windows)]
fn install_dir() -> PathBuf {
    let own = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
        .unwrap_or_default();
    match own.parent() {
        Some(up) if up.join("lanterna.exe").is_file() => up.to_path_buf(),
        _ => own,
    }
}

/// Whether the two paths lead to one file that is there.
#[cfg(windows)]
fn same_file(one: &std::path::Path, other: &std::path::Path) -> bool {
    matches!((one.canonicalize(), other.canonicalize()), (Ok(one), Ok(other)) if one == other)
}

/// The path the environment variable `name` gives, as the tests do.
fn named(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The libmpv and `ffmpeg` beside the installed player, or those the environment names.
#[cfg(windows)]
fn host() -> Host {
    let dir = install_dir();
    let ffmpeg = Some(dir.join("ffmpeg.exe")).filter(|path| path.is_file());
    Host {
        libmpv: named("LANTERNA_MPV_DLL").unwrap_or_else(|| dir.join("libmpv-2.dll")),
        ffmpeg: named("LANTERNA_FFMPEG").or(ffmpeg),
        open: Box::new(open),
    }
}

/// Starts the player on its own: it outlives the terminal, and a running one takes the files.
#[cfg(windows)]
fn open(files: &[PathBuf]) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;

    const DETACHED_PROCESS: u32 = 0x8;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
    let player = install_dir().join("lanterna.exe");
    // The command has the player's name: without the player beside it, it would start itself
    // again and again.
    if std::env::current_exe().is_ok_and(|own| same_file(&own, &player)) {
        return Err(std::io::Error::other(
            "the player is not installed with this command",
        ));
    }
    let mut player = Command::new(player);
    for file in files {
        let address = file.to_str().is_some_and(|text| text.contains("://"));
        if address {
            player.arg(file);
        } else {
            player.arg(std::path::absolute(file)?);
        }
    }
    keep_standard_handles();
    player
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()?;
    Ok(())
}

/// Keeps the pipes of this command from the programs it starts. Windows hands a child every
/// handle that can be inherited, whatever its own streams are: a shell reading what the command
/// says would wait for as long as the player stayed open.
#[cfg(windows)]
#[allow(unsafe_code)]
fn keep_standard_handles() {
    use windows::Win32::Foundation::{HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation};
    use windows::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };

    for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: both calls take a handle of this process and write no memory of ours; a handle
        // that is not there is an error, which leaves nothing to inherit.
        unsafe {
            if let Ok(handle) = GetStdHandle(stream) {
                let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
            }
        }
    }
}

#[cfg(all(test, windows))]
#[path = "main/tests.rs"]
mod tests;

/// The libmpv and `ffmpeg` of the installed app, or those the environment names.
#[cfg(not(windows))]
fn host() -> Host {
    #[cfg(target_os = "macos")]
    let (libmpv, ffmpeg) = {
        let frameworks = PathBuf::from("/Applications/Lanterna.app/Contents/Frameworks");
        let ffmpeg = Some(frameworks.join("ffmpeg")).filter(|path| path.is_file());
        (frameworks.join("libmpv.2.dylib"), ffmpeg)
    };
    #[cfg(not(target_os = "macos"))]
    let (libmpv, ffmpeg) = {
        let ffmpeg = std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join("ffmpeg"))
                .find(|path| path.is_file())
        });
        (PathBuf::from("libmpv.so.2"), ffmpeg)
    };
    Host {
        libmpv: named("LANTERNA_MPV_DLL").unwrap_or(libmpv),
        ffmpeg: named("LANTERNA_FFMPEG").or(ffmpeg),
        open: Box::new(open),
    }
}

#[cfg(target_os = "macos")]
fn open(files: &[PathBuf]) -> std::io::Result<()> {
    let status = Command::new("/usr/bin/open")
        .args(["-b", "io.github.franz-89.lanterna"])
        .args(files)
        .stdin(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("Lanterna.app could not be opened"))
    }
}

/// Starts the player in a group of its own, so Ctrl+C in this terminal does not reach it.
#[cfg(all(unix, not(target_os = "macos")))]
fn open(files: &[PathBuf]) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;

    Command::new("lanterna")
        .args(files)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    Ok(())
}
