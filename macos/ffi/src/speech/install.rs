//! Downloads the speech components and unpacks the engine. Runs on the thread of a run; nothing
//! here touches the window.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use lanterna_core::speech::catalog::{Component, ComponentKind};

use super::download::{FetchError, decode_hex_32, fetch_verified, remove_stale_parts, sha256_file};
use super::logic::{download_percent, total_bytes};
use super::{Fail, Outcome, Part};

fn part_of(c: &Component) -> Part {
    if c.kind == ComponentKind::Engine {
        Part::Engine
    } else {
        Part::Model
    }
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

/// Where an archive is downloaded: next to its folder, never inside the folder it unpacks into.
fn archive_path(c: &Component, root: &Path) -> PathBuf {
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

/// Downloads every component in turn into `root`, verifies it and unpacks archives. `report(part,
/// percent)` gets the percent of the whole download, with the file being fetched. Anything not
/// pinned is refused before the first byte is fetched.
pub fn download_all(
    components: &[&Component],
    root: &Path,
    stop: &AtomicBool,
    mut report: impl FnMut(Part, u8),
) -> Result<(), Outcome> {
    if components.iter().any(|c| !c.is_pinned()) {
        return Err(Outcome::Failed(Fail::Unavailable));
    }
    // What a download that was killed left behind.
    let swept = remove_stale_parts(root, Duration::from_secs(24 * 60 * 60));
    if swept > 0 {
        log::info!(
            "speech: removed {swept} stale partial download(s) from {}",
            root.display()
        );
    }
    let total = total_bytes(components);
    let mut before = 0u64;
    for c in components {
        if stop.load(Ordering::SeqCst) {
            return Err(Outcome::Cancelled);
        }
        let dest = if c.zip {
            archive_path(c, root)
        } else {
            c.download_path(root)
        };
        let part = part_of(c);
        let mut last = u8::MAX;
        fetch_verified(
            c.url,
            env!("CARGO_PKG_VERSION"),
            &dest,
            c.size,
            c.sha256,
            &mut |done| {
                let percent = download_percent(before, done, total);
                if percent != last {
                    last = percent;
                    report(part, percent);
                }
                !stop.load(Ordering::SeqCst)
            },
        )
        .map_err(outcome_of)?;
        before += c.size;
        if c.zip {
            let unpacked = unpack(&dest, &root.join(c.subdir), c.marker.unwrap_or_default());
            let _ = std::fs::remove_file(&dest);
            unpacked.map_err(|e| {
                log::warn!("speech: cannot unpack {}: {e}", c.file_name);
                Outcome::Failed(Fail::Extract)
            })?;
        }
    }
    Ok(())
}

/// Unpacks the `.tar.gz` `archive` into a fresh folder next to `target` and renames it to `target`
/// once `marker` is there, so a folder with a marker is always complete.
pub fn unpack(archive: &Path, target: &Path, marker: &str) -> Result<(), String> {
    let mut staging: OsString = target.as_os_str().to_owned();
    staging.push(".unpacking");
    let staging = PathBuf::from(staging);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let result = (|| {
        let status = Command::new("tar")
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(&staging)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("cannot run tar: {e}"))?;
        if !status.success() {
            return Err(format!("tar failed ({status})"));
        }
        // Some archives (llama.cpp's) keep everything in one folder: that folder is the engine.
        let root = unwrapped_root(&staging, marker);
        if !marker.is_empty() && !root.join(marker).is_file() {
            return Err(format!("{marker} is not in the archive"));
        }
        let _ = std::fs::remove_dir_all(target);
        std::fs::rename(&root, target).map_err(|e| e.to_string())?;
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
mod tests {
    use super::*;

    fn make_archive(dir: &Path, files: &[(&str, &[u8])]) -> PathBuf {
        let source = dir.join("source");
        std::fs::create_dir_all(&source).unwrap();
        for (name, data) in files {
            std::fs::write(source.join(name), data).unwrap();
        }
        let archive = dir.join("pack.tar.gz");
        let mut cmd = Command::new("tar");
        cmd.arg("-czf").arg(&archive).arg("-C").arg(&source);
        cmd.args(files.iter().map(|(name, _)| name));
        assert!(cmd.status().unwrap().success());
        archive
    }

    #[test]
    fn unpacking_puts_the_files_in_the_target_once_the_marker_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let archive = make_archive(
            dir.path(),
            &[("whisper-server", b"exe"), ("libggml.so", b"lib")],
        );
        let target = dir.path().join("whisper-runtime");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("old.txt"), b"old").unwrap();
        unpack(&archive, &target, "whisper-server").unwrap();
        assert_eq!(std::fs::read(target.join("libggml.so")).unwrap(), b"lib");
        assert!(target.join("whisper-server").is_file());
        assert!(
            !target.join("old.txt").exists(),
            "an earlier installation is replaced, not mixed"
        );
        assert!(!dir.path().join("whisper-runtime.unpacking").exists());
    }

    #[test]
    fn an_archive_without_the_marker_or_a_broken_one_leaves_no_folder() {
        let dir = tempfile::tempdir().unwrap();
        let archive = make_archive(dir.path(), &[("other.txt", b"x")]);
        let target = dir.path().join("engine");
        assert!(
            unpack(&archive, &target, "whisper-server")
                .unwrap_err()
                .contains("not in the archive")
        );
        assert!(!target.exists() && !dir.path().join("engine.unpacking").exists());
        std::fs::write(&archive, b"this is not an archive").unwrap();
        assert!(unpack(&archive, &target, "whisper-server").is_err());
        assert!(!target.exists() && !dir.path().join("engine.unpacking").exists());
    }

    #[test]
    fn unpinned_components_are_refused_before_any_download() {
        let unpinned = Component {
            size: 0,
            ..lanterna_core::speech::catalog::WHISPER_SMALL
        };
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let result = download_all(&[&unpinned], dir.path(), &stop, |_, _| {
            panic!("nothing is fetched")
        });
        assert_eq!(result, Err(Outcome::Failed(Fail::Unavailable)));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn an_archive_with_one_wrapping_folder_is_unwrapped() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source/llama-b1");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("llama-server"), b"exe").unwrap();
        std::fs::write(source.join("libllama.dylib"), b"lib").unwrap();
        let archive = dir.path().join("pack.tar.gz");
        assert!(
            Command::new("tar")
                .arg("-czf")
                .arg(&archive)
                .arg("-C")
                .arg(dir.path().join("source"))
                .arg("llama-b1")
                .status()
                .unwrap()
                .success()
        );
        let target = dir.path().join("llama-server");
        unpack(&archive, &target, "llama-server").unwrap();
        assert!(target.join("llama-server").is_file() && target.join("libllama.dylib").is_file());
        assert!(!dir.path().join("llama-server.unpacking").exists());
    }

    #[test]
    fn a_stopped_run_downloads_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(true);
        let small = lanterna_core::speech::catalog::WHISPER_SMALL;
        assert_eq!(
            download_all(&[&small], dir.path(), &stop, |_, _| {}),
            Err(Outcome::Cancelled)
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn parts_follow_the_component_kind() {
        use lanterna_core::speech::catalog::{WHISPER_RUNTIME, WHISPER_TURBO};
        assert_eq!(part_of(&WHISPER_RUNTIME), Part::Engine);
        assert_eq!(part_of(&WHISPER_TURBO), Part::Model);
    }
}
