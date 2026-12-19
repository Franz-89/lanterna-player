//! Downloads the speech components and unpacks the engine. Runs on the thread of a run; nothing
//! here touches the window.

use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use lanterna_core::speech::catalog::{Component, ComponentKind};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use super::logic::{download_percent, total_bytes};
use super::{Fail, Outcome, Part};
use crate::updates::download::{FetchError, decode_hex_32, fetch_verified, remove_stale_parts, sha256_file};

fn part_of(c: &Component) -> Part {
    if c.kind == ComponentKind::Engine { Part::Engine } else { Part::Model }
}

fn outcome_of(e: FetchError) -> Outcome {
    log::warn!("speech: download failed: {e:?}");
    match e {
        FetchError::Cancelled => Outcome::Cancelled,
        FetchError::Network(_) => Outcome::Failed(Fail::Network),
        FetchError::Disk(_) => Outcome::Failed(Fail::Disk),
        FetchError::Corrupt => Outcome::Failed(Fail::Corrupt),
    }
}

/// Where a zip is downloaded: next to its folder, never inside the folder it unpacks into.
fn zip_path(c: &Component, root: &Path) -> std::path::PathBuf {
    root.join(c.file_name)
}

/// Verifies that an already-installed single-file component matches both its pinned byte size and
/// its pinned SHA-256 digest. Never trusts size alone.
pub fn verify_component(root: &Path, component: &Component) -> bool {
    if !component.is_pinned() || component.zip {
        return false;
    }
    let Some(expected) = decode_hex_32(component.sha256) else {
        return false;
    };
    let path = component.main_file(root);
    let Ok(meta) = std::fs::metadata(&path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != component.size {
        return false;
    }
    sha256_file(&path).is_ok_and(|digest| digest == expected)
}

/// Downloads every component in turn into `root`, verifies it and unpacks zips. `report(part,
/// percent)` gets the percent of the whole download, with the file being fetched. Anything not
/// pinned is refused before the first byte is fetched. `published(component)` runs as soon as a
/// component is complete on disk (a zip: unpacked), whatever happens to the rest of the download.
pub fn download_all(
    components: &[&Component],
    root: &Path,
    stop: &AtomicBool,
    mut report: impl FnMut(Part, u8),
    mut published: impl FnMut(&Component),
) -> Result<(), Outcome> {
    if components.iter().any(|c| !c.is_pinned()) {
        return Err(Outcome::Failed(Fail::Unavailable));
    }
    // What a download that was killed left behind.
    let swept = remove_stale_parts(root, Duration::from_secs(24 * 60 * 60));
    if swept > 0 {
        log::info!("speech: removed {swept} stale partial download(s) from {}", root.display());
    }
    let total = total_bytes(components);
    let mut before = 0u64;
    for c in components {
        if stop.load(Ordering::SeqCst) {
            return Err(Outcome::Cancelled);
        }
        let dest = if c.zip { zip_path(c, root) } else { c.download_path(root) };
        let part = part_of(c);
        let mut last = u8::MAX;
        let version = env!("CARGO_PKG_VERSION");
        fetch_verified(c.url, version, &dest, c.size, c.sha256, &mut |done| {
            let percent = download_percent(before, done, total);
            if percent != last {
                last = percent;
                report(part, percent);
            }
            !stop.load(Ordering::SeqCst)
        })
        .map_err(outcome_of)?;
        before += c.size;
        if c.zip {
            let target = root.join(c.subdir);
            let unpacked = unpack(&dest, &target, c.marker.unwrap_or_default());
            let _ = std::fs::remove_file(&dest);
            if unpacked.is_ok() && c.id == "llama-server" {
                // The llama.cpp release zip carries no copy of its MIT licence: keep one next to the program.
                ensure_licence(&target, LLAMA_CPP_LICENCE);
            }
            unpacked.map_err(|e| {
                log::warn!("speech: cannot unpack {}: {e}", c.file_name);
                Outcome::Failed(Fail::Extract)
            })?;
        }
        published(c);
    }
    Ok(())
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

/// The `tar.exe` that ships with Windows 10 (1809) and later.
fn tar_exe() -> std::path::PathBuf {
    let system = std::env::var_os("SystemRoot").map_or_else(|| "C:/Windows".into(), std::path::PathBuf::from);
    system.join("System32").join("tar.exe")
}

/// Unpacks `zip` into a fresh folder next to `target` and renames it to `target` once `marker` is
/// there, so a folder with a marker is always complete.
fn unpack(zip: &Path, target: &Path, marker: &str) -> Result<(), String> {
    let mut staging: OsString = target.as_os_str().to_owned();
    staging.push(".unpacking");
    let staging = std::path::PathBuf::from(staging);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let result = (|| {
        let status = Command::new(tar_exe())
            .arg("-xf")
            .arg(zip)
            .arg("-C")
            .arg(&staging)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .status()
            .map_err(|e| format!("cannot run tar: {e}"))?;
        if !status.success() {
            return Err(format!("tar failed ({status})"));
        }
        if !marker.is_empty() && !staging.join(marker).is_file() {
            return Err(format!("{marker} is not in the archive"));
        }
        let _ = std::fs::remove_dir_all(target);
        std::fs::rename(&staging, target).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

#[cfg(test)]
mod tests;
