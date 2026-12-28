use super::*;
use crate::speech::catalog::{WHISPER_RUNTIME, WHISPER_SMALL, WHISPER_TURBO};
#[cfg(unix)]
use std::process::Command;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, mpsc};

/// A backend that fetches a text file and records what happened.
#[derive(Default)]
struct Fake {
    fetched: Vec<&'static str>,
    unpacked: Vec<String>,
    after_unpack: Vec<&'static str>,
    swept: usize,
    fetch_fails: Option<InstallError>,
    unpack_fails: bool,
    free: Option<u64>,
}

impl InstallBackend for Fake {
    fn remove_stale_parts(&mut self, _: &Path, _: Duration) -> usize {
        self.swept
    }

    fn free_space(&mut self, _: &Path) -> Option<u64> {
        self.free
    }

    fn fetch(
        &mut self,
        component: &Component,
        dest: &Path,
        progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), InstallError> {
        if let Some(e) = self.fetch_fails {
            return Err(e);
        }
        self.fetched.push(component.id);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(dest, b"data").unwrap();
        // Half of the file, then all of it.
        for done in [component.size / 2, component.size] {
            if !progress(done) {
                return Err(InstallError::Cancelled);
            }
        }
        Ok(())
    }

    fn unpack(
        &mut self,
        archive: &Path,
        target: &Path,
        marker: &str,
        _stamp: Option<&str>,
    ) -> Result<(), String> {
        assert!(
            archive.is_file(),
            "the archive is there while it is unpacked"
        );
        self.unpacked.push(marker.to_string());
        if self.unpack_fails {
            return Err("broken".into());
        }
        std::fs::create_dir_all(target).unwrap();
        std::fs::write(target.join(marker), b"exe").unwrap();
        Ok(())
    }

    fn unpacked(&mut self, component: &Component, _: &Path) {
        self.after_unpack.push(component.id);
    }
}

fn request<'a>(
    components: &'a [&'a Component],
    root: &'a Path,
    stop: &'a AtomicBool,
) -> InstallRequest<'a> {
    InstallRequest {
        components,
        root,
        stop,
    }
}

#[test]
fn unpinned_components_are_refused_before_any_download() {
    let unpinned = Component {
        size: 0,
        ..WHISPER_SMALL
    };
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let mut backend = Fake::default();
    let result = install_components(
        &request(&[&unpinned], dir.path(), &stop),
        &mut backend,
        |_, _| panic!("nothing is fetched"),
        |_| {},
    );
    assert_eq!(result, Err(InstallError::Unavailable));
    assert!(backend.fetched.is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_stopped_run_downloads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(true);
    let mut backend = Fake::default();
    let small = WHISPER_SMALL;
    assert_eq!(
        install_components(
            &request(&[&small], dir.path(), &stop),
            &mut backend,
            |_, _| {},
            |_| {}
        ),
        Err(InstallError::Cancelled)
    );
    assert!(backend.fetched.is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn progress_covers_all_files_and_each_component_is_announced_when_it_is_complete() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let mut backend = Fake::default();
    let (engine, model) = (&WHISPER_RUNTIME, &WHISPER_SMALL);
    let (mut reports, mut published) = (Vec::new(), Vec::new());
    let result = install_components(
        &request(&[engine, model], dir.path(), &stop),
        &mut backend,
        |part, percent| reports.push((part, percent)),
        |c| published.push(c.id),
    );
    assert_eq!(result, Ok(()));
    assert_eq!(backend.fetched, ["whisper-runtime", "whisper-small-q5_1"]);
    assert_eq!(published, ["whisper-runtime", "whisper-small-q5_1"]);
    assert_eq!(reports.first().map(|r| r.0), Some(Part::Engine));
    assert_eq!(reports.last(), Some(&(Part::Model, 100)));
    assert!(
        reports
            .windows(2)
            .all(|w| w[0].1 != w[1].1 || w[0].0 != w[1].0),
        "a percent is reported once"
    );
    assert!(reports.windows(2).all(|w| w[0].1 <= w[1].1));
}

#[test]
fn an_archive_is_unpacked_then_deleted_and_the_backend_may_finish_the_install() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let mut backend = Fake::default();
    install_components(
        &request(&[&WHISPER_RUNTIME], dir.path(), &stop),
        &mut backend,
        |_, _| {},
        |_| {},
    )
    .unwrap();
    let marker = WHISPER_RUNTIME.marker.unwrap();
    assert_eq!(backend.unpacked, [marker]);
    assert_eq!(backend.after_unpack, ["whisper-runtime"]);
    assert!(
        !dir.path().join(WHISPER_RUNTIME.file_name).exists(),
        "the archive is deleted after the unpack"
    );
    assert!(
        dir.path()
            .join(WHISPER_RUNTIME.subdir)
            .join(marker)
            .is_file()
    );
}

#[test]
fn a_failed_unpack_stops_the_run_deletes_the_archive_and_announces_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let mut backend = Fake {
        unpack_fails: true,
        ..Fake::default()
    };
    let mut published = Vec::new();
    let result = install_components(
        &request(&[&WHISPER_RUNTIME, &WHISPER_SMALL], dir.path(), &stop),
        &mut backend,
        |_, _| {},
        |c| published.push(c.id),
    );
    assert_eq!(result, Err(InstallError::Extract));
    assert!(published.is_empty() && backend.after_unpack.is_empty());
    assert_eq!(
        backend.fetched,
        ["whisper-runtime"],
        "the next component is not fetched"
    );
    assert!(!dir.path().join(WHISPER_RUNTIME.file_name).exists());
}

#[test]
fn a_failed_download_ends_the_run_with_its_reason_and_a_cancel_from_the_progress_too() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    for reason in [
        InstallError::Network,
        InstallError::Disk,
        InstallError::Corrupt,
    ] {
        let mut backend = Fake {
            fetch_fails: Some(reason),
            ..Fake::default()
        };
        let result = install_components(
            &request(&[&WHISPER_SMALL], dir.path(), &stop),
            &mut backend,
            |_, _| {},
            |_| {},
        );
        assert_eq!(result, Err(reason));
    }
    // The stop flag set while the file arrives cancels through the progress callback.
    let mut backend = Fake::default();
    let result = install_components(
        &request(&[&WHISPER_SMALL], dir.path(), &stop),
        &mut backend,
        |_, _| stop.store(true, Ordering::SeqCst),
        |_| {},
    );
    assert_eq!(result, Err(InstallError::Cancelled));
}

#[test]
fn parts_follow_the_component_kind() {
    assert_eq!(part_of(&WHISPER_RUNTIME), Part::Engine);
    assert_eq!(part_of(&WHISPER_TURBO), Part::Model);
}

#[test]
fn a_component_is_verified_by_size_and_hash_and_never_by_size_alone() {
    let dir = tempfile::tempdir().unwrap();
    let body = b"hello world".to_vec();
    let digest: [u8; 32] = {
        // The SHA-256 of "hello world".
        let hex = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";
        crate::common::util::decode_hex_32(hex).unwrap()
    };
    let hex: &'static str = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";
    let component = Component {
        size: body.len() as u64,
        sha256: hex,
        zip: false,
        ..WHISPER_SMALL
    };
    assert!(
        !verify_component(dir.path(), &component, |_| Ok(digest)),
        "nothing is installed yet"
    );
    std::fs::create_dir_all(component.install_dir(dir.path())).unwrap();
    std::fs::write(component.main_file(dir.path()), &body).unwrap();
    assert!(verify_component(dir.path(), &component, |_| Ok(digest)));
    assert!(
        !verify_component(dir.path(), &component, |_| Ok([0; 32])),
        "the right size is not enough"
    );
    assert!(!verify_component(dir.path(), &component, |_| Err(
        io::Error::other("unreadable")
    )));
    std::fs::write(component.main_file(dir.path()), b"short").unwrap();
    assert!(
        !verify_component(dir.path(), &component, |_| Ok(digest)),
        "a different size is refused"
    );
    let unpinned = Component {
        size: 0,
        ..component
    };
    assert!(!verify_component(dir.path(), &unpinned, |_| Ok(digest)));
    let archive = Component {
        zip: true,
        ..component
    };
    assert!(
        !verify_component(dir.path(), &archive, |_| Ok(digest)),
        "archives are checked by their marker"
    );
}

#[cfg(unix)]
fn make_archive(dir: &Path, files: &[(&str, &[u8])]) -> PathBuf {
    let source = dir.join("source");
    std::fs::create_dir_all(&source).unwrap();
    for (name, data) in files {
        std::fs::write(source.join(name), data).unwrap();
    }
    let archive = dir.join("pack.tar.gz");
    let mut cmd = Command::new("tar");
    cmd.stdin(std::process::Stdio::null())
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&source);
    cmd.args(files.iter().map(|(name, _)| name));
    assert!(cmd.status().unwrap().success());
    archive
}

#[cfg(unix)]
fn tar(archive: &Path, staging: &Path) -> Result<(), String> {
    let status = Command::new("tar")
        .stdin(std::process::Stdio::null())
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(staging)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("tar failed ({status})"))
    }
}

#[cfg(unix)]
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
    unpack_into(&archive, &target, "whisper-server", None, tar).unwrap();
    assert_eq!(std::fs::read(target.join("libggml.so")).unwrap(), b"lib");
    assert!(target.join("whisper-server").is_file());
    assert!(
        !target.join("old.txt").exists(),
        "an earlier installation is replaced, not mixed"
    );
    assert!(!dir.path().join("whisper-runtime.unpacking").exists());
}

#[cfg(unix)]
#[test]
fn the_record_of_the_archive_appears_together_with_the_engine() {
    let dir = tempfile::tempdir().unwrap();
    let archive = make_archive(dir.path(), &[("whisper-server", b"exe")]);
    let target = dir.path().join("whisper-runtime");
    unpack_into(&archive, &target, "whisper-server", Some("abc"), tar).unwrap();
    assert_eq!(
        std::fs::read_to_string(target.join(Component::STAMP_FILE)).unwrap(),
        "abc"
    );
}

#[cfg(unix)]
#[test]
fn an_archive_without_the_marker_or_a_broken_one_leaves_no_folder() {
    let dir = tempfile::tempdir().unwrap();
    let archive = make_archive(dir.path(), &[("other.txt", b"x")]);
    let target = dir.path().join("engine");
    assert!(
        unpack_into(&archive, &target, "whisper-server", None, tar)
            .unwrap_err()
            .contains("not in the archive")
    );
    assert!(!target.exists() && !dir.path().join("engine.unpacking").exists());
    std::fs::write(&archive, b"this is not an archive").unwrap();
    assert!(unpack_into(&archive, &target, "whisper-server", None, tar).is_err());
    assert!(!target.exists() && !dir.path().join("engine.unpacking").exists());
}

#[cfg(unix)]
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
            .stdin(std::process::Stdio::null())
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
    unpack_into(&archive, &target, "llama-server", None, tar).unwrap();
    assert!(target.join("llama-server").is_file() && target.join("libllama.dylib").is_file());
    assert!(!dir.path().join("llama-server.unpacking").exists());
}

#[test]
fn a_disk_too_small_for_everything_is_refused_before_the_first_byte() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let (engine, model) = (&WHISPER_RUNTIME, &WHISPER_SMALL);
    let needed = engine.size * 2 + model.size; // the archive is unpacked next to itself
    let mut backend = Fake {
        free: Some(needed - 1),
        ..Fake::default()
    };
    let result = install_components(
        &request(&[engine, model], dir.path(), &stop),
        &mut backend,
        |_, _| panic!("nothing is fetched"),
        |_| {},
    );
    assert_eq!(result, Err(InstallError::Disk));
    assert!(backend.fetched.is_empty());
    // Exactly enough, or an unknown amount, goes ahead.
    for free in [Some(needed), None] {
        let mut backend = Fake {
            free,
            ..Fake::default()
        };
        let result = install_components(
            &request(&[engine, model], dir.path(), &stop),
            &mut backend,
            |_, _| {},
            |_| {},
        );
        assert_eq!(result, Ok(()));
    }
}

/// Counts what it downloads into a counter shared with other backends; `gate` runs inside the first
/// download, while the install is under way.
struct Counting {
    count: Arc<AtomicUsize>,
    gate: Option<Box<dyn FnOnce() + Send>>,
    fake: Fake,
}

impl InstallBackend for Counting {
    fn remove_stale_parts(&mut self, _: &Path, _: Duration) -> usize {
        0
    }

    fn free_space(&mut self, _: &Path) -> Option<u64> {
        None
    }

    fn fetch(
        &mut self,
        component: &Component,
        dest: &Path,
        progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), InstallError> {
        self.count.fetch_add(1, Ordering::SeqCst);
        if let Some(gate) = self.gate.take() {
            gate();
        }
        self.fake.fetch(component, dest, progress)
    }

    fn unpack(
        &mut self,
        archive: &Path,
        target: &Path,
        marker: &str,
        stamp: Option<&str>,
    ) -> Result<(), String> {
        self.fake.unpack(archive, target, marker, stamp)
    }
}

#[test]
fn a_second_install_waits_and_downloads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let (started, fetching) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let (second_fetches, second_fetched) = mpsc::channel();
    let install = |gate: Box<dyn FnOnce() + Send>| {
        let root = dir.path().to_path_buf();
        let count = Arc::clone(&count);
        std::thread::spawn(move || {
            let stop = AtomicBool::new(false);
            let mut backend = Counting {
                count,
                gate: Some(gate),
                fake: Fake::default(),
            };
            let mut published = Vec::new();
            let result = install_components(
                &request(&[&WHISPER_RUNTIME], &root, &stop),
                &mut backend,
                |_, _| {},
                |c| published.push(c.id),
            );
            (result, published)
        })
    };
    let first = install(Box::new(move || {
        started.send(()).unwrap();
        released.recv().unwrap();
    }));
    fetching.recv().unwrap();
    let second = install(Box::new(move || second_fetches.send(()).unwrap()));
    // Time to reach the download, were nothing holding the second one back.
    assert!(
        second_fetched
            .recv_timeout(Duration::from_millis(300))
            .is_err()
    );
    release.send(()).unwrap();
    let expected = (Ok(()), vec![WHISPER_RUNTIME.id]);
    assert_eq!(first.join().unwrap(), expected);
    assert_eq!(second.join().unwrap(), expected);
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn progress_counts_only_what_is_left_to_download() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let (engine, model) = (&WHISPER_RUNTIME, &WHISPER_SMALL);
    std::fs::create_dir_all(engine.install_dir(dir.path())).unwrap();
    std::fs::write(engine.main_file(dir.path()), b"exe").unwrap();
    let mut backend = Fake {
        free: Some(model.size),
        ..Fake::default()
    };
    let (mut percents, mut published) = (Vec::new(), Vec::new());
    let result = install_components(
        &request(&[engine, model], dir.path(), &stop),
        &mut backend,
        |_, percent| percents.push(percent),
        |c| published.push(c.id),
    );
    assert_eq!(result, Ok(()));
    assert_eq!(backend.fetched, [model.id]);
    assert_eq!(published, [engine.id, model.id]);
    let half = download_percent(0, model.size / 2, model.size);
    assert_eq!(percents, [half, 100]);
}

#[test]
fn stopping_ends_the_wait() {
    let dir = tempfile::tempdir().unwrap();
    let holder = std::fs::File::create(dir.path().join("install.lock")).unwrap();
    holder.lock().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (done, ended) = mpsc::channel();
    let (root, stopped) = (dir.path().to_path_buf(), Arc::clone(&stop));
    std::thread::spawn(move || {
        let mut backend = Fake::default();
        let result = install_components(
            &request(&[&WHISPER_RUNTIME], &root, &stopped),
            &mut backend,
            |_, _| {},
            |_| {},
        );
        done.send((result, backend.fetched.len())).unwrap();
    });
    // Still waiting for the lock.
    assert!(ended.recv_timeout(Duration::from_millis(100)).is_err());
    stop.store(true, Ordering::SeqCst);
    assert_eq!(
        ended.recv_timeout(Duration::from_secs(1)),
        Ok((Err(InstallError::Cancelled), 0))
    );
}
