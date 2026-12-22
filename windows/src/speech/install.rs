//! Downloads the speech components and unpacks the engine. Runs on the thread of a run; nothing
//! here touches the window. The order of the work is `lanterna_core::speech::install`; this module
//! supplies the WinHTTP transport, the `tar.exe` that unpacks the engine and the licence that the
//! llama.cpp archive lacks.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use lanterna_core::speech::catalog::Component;
use lanterna_core::speech::install::{
    self, InstallBackend, InstallError, InstallRequest, unpack_into,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use super::{Fail, Outcome, Part};
use crate::updates::download::{FetchError, fetch_verified, remove_stale_parts, sha256_file};

fn outcome_of(e: InstallError) -> Outcome {
    match e {
        InstallError::Unavailable => Outcome::Failed(Fail::Unavailable),
        InstallError::Cancelled => Outcome::Cancelled,
        InstallError::Network => Outcome::Failed(Fail::Network),
        InstallError::Disk => Outcome::Failed(Fail::Disk),
        InstallError::Corrupt => Outcome::Failed(Fail::Corrupt),
        InstallError::Extract => Outcome::Failed(Fail::Extract),
    }
}

/// Verifies that an already-installed single-file component matches both its pinned byte size and
/// its pinned SHA-256 digest. Never trusts size alone.
pub fn verify_component(root: &Path, component: &Component) -> bool {
    install::verify_component(root, component, sha256_file)
}

/// The transport, the archive tool and the licence file of this platform.
struct Backend;

impl InstallBackend for Backend {
    fn remove_stale_parts(&mut self, root: &Path, older_than: Duration) -> usize {
        remove_stale_parts(root, older_than)
    }

    fn fetch(
        &mut self,
        c: &Component,
        dest: &Path,
        progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), InstallError> {
        fetch_verified(
            c.url,
            env!("CARGO_PKG_VERSION"),
            dest,
            c.size,
            c.sha256,
            progress,
        )
        .map_err(|e| {
            log::warn!("speech: download failed: {e:?}");
            match e {
                FetchError::Cancelled => InstallError::Cancelled,
                FetchError::Network(_) => InstallError::Network,
                FetchError::Disk(_) => InstallError::Disk,
                FetchError::Corrupt => InstallError::Corrupt,
            }
        })
    }

    fn free_space(&mut self, root: &Path) -> Option<u64> {
        free_space(root)
    }

    fn unpack(
        &mut self,
        archive: &Path,
        target: &Path,
        marker: &str,
        stamp: Option<&str>,
    ) -> Result<(), String> {
        unpack(archive, target, marker, stamp)
    }

    fn unpacked(&mut self, c: &Component, target: &Path) {
        if c.id == "llama-server" {
            // The llama.cpp release zip carries no copy of its MIT licence: keep one next to the program.
            ensure_licence(target, LLAMA_CPP_LICENCE);
        }
    }
}

/// Downloads every component in turn into `root`, verifies it and unpacks zips. `report(part,
/// percent)` gets the percent of the whole download, with the file being fetched. Anything not
/// pinned is refused before the first byte is fetched. `published(component)` runs as soon as a
/// component is complete on disk (a zip: unpacked), whatever happens to the rest of the download.
pub fn download_all(
    components: &[&Component],
    root: &Path,
    stop: &AtomicBool,
    report: impl FnMut(Part, u8),
    published: impl FnMut(&Component),
) -> Result<(), Outcome> {
    let request = InstallRequest {
        components,
        root,
        stop,
    };
    install::install_components(&request, &mut Backend, report, published).map_err(outcome_of)
}

/// The MIT licence of llama.cpp (its release archives do not include it).
const LLAMA_CPP_LICENCE: &str = include_str!("llama-cpp-LICENSE.txt");

/// Writes `LICENSE` in `dir` unless the folder already has a file of that name.
fn ensure_licence(dir: &Path, text: &str) {
    let file = dir.join("LICENSE");
    if !file.exists()
        && let Err(e) = std::fs::write(&file, text)
    {
        log::warn!("speech: cannot write {}: {e}", file.display());
    }
}

/// The bytes a normal user can still write on the volume that holds `root` (or its nearest existing
/// parent); `None` when Windows does not say, which refuses nothing.
fn free_space(root: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;

    let existing = root.ancestors().find(|p| p.exists())?;
    let wide: Vec<u16> = existing.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated path that outlives the call; `free` is a valid out pointer
    // and the other two out parameters are optional.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&raw mut free), None, None) }
        .ok()
        .map(|()| free)
}

/// The `tar.exe` that ships with Windows 10 (1809) and later.
fn tar_exe() -> std::path::PathBuf {
    let system = std::env::var_os("SystemRoot")
        .map_or_else(|| "C:/Windows".into(), std::path::PathBuf::from);
    system.join("System32").join("tar.exe")
}

/// Unpacks `zip` into a fresh folder next to `target` and renames it to `target` once `marker` is
/// there, so a folder with a marker is always complete.
fn unpack(
    zip: &Path,
    target: &Path,
    marker: &str,
    stamp: Option<&str>,
) -> Result<(), String> {
    unpack_into(zip, target, marker, stamp, false, |zip, staging| {
        let status = Command::new(tar_exe())
            .arg("-xf")
            .arg(zip)
            .arg("-C")
            .arg(staging)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .status()
            .map_err(|e| format!("cannot run tar: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("tar failed ({status})"))
        }
    })
}

#[cfg(test)]
mod tests;
