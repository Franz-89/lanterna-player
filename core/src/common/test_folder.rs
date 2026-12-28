//! Temporary folders of the unit tests that are surely gone when the test ends.
//!
//! `TempDir` ignores a removal that fails, and a thread that a test leaves behind may hold a file
//! open or make its folder again. So a test waits for its threads ([`Last`]), and then a folder
//! that stays fails it ([`TestFolder`]).

use std::ops::Deref;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;

/// How long the threads of a test have to end.
const LONGEST: Duration = Duration::from_secs(30);

/// A `TempDir` whose removal is not allowed to fail.
pub(crate) struct TestFolder(TempDir);

impl TestFolder {
    pub(crate) fn new() -> TestFolder {
        TestFolder(tempfile::tempdir().unwrap())
    }
}

impl Deref for TestFolder {
    type Target = TempDir;

    fn deref(&self) -> &TempDir {
        &self.0
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        // What is gone already is not removed again by the `TempDir`.
        if let Err(e) = std::fs::remove_dir_all(self.path())
            && e.kind() != std::io::ErrorKind::NotFound
        {
            complain(&format!("{} is left behind: {e}", self.path().display()));
        }
    }
}

/// What a test shares with threads it cannot join: dropped only once every one of them has let go
/// of it. Declare it before the folders the threads use, and after what makes the threads end.
pub(crate) struct Last<T>(pub(crate) Arc<T>);

impl<T> Deref for Last<T> {
    type Target = Arc<T>;

    fn deref(&self) -> &Arc<T> {
        &self.0
    }
}

impl<T> Drop for Last<T> {
    fn drop(&mut self) {
        let deadline = Instant::now() + LONGEST;
        while Arc::strong_count(&self.0) > 1 {
            if Instant::now() >= deadline {
                return complain("a thread of the test does not end");
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Fails the test, unless it has failed already.
fn complain(what: &str) {
    if thread::panicking() {
        eprintln!("{what}");
    } else {
        panic!("{what}");
    }
}

#[test]
fn a_folder_goes_only_after_the_thread_that_writes_in_it() {
    let folder = TestFolder::new();
    let path = folder.path().to_path_buf();
    let shared = Last(Arc::new(path.clone()));
    let theirs = Arc::clone(&shared);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        std::fs::create_dir_all(theirs.join("made/late")).unwrap();
    });
    drop(shared);
    assert!(path.join("made/late").is_dir());
    drop(folder);
    assert!(!path.exists());
}

/// Elsewhere an open file does not keep its folder.
#[cfg(windows)]
#[test]
fn a_folder_that_stays_fails_the_test() {
    use std::os::windows::fs::OpenOptionsExt;
    let folder = TestFolder::new();
    let path = folder.path().to_path_buf();
    let open = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path.join("open"))
        .unwrap();
    let dropped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(folder)));
    assert!(dropped.is_err());
    drop(open);
    std::fs::remove_dir_all(&path).unwrap();
}
