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
