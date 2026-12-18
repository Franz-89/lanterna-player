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
use crate::download::{FetchError, decode_hex_32, fetch_verified, remove_stale_parts, sha256_file};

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
mod tests {
    use super::*;

    fn make_zip(dir: &Path, files: &[(&str, &[u8])]) -> std::path::PathBuf {
        let source = dir.join("source");
        std::fs::create_dir_all(&source).unwrap();
        for (name, data) in files {
            std::fs::write(source.join(name), data).unwrap();
        }
        let zip = dir.join("pack.zip");
        let mut cmd = Command::new(tar_exe());
        cmd.arg("-a").arg("-c").arg("-f").arg(&zip).arg("-C").arg(&source);
        cmd.args(files.iter().map(|(name, _)| name)).creation_flags(CREATE_NO_WINDOW.0);
        assert!(cmd.status().unwrap().success());
        zip
    }

    #[test]
    fn unpacking_puts_the_files_in_the_target_once_the_marker_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let zip = make_zip(dir.path(), &[("whisper-server.exe", b"exe"), ("whisper.dll", b"dll")]);
        let target = dir.path().join("whisper-runtime");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("old.txt"), b"old").unwrap();
        unpack(&zip, &target, "whisper-server.exe").unwrap();
        assert_eq!(std::fs::read(target.join("whisper.dll")).unwrap(), b"dll");
        assert!(target.join("whisper-server.exe").is_file());
        assert!(!target.join("old.txt").exists(), "an earlier installation is replaced, not mixed");
        assert!(!dir.path().join("whisper-runtime.unpacking").exists());
    }

    #[test]
    fn the_llama_licence_is_written_unless_the_archive_has_one() {
        assert!(LLAMA_CPP_LICENCE.starts_with("MIT License"));
        let dir = tempfile::tempdir().unwrap();
        ensure_licence(dir.path(), LLAMA_CPP_LICENCE);
        assert_eq!(std::fs::read_to_string(dir.path().join("LICENSE")).unwrap(), LLAMA_CPP_LICENCE);
        std::fs::write(dir.path().join("LICENSE"), "own").unwrap();
        ensure_licence(dir.path(), LLAMA_CPP_LICENCE);
        assert_eq!(std::fs::read_to_string(dir.path().join("LICENSE")).unwrap(), "own");
    }

    #[test]
    fn a_zip_without_the_marker_or_a_broken_one_leaves_no_folder() {
        let dir = tempfile::tempdir().unwrap();
        let zip = make_zip(dir.path(), &[("other.txt", b"x")]);
        let target = dir.path().join("engine");
        assert!(unpack(&zip, &target, "whisper-server.exe").unwrap_err().contains("not in the archive"));
        assert!(!target.exists() && !dir.path().join("engine.unpacking").exists());
        std::fs::write(&zip, b"this is not a zip").unwrap();
        assert!(unpack(&zip, &target, "whisper-server.exe").is_err());
        assert!(!target.exists() && !dir.path().join("engine.unpacking").exists());
    }

    #[test]
    fn unpinned_components_are_refused_before_any_download() {
        let unpinned = Component { size: 0, ..lanterna_core::speech::catalog::WHISPER_SMALL };
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let result = download_all(&[&unpinned], dir.path(), &stop, |_, _| panic!("nothing is fetched"), |_| panic!("nothing is published"));
        assert_eq!(result, Err(Outcome::Failed(Fail::Unavailable)));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_stopped_run_downloads_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(true);
        let small = lanterna_core::speech::catalog::WHISPER_SMALL;
        assert_eq!(download_all(&[&small], dir.path(), &stop, |_, _| {}, |_| {}), Err(Outcome::Cancelled));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// Serves `body` once on a local port and returns the URL, leaked because components hold `&'static str`.
    fn serve_once(body: &'static [u8]) -> (&'static str, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url: &'static str = Box::leak(format!("http://127.0.0.1:{}/m.bin", listener.local_addr().unwrap().port()).into_boxed_str());
        let handle = std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let _ = stream.read(&mut [0u8; 2048]);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body);
        });
        (url, handle)
    }

    fn hello_component(url: &'static str, file_name: &'static str) -> Component {
        Component {
            url,
            file_name,
            size: 11,
            sha256: "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9",
            zip: false,
            marker: None,
            ..lanterna_core::speech::catalog::HY_MT3_LIGHT
        }
    }

    /// The window must hear about each published component even when the run is cancelled right after.
    #[test]
    fn each_component_is_announced_as_soon_as_it_is_published() {
        let dir = tempfile::tempdir().unwrap();
        let (url, server) = serve_once(b"hello world");
        let first = hello_component(url, "first.bin");
        let second = hello_component("http://127.0.0.1:1/x", "second.bin");
        let stop = AtomicBool::new(false);
        let mut published = Vec::new();
        // The cancellation arrives right after the first component: the second is never fetched.
        let result = download_all(&[&first, &second], dir.path(), &stop, |_, _| {}, |c| {
            published.push(c.file_name);
            stop.store(true, Ordering::SeqCst);
        });
        server.join().unwrap();
        assert_eq!(result, Err(Outcome::Cancelled));
        assert_eq!(published, ["first.bin"]);
        assert!(first.main_file(dir.path()).is_file());
    }

    #[test]
    fn parts_follow_the_component_kind() {
        use lanterna_core::speech::catalog::{WHISPER_RUNTIME, WHISPER_TURBO};
        assert_eq!(part_of(&WHISPER_RUNTIME), Part::Engine);
        assert_eq!(part_of(&WHISPER_TURBO), Part::Model);
    }
}
