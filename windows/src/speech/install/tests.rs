use super::*;
use std::sync::atomic::Ordering;

fn make_zip(dir: &Path, files: &[(&str, &[u8])]) -> std::path::PathBuf {
    let source = dir.join("source");
    std::fs::create_dir_all(&source).unwrap();
    for (name, data) in files {
        std::fs::write(source.join(name), data).unwrap();
    }
    let zip = dir.join("pack.zip");
    let mut cmd = Command::new(tar_exe());
    cmd.arg("-a")
        .arg("-c")
        .arg("-f")
        .arg(&zip)
        .arg("-C")
        .arg(&source);
    cmd.args(files.iter().map(|(name, _)| name))
        .creation_flags(CREATE_NO_WINDOW.0);
    assert!(cmd.status().unwrap().success());
    zip
}

#[test]
fn unpacking_puts_the_files_in_the_target_once_the_marker_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let zip = make_zip(
        dir.path(),
        &[("whisper-server.exe", b"exe"), ("whisper.dll", b"dll")],
    );
    let target = dir.path().join("whisper-runtime");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("old.txt"), b"old").unwrap();
    unpack(&zip, &target, "whisper-server.exe", None).unwrap();
    assert_eq!(std::fs::read(target.join("whisper.dll")).unwrap(), b"dll");
    assert!(target.join("whisper-server.exe").is_file());
    assert!(
        !target.join("old.txt").exists(),
        "an earlier installation is replaced, not mixed"
    );
    assert!(!dir.path().join("whisper-runtime.unpacking").exists());
}

#[test]
fn the_llama_licence_is_written_unless_the_archive_has_one() {
    assert!(LLAMA_CPP_LICENCE.starts_with("MIT License"));
    let dir = tempfile::tempdir().unwrap();
    ensure_licence(dir.path(), LLAMA_CPP_LICENCE);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("LICENSE")).unwrap(),
        LLAMA_CPP_LICENCE
    );
    std::fs::write(dir.path().join("LICENSE"), "own").unwrap();
    ensure_licence(dir.path(), LLAMA_CPP_LICENCE);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("LICENSE")).unwrap(),
        "own"
    );
}

#[test]
fn a_zip_without_the_marker_or_a_broken_one_leaves_no_folder() {
    let dir = tempfile::tempdir().unwrap();
    let zip = make_zip(dir.path(), &[("other.txt", b"x")]);
    let target = dir.path().join("engine");
    assert!(
        unpack(&zip, &target, "whisper-server.exe", None)
            .unwrap_err()
            .contains("not in the archive")
    );
    assert!(!target.exists() && !dir.path().join("engine.unpacking").exists());
    std::fs::write(&zip, b"this is not a zip").unwrap();
    assert!(unpack(&zip, &target, "whisper-server.exe", None).is_err());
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
    let result = download_all(
        &[&unpinned],
        dir.path(),
        &stop,
        |_, _| panic!("nothing is fetched"),
        |_| panic!("nothing is published"),
    );
    assert_eq!(result, Err(Outcome::Failed(Fail::Unavailable)));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_stopped_run_downloads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(true);
    let small = lanterna_core::speech::catalog::WHISPER_SMALL;
    assert_eq!(
        download_all(&[&small], dir.path(), &stop, |_, _| {}, |_| {}),
        Err(Outcome::Cancelled)
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

/// Serves `body` once on a local port and returns the URL, leaked because components hold `&'static str`.
fn serve_once(body: &'static [u8]) -> (&'static str, std::thread::JoinHandle<()>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url: &'static str = Box::leak(
        format!(
            "http://127.0.0.1:{}/m.bin",
            listener.local_addr().unwrap().port()
        )
        .into_boxed_str(),
    );
    let handle = std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let _ = stream.read(&mut [0u8; 2048]);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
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
    let result = download_all(
        &[&first, &second],
        dir.path(),
        &stop,
        |_, _| {},
        |c| {
            published.push(c.file_name);
            stop.store(true, Ordering::SeqCst);
        },
    );
    server.join().unwrap();
    assert_eq!(result, Err(Outcome::Cancelled));
    assert_eq!(published, ["first.bin"]);
    assert!(first.main_file(dir.path()).is_file());
}
