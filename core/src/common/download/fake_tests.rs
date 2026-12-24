//! The download procedure over a scripted transport: no sockets, so the cases a hostile or broken
//! server makes can be written down exactly.

use super::*;
use std::sync::Mutex;

const HELLO_SHA: &str = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";
const OTHER_SHA: &str = "0000000000000000000000000000000000000000000000000000000000000001";

/// One answer of the fake server.
#[derive(Clone, Default)]
struct Reply {
    status: u16,
    content_range: Option<String>,
    content_length: Option<u64>,
    /// The body, in blocks.
    blocks: Vec<Vec<u8>>,
    /// The connection fails after the blocks.
    then_fail: Option<&'static str>,
    /// Waits this long (without data) before answering.
    delay: Duration,
}

fn ok(body: &[u8]) -> Reply {
    Reply {
        status: 200,
        content_length: Some(body.len() as u64),
        blocks: vec![body.to_vec()],
        ..Reply::default()
    }
}

/// Answers the requests one after the other and remembers the `Range` of each.
struct Fake {
    replies: Mutex<Vec<Reply>>,
    asked: Mutex<Vec<Option<u64>>>,
}

impl Fake {
    fn new(replies: Vec<Reply>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into_iter().rev().collect()),
            asked: Mutex::default(),
        })
    }

    fn asked(&self) -> Vec<Option<u64>> {
        self.asked.lock().unwrap().clone()
    }
}

struct Handle(Arc<Fake>);

impl Transport for Handle {
    fn get(&self, _: &str, range_from: Option<u64>, sink: &mut dyn Sink) -> Result<(), String> {
        self.0.asked.lock().unwrap().push(range_from);
        let reply = self
            .0
            .replies
            .lock()
            .unwrap()
            .pop()
            .ok_or("no more replies")?;
        std::thread::sleep(reply.delay);
        if !sink.answer(
            reply.status,
            reply.content_range.as_deref(),
            reply.content_length,
        ) {
            return Ok(());
        }
        for block in &reply.blocks {
            if !sink.data(block) {
                return Ok(());
            }
        }
        reply.then_fail.map_or(Ok(()), |e| Err(e.to_string()))
    }
}

fn fetch(
    fake: &Arc<Fake>,
    dest: &Path,
    size: u64,
    sha: &str,
    progress: &mut dyn FnMut(u64) -> bool,
) -> Result<(), FetchError> {
    let transport: Arc<dyn Transport> = Arc::new(Handle(Arc::clone(fake)));
    fetch_verified_with(&transport, "https://x.example/f", dest, size, sha, progress)
}

fn part(dest: &Path, sha: &str) -> std::path::PathBuf {
    crate::common::resume::part_path(dest, &decode_hex_32(sha).unwrap())
}

fn files_in(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

#[test]
fn a_matching_file_is_published_and_progress_ends_at_the_size() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("sub").join("hello.bin");
    let fake = Fake::new(vec![Reply {
        blocks: vec![b"hello".to_vec(), b" world".to_vec()],
        ..ok(b"hello world")
    }]);
    let mut seen = Vec::new();
    fetch(&fake, &dest, 11, HELLO_SHA, &mut |n| {
        seen.push(n);
        true
    })
    .unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
    assert_eq!(seen.last(), Some(&11));
    assert_eq!(files_in(dest.parent().unwrap()), 1, "no part file is left");
    assert_eq!(fake.asked(), [None]);
}

#[test]
fn a_wrong_hash_is_corrupt_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    let fake = Fake::new(vec![ok(b"hello there")]);
    assert_eq!(
        fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true),
        Err(FetchError::Corrupt)
    );
    assert_eq!(files_in(dir.path()), 0);
    // A hash that is not 64 hex digits never reaches the network.
    let fake = Fake::new(vec![]);
    assert_eq!(
        fetch(&fake, &dest, 11, "zz", &mut |_| true),
        Err(FetchError::Corrupt)
    );
    assert!(fake.asked().is_empty());
}

#[test]
fn a_body_of_the_wrong_size_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    // Announced longer or shorter than the pinned size: refused before a byte is written.
    for announced in [12, 10, 1 << 40] {
        let fake = Fake::new(vec![Reply {
            content_length: Some(announced),
            ..ok(b"hello world")
        }]);
        let mut written = 0;
        let got = fetch(&fake, &dest, 11, HELLO_SHA, &mut |n| {
            written = n;
            true
        });
        assert_eq!(got, Err(FetchError::Corrupt), "announced {announced}");
        assert_eq!(written, 0);
    }
    // No length announced (chunked): more bytes than the size stop the download at the limit.
    let big = vec![b'a'; 1 << 20];
    let fake = Fake::new(vec![Reply {
        status: 200,
        blocks: vec![big; 50],
        ..Reply::default()
    }]);
    let mut most = 0;
    let got = fetch(&fake, &dest, 11, HELLO_SHA, &mut |n| {
        most = most.max(n);
        true
    });
    assert_eq!(got, Err(FetchError::Corrupt));
    assert_eq!(most, 0, "the first block is already over the size");
    assert_eq!(files_in(dir.path()), 0);
    // Fewer bytes than the size, nothing announced: cut off, not wrong; the bytes are kept.
    let fake = Fake::new(vec![Reply {
        status: 200,
        blocks: vec![b"hello".to_vec()],
        ..Reply::default()
    }]);
    let got = fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true);
    assert!(matches!(got, Err(FetchError::Network(_))), "{got:?}");
    assert_eq!(std::fs::read(part(&dest, HELLO_SHA)).unwrap(), b"hello");
}

#[test]
fn a_status_that_is_not_the_file_is_a_network_error() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    for status in [404, 500, 206, 301, 416] {
        let fake = Fake::new(vec![Reply {
            status,
            ..ok(b"hello world")
        }]);
        let got = fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true);
        assert!(
            matches!(got, Err(FetchError::Network(_))),
            "{status}: {got:?}"
        );
    }
    assert!(!dest.exists());
}

#[test]
fn an_interrupted_download_keeps_its_bytes_and_the_next_call_continues_it() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    let fake = Fake::new(vec![
        Reply {
            blocks: vec![b"hello".to_vec()],
            then_fail: Some("connection reset"),
            ..ok(b"hello world")
        },
        Reply {
            status: 206,
            content_range: Some("bytes 5-10/11".into()),
            content_length: Some(6),
            blocks: vec![b" world".to_vec()],
            ..Reply::default()
        },
    ]);
    let first = fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true);
    assert_eq!(first, Err(FetchError::Network("connection reset".into())));
    assert_eq!(std::fs::read(part(&dest, HELLO_SHA)).unwrap(), b"hello");
    assert_eq!(fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true), Ok(()));
    assert_eq!(fake.asked(), [None, Some(5)]);
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
    assert_eq!(files_in(dir.path()), 1);
}

#[test]
fn a_kept_part_of_another_file_is_never_continued() {
    // The same target, pinned to another hash (a new version): its bytes are another file's.
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    std::fs::write(part(&dest, OTHER_SHA), b"hello").unwrap();
    let fake = Fake::new(vec![ok(b"hello world")]);
    assert_eq!(fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true), Ok(()));
    assert_eq!(fake.asked(), [None], "no range: the other part is not ours");
    assert_eq!(
        std::fs::read(part(&dest, OTHER_SHA)).unwrap(),
        b"hello",
        "and it is left alone"
    );
}

#[test]
fn a_file_that_changed_on_the_server_is_not_joined_to_the_kept_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    // The server's file is now another length: its answer to the range says so.
    std::fs::write(part(&dest, HELLO_SHA), b"hello").unwrap();
    let fake = Fake::new(vec![
        Reply {
            status: 206,
            content_range: Some("bytes 5-19/20".into()),
            content_length: Some(15),
            blocks: vec![b"X".repeat(15)],
            ..Reply::default()
        },
        ok(b"hello world"),
    ]);
    assert_eq!(fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true), Ok(()));
    assert_eq!(fake.asked(), [Some(5), None]);
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
    // The same length but other bytes: the kept ones fail the hash, and nothing is published.
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    std::fs::write(part(&dest, HELLO_SHA), b"HELLO").unwrap();
    let fake = Fake::new(vec![Reply {
        status: 206,
        content_range: Some("bytes 5-10/11".into()),
        content_length: Some(6),
        blocks: vec![b" world".to_vec()],
        ..Reply::default()
    }]);
    assert_eq!(
        fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true),
        Err(FetchError::Corrupt)
    );
    assert_eq!(files_in(dir.path()), 0);
}

#[test]
fn a_range_answered_with_the_whole_file_starts_again() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    std::fs::write(part(&dest, HELLO_SHA), b"hello").unwrap();
    let fake = Fake::new(vec![ok(b"hello world")]);
    assert_eq!(fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true), Ok(()));
    assert_eq!(fake.asked(), [Some(5)]);
    assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
}

#[test]
fn a_part_longer_than_the_file_is_dropped_and_a_complete_one_is_only_checked() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    std::fs::write(part(&dest, HELLO_SHA), b"hello world and more").unwrap();
    let fake = Fake::new(vec![ok(b"hello world")]);
    assert_eq!(fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true), Ok(()));
    assert_eq!(fake.asked(), [None]);
    std::fs::remove_file(&dest).unwrap();
    std::fs::write(part(&dest, HELLO_SHA), b"hello world").unwrap();
    let fake = Fake::new(vec![]);
    assert_eq!(fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true), Ok(()));
    assert!(fake.asked().is_empty());
}

#[test]
fn a_cancel_is_seen_within_a_fraction_of_a_second_even_when_no_data_comes() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    let fake = Fake::new(vec![Reply {
        delay: Duration::from_secs(3),
        ..ok(b"hello world")
    }]);
    let began = Instant::now();
    let mut ticks = 0;
    let got = fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| {
        ticks += 1;
        ticks < 3
    });
    assert_eq!(got, Err(FetchError::Cancelled));
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "{:?}",
        began.elapsed()
    );
    assert!(!dest.exists());
}

#[test]
fn a_cancel_that_comes_while_the_file_is_checked_does_not_publish_it() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    let fake = Fake::new(vec![ok(b"hello world")]);
    let mut calls = 0;
    let got = fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| {
        calls += 1;
        calls < 2
    });
    assert_eq!(got, Err(FetchError::Cancelled));
    assert!(!dest.exists());
}

#[test]
fn a_second_download_of_the_same_target_does_not_touch_the_partial_file() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    std::fs::write(part(&dest, HELLO_SHA), b"hello").unwrap();
    let held = OpenOptions::new()
        .write(true)
        .open(part(&dest, HELLO_SHA))
        .unwrap();
    held.try_lock().unwrap();
    let fake = Fake::new(vec![]);
    let got = fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true);
    assert!(matches!(got, Err(FetchError::Disk(_))), "{got:?}");
    // On Windows nobody else can read a locked file, this test included.
    drop(held);
    assert_eq!(std::fs::read(part(&dest, HELLO_SHA)).unwrap(), b"hello");
}

#[test]
fn the_digest_of_a_file_matches_the_known_vector() {
    let dir = tempfile::tempdir().unwrap();
    let abc = dir.path().join("abc.bin");
    std::fs::write(&abc, b"abc").unwrap();
    let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(sha256_file(&abc).unwrap(), decode_hex_32(expected).unwrap());
}

#[test]
fn only_https_addresses_are_downloaded_and_every_redirect_obeys_the_same_rule() {
    assert!(check_url("https://github.com/a").is_ok());
    for bad in [
        "http://github.com/a",
        "http://127.0.0.1.evil.example/a",
        "ftp://x/a",
        "https://u:p@host/a",
        "https://host/a b",
        "",
    ] {
        assert!(check_url(bad).is_err(), "{bad}");
    }
    // The first address is judged before any request.
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::new(vec![ok(b"hello world")]);
    let transport: Arc<dyn Transport> = Arc::new(Handle(Arc::clone(&fake)));
    let got = fetch_verified_with(
        &transport,
        "http://github.com/f",
        &dir.path().join("a.bin"),
        11,
        HELLO_SHA,
        &mut |_| true,
    );
    assert!(matches!(got, Err(FetchError::Network(_))), "{got:?}");
    assert!(fake.asked().is_empty());

    let from = "https://github.com/x/releases/download/a.tar.gz";
    assert_eq!(
        redirect_target(from, "https://objects.example.com/a?x=1").unwrap(),
        "https://objects.example.com/a?x=1"
    );
    assert_eq!(
        redirect_target(from, "/other/path").unwrap(),
        "https://github.com/other/path"
    );
    assert_eq!(
        redirect_target("https://a.example/x", "//cdn.example/y").unwrap(),
        "https://cdn.example/y"
    );
    for bad in [
        "http://evil.example/a",
        "ftp://x/a",
        "https://u@evil.example/a",
        "https://h/\r\nX: y",
        "next",
    ] {
        assert!(redirect_target(from, bad).is_err(), "{bad}");
    }
    assert!(
        redirect_target("http://127.0.0.1:9/a", "/b").is_err(),
        "a relative one keeps the scheme"
    );
}

#[test]
fn an_answer_of_the_wrong_length_to_a_resume_keeps_the_valid_partial_file() {
    // A captive portal answers the ranged request with its own page.
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    std::fs::write(part(&dest, HELLO_SHA), b"hello").unwrap();
    let fake = Fake::new(vec![Reply {
        status: 200,
        content_length: Some(300),
        blocks: vec![vec![b'x'; 300]],
        ..Reply::default()
    }]);
    let got = fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true);
    assert!(matches!(got, Err(FetchError::Network(_))), "{got:?}");
    assert_eq!(std::fs::read(part(&dest, HELLO_SHA)).unwrap(), b"hello");
}

#[test]
fn a_network_error_leaves_no_empty_partial_file() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("hello.bin");
    let fake = Fake::new(vec![]);
    let got = fetch(&fake, &dest, 11, HELLO_SHA, &mut |_| true);
    assert!(matches!(got, Err(FetchError::Network(_))), "{got:?}");
    assert_eq!(files_in(dir.path()), 0);
}
