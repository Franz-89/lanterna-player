//! Parks the mapped uninstaller image on the same volume and reaps it after process exit.
use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::FOLDERID_System;

use crate::fs_ops::Scratch;
use crate::win::known_folder;

const CLEANUP: &str = r"
$exe = Join-Path $env:LANTERNA_CLEANUP_DIR 'lanterna-uninstall.exe'
$process = Get-Process -Id ([int]$env:LANTERNA_CLEANUP_PID) -ErrorAction SilentlyContinue
if ($process) { $process.WaitForExit() }
for ($i = 0; $i -lt 40; $i++) {
    try {
        if ([IO.File]::Exists($exe)) { [IO.File]::Delete($exe) }
        [IO.Directory]::Delete($env:LANTERNA_CLEANUP_DIR)
        exit 0
    } catch { Start-Sleep -Milliseconds 250 }
}
exit 1
";

pub(crate) fn while_parked(exe: &Path, parent: &Path, prefix: &str,
    uninstall: impl FnOnce() -> io::Result<()>) -> io::Result<()>
{
    let scratch = Scratch::new(parent, prefix)?;
    let parked = scratch.path().join("lanterna-uninstall.exe");
    fs::rename(exe, &parked)?;
    let result = schedule(scratch.path()).and_then(|()| uninstall());
    if let Err(error) = result {
        if let Err(restore) = fs::rename(&parked, exe) {
            log::error!("Could not restore the uninstaller at {}: {restore}", exe.display());
        }
        Err(error)
    } else {
        let _scheduled_directory = scratch.keep();
        Ok(())
    }
}

fn schedule(dir: &Path) -> io::Result<()> {
    let powershell = known_folder(&FOLDERID_System)?.join(r"WindowsPowerShell\v1.0\powershell.exe");
    Command::new(powershell)
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", CLEANUP])
        .env("LANTERNA_CLEANUP_DIR", dir)
        .env("LANTERNA_CLEANUP_PID", std::process::id().to_string())
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn()?;
    Ok(())
}
