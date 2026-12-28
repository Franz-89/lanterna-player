//! Installing the speech components: what every application does the same way, with the parts
//! that differ (the transport, the archive tool, what happens after an unpack) behind
//! [`InstallBackend`]. Verified pinned components, aggregate progress, staging of an unpacked
//! runtime until its marker file is there, and its publication by a rename.

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::catalog::{Component, ComponentKind, download_percent, total_bytes};

/// What is being downloaded now (for the on-screen message).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Engine,
    Model,
}

/// The part of the message a component belongs to.
pub fn part_of(c: &Component) -> Part {
    if c.kind == ComponentKind::Engine {
        Part::Engine
    } else {
        Part::Model
    }
}

/// Why an installation stopped. The reason is logged where it happens; the application maps these to
/// the words the user gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallError {
    /// A component is not pinned in this version (no size or hash to check).
    Unavailable,
    Cancelled,
    Network,
    Disk,
    /// What arrived has the wrong size or hash.
    Corrupt,
    /// The archive could not be unpacked, or has no marker file.
    Extract,
}

/// What differs between the applications.
pub trait InstallBackend {
    /// Deletes the partial downloads under `root` older than `older_than` that a killed download left
    /// behind; returns how many.
    fn remove_stale_parts(&mut self, root: &Path, older_than: Duration) -> usize;

    /// Downloads `component` to `dest` through a partial file and checks its size and SHA-256.
    /// `progress(bytes so far)` returning false cancels.
    fn fetch(
        &mut self,
        component: &Component,
        dest: &Path,
        progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), InstallError>;

    /// The bytes still free on the volume that holds `root`; `None` when unknown (nothing is
    /// refused then).
    fn free_space(&mut self, root: &Path) -> Option<u64> {
        crate::common::util::free_space(root)
    }

    /// Unpacks the archive `archive` into `target`, which holds `marker` once it is complete, and
    /// hands `stamp` (the pinned hash of the archive) on to [`unpack_into`].
    fn unpack(
        &mut self,
        archive: &Path,
        target: &Path,
        marker: &str,
        stamp: Option<&str>,
    ) -> Result<(), String>;

    /// An archive of `component` was unpacked into `target`.
    fn unpacked(&mut self, _component: &Component, _target: &Path) {}
}

/// What to install and where.
pub struct InstallRequest<'a> {
    pub components: &'a [&'a Component],
    pub root: &'a Path,
    pub stop: &'a AtomicBool,
}

/// Whether an installed single-file component matches both its pinned size and its pinned SHA-256.
/// Never trusts the size alone. `sha256_file` hashes a file.
pub fn verify_component(
    root: &Path,
    component: &Component,
    sha256_file: impl Fn(&Path) -> io::Result<[u8; 32]>,
) -> bool {
    if !component.is_pinned() || component.zip {
        return false;
    }
    let Some(expected) = crate::common::util::decode_hex_32(component.sha256) else {
        return false;
    };
    let path = component.main_file(root);
    let Ok(meta) = std::fs::metadata(&path) else {
        return false;
    };
    meta.is_file()
        && meta.len() == component.size
        && sha256_file(&path).is_ok_and(|d| d == expected)
}

/// The file in the models folder that an installation holds locked. It is never deleted: whoever
/// waits on the deleted one and whoever creates a new one would not exclude each other.
const LOCK_FILE: &str = "install.lock";

/// How often a waiting installation looks whether it was stopped.
const LOCK_POLL: Duration = Duration::from_millis(200);

/// Takes the turn to install into `root`, waiting while another installation, here or in another
/// program, has it; it lasts as long as the file returned. `None` where the folder or its file
/// system allows no lock: the installation goes on without one.
fn lock_root(root: &Path, stop: &AtomicBool) -> Result<Option<File>, InstallError> {
    let unlocked = |e: io::Error| {
        log::warn!("speech: cannot lock {}: {e}", root.display());
        Ok(None)
    };
    if stop.load(Ordering::SeqCst) {
        return Err(InstallError::Cancelled);
    }
    let opened = std::fs::create_dir_all(root).and_then(|()| {
        File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(LOCK_FILE))
    });
    let file = match opened {
        Ok(file) => file,
        Err(e) => return unlocked(e),
    };
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) => std::thread::sleep(LOCK_POLL),
            Err(TryLockError::Error(e)) => return unlocked(e),
        }
        if stop.load(Ordering::SeqCst) {
            return Err(InstallError::Cancelled);
        }
    }
}

/// Downloads every component in turn into `request.root`, verifies it and unpacks archives.
/// `report(part, percent)` gets the percent of the whole download, with the file being fetched.
/// Anything not pinned is refused before the first byte is fetched. `published(component)` runs as
/// soon as a component is complete on disk (an archive: unpacked), whatever happens to the rest.
/// One installation at a time works in a folder; what another one installed in the meantime is not
/// downloaded again.
pub fn install_components(
    request: &InstallRequest,
    backend: &mut impl InstallBackend,
    mut report: impl FnMut(Part, u8),
    mut published: impl FnMut(&Component),
) -> Result<(), InstallError> {
    let InstallRequest {
        components,
        root,
        stop,
    } = *request;
    if components.iter().any(|c| !c.is_pinned()) {
        return Err(InstallError::Unavailable);
    }
    let _turn = lock_root(root, stop)?;
    // What a download that was killed left behind.
    let swept = backend.remove_stale_parts(root, Duration::from_secs(24 * 60 * 60));
    if swept > 0 {
        log::info!(
            "speech: removed {swept} stale partial download(s) from {}",
            root.display()
        );
    }
    // Looked at with the turn taken: another installation may have just finished some of them.
    let (there, missing): (Vec<&Component>, Vec<&Component>) =
        components.iter().copied().partition(|c| c.installed(root));
    for c in there {
        published(c);
    }
    let total = total_bytes(&missing);
    // Refuse before the first byte when the volume cannot hold everything, instead of filling the
    // disk and failing at the end. An archive needs its unpacked copy next to it: reserve the
    // largest archive again as an estimate of that.
    let unpacking = missing
        .iter()
        .filter(|c| c.zip)
        .map(|c| c.size)
        .max()
        .unwrap_or(0);
    let needed = total.saturating_add(unpacking);
    if let Some(free) = backend.free_space(root)
        && free < needed
    {
        log::warn!(
            "speech: {needed} bytes are needed in {} but only {free} are free",
            root.display()
        );
        return Err(InstallError::Disk);
    }
    let mut before = 0u64;
    for c in missing {
        if stop.load(Ordering::SeqCst) {
            return Err(InstallError::Cancelled);
        }
        // An archive is downloaded next to its folder, never inside the folder it unpacks into.
        let dest = if c.zip {
            root.join(c.file_name)
        } else {
            c.download_path(root)
        };
        let part = part_of(c);
        let mut last = u8::MAX;
        backend.fetch(c, &dest, &mut |done| {
            let percent = download_percent(before, done, total);
            if percent != last {
                last = percent;
                report(part, percent);
            }
            !stop.load(Ordering::SeqCst)
        })?;
        before += c.size;
        if c.zip {
            let target = root.join(c.subdir);
            let unpacked =
                backend.unpack(&dest, &target, c.marker.unwrap_or_default(), Some(c.sha256));
            let _ = std::fs::remove_file(&dest);
            if unpacked.is_ok() {
                backend.unpacked(c, &target);
            }
            unpacked.map_err(|e| {
                log::warn!("speech: cannot unpack {}: {e}", c.file_name);
                InstallError::Extract
            })?;
        }
        published(c);
    }
    Ok(())
}

/// Unpacks the archive `archive` into a fresh folder next to `target` and renames it to `target`
/// once `marker` is there, so a folder with a marker is always complete. `extract(archive,
/// staging)` runs the platform's archive tool. An archive that keeps everything in one folder
/// (llama.cpp's for the Mac) has that folder taken for the engine. A `stamp` is written in the
/// staging folder as the record of the archive, so the record and the engine appear together.
pub fn unpack_into(
    archive: &Path,
    target: &Path,
    marker: &str,
    stamp: Option<&str>,
    extract: impl FnOnce(&Path, &Path) -> Result<(), String>,
) -> Result<(), String> {
    let mut staging: OsString = target.as_os_str().to_owned();
    staging.push(".unpacking");
    let staging = PathBuf::from(staging);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let result = (|| {
        extract(archive, &staging)?;
        let root = unwrapped_root(&staging, marker);
        if !marker.is_empty() && !root.join(marker).is_file() {
            return Err(format!("{marker} is not in the archive"));
        }
        if let Some(sha) = stamp
            && let Err(e) = std::fs::write(root.join(Component::STAMP_FILE), sha)
        {
            log::warn!("speech: cannot record the version of the engine: {e}");
        }
        // The old engine is set aside, not deleted, until the new one is in place.
        let mut old: OsString = target.as_os_str().to_owned();
        old.push(".old");
        let old = PathBuf::from(old);
        let _ = std::fs::remove_dir_all(&old);
        let set_aside = target.exists();
        if set_aside {
            std::fs::rename(target, &old).map_err(|e| e.to_string())?;
        }
        if let Err(e) = std::fs::rename(&root, target) {
            if set_aside {
                let _ = std::fs::rename(&old, target);
            }
            return Err(e.to_string());
        }
        let _ = std::fs::remove_dir_all(&old);
        if root != staging {
            let _ = std::fs::remove_dir_all(&staging);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

/// `staging`, or its only folder when the marker is not at the top but inside that folder.
fn unwrapped_root(staging: &Path, marker: &str) -> PathBuf {
    if marker.is_empty() || staging.join(marker).is_file() {
        return staging.to_path_buf();
    }
    let mut entries = match std::fs::read_dir(staging) {
        Ok(entries) => entries.flatten().map(|e| e.path()).collect::<Vec<_>>(),
        Err(_) => return staging.to_path_buf(),
    };
    entries.retain(|p| p.file_name().is_some_and(|n| n != ".DS_Store"));
    match entries.as_slice() {
        [only] if only.is_dir() && only.join(marker).is_file() => only.clone(),
        _ => staging.to_path_buf(),
    }
}

#[cfg(test)]
mod tests;
