//! Downloads the speech components and unpacks the engine. Runs on the thread of a run; nothing
//! here touches the window. The order of the work is `lanterna_core::speech::install`; this module
//! supplies the HTTPS transport and the `tar` that unpacks the engine; an archive that keeps
//! everything in one folder (llama.cpp's) has that folder taken for the engine.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use lanterna_core::common::download::{
    FetchError, fetch_verified, remove_stale_parts, sha256_file,
};
use lanterna_core::speech::catalog::Component;
use lanterna_core::speech::install::{
    self, InstallBackend, InstallError, InstallRequest, unpack_into,
};

use super::{Fail, Outcome, Part};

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

/// Whether an installed single-file component matches both its pinned size and its pinned SHA-256.
/// Never trusts the size alone.
pub fn verify_component(root: &Path, component: &Component) -> bool {
    install::verify_component(root, component, sha256_file)
}

/// The transport and the archive tool of this platform.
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

    fn unpack(
        &mut self,
        archive: &Path,
        target: &Path,
        marker: &str,
        stamp: Option<&str>,
    ) -> Result<(), String> {
        unpack(archive, target, marker, stamp)
    }
}

/// Downloads every component in turn into `root`, verifies it and unpacks archives. `report(part,
/// percent)` gets the percent of the whole download, with the file being fetched. Anything not
/// pinned is refused before the first byte is fetched.
pub fn download_all(
    components: &[&Component],
    root: &Path,
    stop: &AtomicBool,
    report: impl FnMut(Part, u8),
) -> Result<(), Outcome> {
    let request = InstallRequest {
        components,
        root,
        stop,
    };
    install::install_components(&request, &mut Backend, report, |_| {}).map_err(outcome_of)
}

/// Unpacks the `.tar.gz` `archive` into a fresh folder next to `target` and renames it to `target`
/// once `marker` is there, so a folder with a marker is always complete.
pub fn unpack(
    archive: &Path,
    target: &Path,
    marker: &str,
    stamp: Option<&str>,
) -> Result<(), String> {
    unpack_into(archive, target, marker, stamp, true, |archive, staging| {
        let status = Command::new("tar")
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(staging)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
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
