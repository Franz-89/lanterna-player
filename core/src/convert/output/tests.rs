use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use super::*;

fn folder_of(files: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in files {
        fs::write(dir.path().join(name), name).unwrap();
    }
    dir
}

/// The names in `dir`, sorted.
fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_unstable();
    names
}

fn journals(cache: &Path) -> usize {
    listing(&cache.join("convert")).len()
}

/// A journal as a batch that died left it: not locked, listing `files`.
fn dead_journal(cache: &Path, files: &[&Path]) {
    let dir = cache.join("convert");
    fs::create_dir_all(&dir).unwrap();
    let lines: Vec<Line> = files.iter().map(|f| Line::Unfinished(f.into())).collect();
    fs::write(dir.join("1-0.journal"), text_of(&lines)).unwrap();
}

fn text_of(lines: &[Line]) -> String {
    lines
        .iter()
        .map(|line| journal_line(line).unwrap())
        .collect()
}

/// The reservation of `<stem>.wav` in `dir`, in a batch of its own.
fn reserved(dir: &Path, stem: &str) -> Reservation {
    reserve(&mut Names::default(), dir, &format!("{stem}.flac"))
}

fn reserve(names: &mut Names, dir: &Path, source: &str) -> Reservation {
    let dest = Destination::Folder(dir.to_path_buf());
    names.reserve(Path::new(source), &dest, Format::Wav)
}

/// An unfinished file with `bytes` in it.
fn filled(reservation: &Reservation, journal: &Journal, bytes: &[u8]) -> Unfinished {
    let file = Unfinished::create(reservation, journal).unwrap();
    fs::write(file.path(), bytes).unwrap();
    file
}

fn written(reservation: &Reservation, journal: &Journal, bytes: &[u8]) -> PathBuf {
    filled(reservation, journal, bytes).publish().unwrap()
}

#[test]
fn the_second_file_with_a_name_gets_a_2() {
    let dir = folder_of(&["song.wav"]);
    let source = dir.path().join("song.flac");
    let mut names = Names::default();
    let target = names
        .reserve(&source, &Destination::Beside, Format::Wav)
        .target();
    assert_eq!(target, dir.path().join("song (2).wav"));
    let again = folder_of(&["song.wav", "song (2).wav"]);
    let target = names.reserve(
        &source,
        &Destination::Folder(again.path().to_path_buf()),
        Format::Wav,
    );
    assert_eq!(target.target(), again.path().join("song (3).wav"));
}

#[test]
fn two_sources_with_one_stem_get_two_names_in_list_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut names = Names::default();
    let mut reserve = |source: &str| reserve(&mut names, dir.path(), source).target();
    assert_eq!(reserve("one/A.flac"), dir.path().join("A.wav"));
    assert_eq!(reserve("two/A.mp3"), dir.path().join("A (2).wav"));
    let lower = reserve("three/a.ogg");
    if cfg!(any(windows, target_os = "macos")) {
        assert_eq!(lower, dir.path().join("a (3).wav"));
    } else {
        assert_eq!(lower, dir.path().join("a.wav"));
    }
}

#[test]
fn a_published_file_takes_its_name() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    let target = dir.path().join("song.wav");
    let file = Unfinished::create(&reserved(dir.path(), "song"), &journal).unwrap();
    let name = file.path().file_name().unwrap().to_str().unwrap();
    let pid = std::process::id();
    assert!(name.starts_with(&format!(".song.{pid}-")), "{name}");
    assert!(name.ends_with(".converting.tmp"), "{name}");
    assert_eq!(file.path().parent(), Some(dir.path()));
    fs::write(file.path(), b"sound").unwrap();
    assert_eq!(file.publish().unwrap(), target);
    assert_eq!(listing(dir.path()), ["song.wav"]);
    assert_eq!(fs::read(&target).unwrap(), b"sound");
}

#[test]
fn a_name_taken_during_the_work_is_not_replaced() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    let target = dir.path().join("song.wav");
    let file = filled(&reserved(dir.path(), "song"), &journal, b"mine");
    fs::write(&target, b"theirs").unwrap();
    fs::create_dir(dir.path().join("song (2).wav")).unwrap();
    let published = file.publish().unwrap();
    assert_eq!(published, dir.path().join("song (3).wav"));
    assert_eq!(fs::read(&target).unwrap(), b"theirs");
    assert_eq!(fs::read(published).unwrap(), b"mine");
}

#[test]
fn a_rename_that_fails_leaves_no_file() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    let file = Unfinished::create(&reserved(dir.path(), "song"), &journal).unwrap();
    fs::remove_file(file.path()).unwrap();
    assert_eq!(file.publish(), Err(Failure::Missing));
    assert_eq!(listing(dir.path()), [] as [&str; 0]);
}

#[test]
fn a_folder_that_is_not_there_is_an_answer() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    let gone = dir.path().join("gone");
    let failed = Unfinished::create(&reserved(&gone, "song"), &journal).err();
    assert_eq!(failed, Some(Failure::Missing));
}

#[test]
fn dropping_removes_the_file() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    let file = Unfinished::create(&reserved(dir.path(), "song"), &journal).unwrap();
    fs::write(file.path(), b"half").unwrap();
    drop(file);
    assert_eq!(listing(dir.path()), [] as [&str; 0]);
    assert_eq!(journals(cache.path()), 1);
    drop(journal);
    assert_eq!(journals(cache.path()), 0);
}

/// As long as a clearing may take in the tests below, and far more than a start or an end waits.
const HELD: Duration = Duration::from_secs(20);

#[test]
fn a_clearing_that_takes_long_does_not_hold_up_the_start() {
    let cache = tempfile::tempdir().unwrap();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let (done, ended) = std::sync::mpsc::channel();
    let asked = Instant::now();
    let journal = Journal::open_clearing(cache.path(), move |_| {
        let _ = held.recv_timeout(HELD);
        done.send(()).unwrap();
    })
    .unwrap();
    assert!(asked.elapsed() < HELD / 4, "{:?}", asked.elapsed());
    assert_eq!(journals(cache.path()), 1);
    // It goes on meanwhile.
    release.send(()).unwrap();
    assert_eq!(ended.recv_timeout(HELD), Ok(()));
    drop(journal);
}

#[test]
fn a_clearing_is_waited_for_while_it_is_quick() {
    let (done, ended) = std::sync::mpsc::channel();
    off_thread(move || {
        std::thread::sleep(Duration::from_millis(20));
        done.send(()).unwrap();
    });
    assert_eq!(ended.try_recv(), Ok(()));
}

#[test]
fn a_dead_batch_is_cleared_and_a_live_one_is_not() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let live = Journal::open(cache.path()).unwrap();
    let running = Unfinished::create(&reserved(dir.path(), "live"), &live).unwrap();
    // The file keeps the journal of its batch locked.
    drop(live);
    let left = dir.path().join(".dead.77-0.converting.tmp");
    fs::write(&left, b"half").unwrap();
    dead_journal(cache.path(), &[&left]);

    let next = Journal::open(cache.path()).unwrap();
    assert!(!left.exists());
    assert!(running.path().exists());
    assert_eq!(journals(cache.path()), 2);
    drop(running);
    drop(next);
    assert_eq!(journals(cache.path()), 0);
}

#[test]
fn a_journal_never_removes_a_file_with_another_name() {
    let others = [
        "song.wav",
        "song.converting.tmp",
        ".song.converting.tmp",
        ".song.12.converting.tmp",
        ".song.x-1.converting.tmp",
        ".song.1-.converting.tmp",
        ".song.1-2.tmp",
    ];
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&others));
    let paths: Vec<PathBuf> = others.iter().map(|n| dir.path().join(n)).collect();
    let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    dead_journal(cache.path(), &paths);
    let journal = Journal::open(cache.path()).unwrap();
    assert_eq!(listing(dir.path()).len(), others.len());
    assert_eq!(journals(cache.path()), 1);
    drop(journal);
}

#[test]
fn a_cut_line_of_a_journal_is_ignored() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let left = dir.path().join(".dead.77-0.converting.tmp");
    fs::write(&left, b"half").unwrap();
    dead_journal(cache.path(), &[&left]);
    let path = cache.path().join("convert").join("1-0.journal");
    let mut text = fs::read(&path).unwrap();
    text.extend_from_slice(b"\n{\"Unfinished\":{\"Unix\":[46,");
    fs::write(&path, text).unwrap();
    let journal = Journal::open(cache.path()).unwrap();
    assert!(!left.exists());
    assert_eq!(journals(cache.path()), 1);
    drop(journal);
}

#[test]
fn long_and_odd_names_are_written() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    let dest = Destination::Folder(dir.path().to_path_buf());
    let mut names = Names::default();
    let long = "a".repeat(250);
    // 240 bytes, and the limit falls inside one of them.
    let emoji = "\u{1F3B5}".repeat(60);
    for stem in [long.as_str(), &emoji, "-i", "end.", "space "] {
        for _ in 0..2 {
            let source = PathBuf::from(format!("{stem}.flac"));
            let reservation = names.reserve(&source, &dest, Format::Wav);
            let target = reservation.target();
            let published = written(&reservation, &journal, stem.as_bytes());
            assert_eq!(published, target);
            assert_eq!(fs::read(&target).unwrap(), stem.as_bytes());
        }
    }
    assert_eq!(listing(dir.path()).len(), 10);
}

#[test]
fn a_bare_name_that_starts_with_a_dash_is_not_left_bare() {
    let target = Names::default()
        .reserve(Path::new("-i.wav"), &Destination::Beside, Format::Wav)
        .target();
    assert!(!target.as_os_str().to_string_lossy().starts_with('-'));
    assert_eq!(target.parent(), Some(Path::new(".")));
}

#[test]
fn system_errors_are_told_apart() {
    use std::io::{Error, ErrorKind};
    let of = |kind| Failure::from(Error::from(kind));
    assert_eq!(of(ErrorKind::NotFound), Failure::Missing);
    assert_eq!(of(ErrorKind::PermissionDenied), Failure::CannotWrite);
    assert_eq!(of(ErrorKind::ReadOnlyFilesystem), Failure::CannotWrite);
    assert_eq!(of(ErrorKind::StorageFull), Failure::DiskFull);
    assert_eq!(of(ErrorKind::QuotaExceeded), Failure::DiskFull);
    assert!(matches!(of(ErrorKind::Unsupported), Failure::Tool(_)));
}

#[test]
fn a_taken_numbered_name_gets_the_next_number() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&["song.wav"]));
    let journal = Journal::open(cache.path()).unwrap();
    let reservation = reserved(dir.path(), "song");
    assert_eq!(reservation.target(), dir.path().join("song (2).wav"));
    let file = filled(&reservation, &journal, b"mine");
    fs::write(reservation.target(), b"theirs").unwrap();
    assert_eq!(file.publish().unwrap(), dir.path().join("song (3).wav"));
}

#[test]
fn a_taken_name_skips_those_of_the_batch_whatever_the_order() {
    for second_first in [false, true] {
        let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
        let journal = Journal::open(cache.path()).unwrap();
        let mut names = Names::default();
        let one = filled(&reserve(&mut names, dir.path(), "A.flac"), &journal, b"1");
        let two = filled(&reserve(&mut names, dir.path(), "A.mp3"), &journal, b"2");
        fs::write(dir.path().join("A.wav"), b"theirs").unwrap();
        let (one, two) = if second_first {
            let two = two.publish().unwrap();
            (one.publish().unwrap(), two)
        } else {
            (one.publish().unwrap(), two.publish().unwrap())
        };
        assert_eq!(one, dir.path().join("A (3).wav"));
        assert_eq!(two, dir.path().join("A (2).wav"));
        let later = reserve(&mut names, dir.path(), "A.ogg").target();
        assert_eq!(later, dir.path().join("A (4).wav"));
    }
}

#[test]
fn a_number_that_belongs_to_the_source_stays() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    let file = filled(&reserved(dir.path(), "song (2)"), &journal, b"mine");
    fs::write(dir.path().join("song (2).wav"), b"theirs").unwrap();
    assert_eq!(file.publish().unwrap(), dir.path().join("song (2) (2).wav"));
}

#[test]
fn a_dead_batch_loses_only_the_empty_files_it_claimed() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&["full.wav"]));
    let path = |name: &str| dir.path().join(name);
    for name in ["empty.wav", "released.wav"] {
        fs::write(path(name), b"").unwrap();
    }
    fs::create_dir(path("folder.wav")).unwrap();
    let claimed = |name: &str| Line::Claimed(path(name).into());
    let mut lines: Vec<Line> = ["empty.wav", "full.wav", "released.wav", "folder.wav"]
        .map(claimed)
        .into();
    lines.push(Line::Released(path("released.wav").into()));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(path("released.wav"), path("link.wav")).unwrap();
        lines.push(claimed("link.wav"));
    }
    let convert = cache.path().join("convert");
    fs::create_dir_all(&convert).unwrap();
    fs::write(convert.join("1-0.journal"), text_of(&lines)).unwrap();

    let journal = Journal::open(cache.path()).unwrap();
    let mut left = vec!["folder.wav", "full.wav", "released.wav"];
    if cfg!(unix) {
        left.insert(2, "link.wav");
    }
    assert_eq!(listing(dir.path()), left);
    assert_eq!(journals(cache.path()), 1);
    drop(journal);
}

#[test]
fn a_name_is_listed_before_it_is_claimed() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    let file = filled(&reserved(dir.path(), "song"), &journal, b"mine");
    // A journal that takes no more lines: nothing that cannot be listed may be made.
    let path = journal.0.path.clone();
    *lock(&journal.0.file) = File::open(path).unwrap();
    let mut renamed = false;
    let published = file.publish_with(|from, to| {
        renamed = true;
        fs::rename(from, to)
    });
    assert!(published.is_err());
    assert!(!renamed);
    assert_eq!(listing(dir.path()), [] as [&str; 0]);
}

#[test]
fn a_claim_that_cannot_be_removed_stays_listed() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    let file = filled(&reserved(dir.path(), "song"), &journal, b"mine");
    let target = dir.path().join("song.wav");
    // Root removes from any folder, so there is nothing to hold the claim with.
    #[cfg(unix)]
    {
        set_mode(dir.path(), 0o555);
        let closed = !crate::common::util::is_writable(dir.path());
        set_mode(dir.path(), 0o755);
        if !closed {
            return;
        }
    }
    let mut held = None;
    let published = file.publish_with(|_, to| {
        held.get_or_insert_with(|| hold(to));
        Err(io::ErrorKind::PermissionDenied.into())
    });
    assert_eq!(published, Err(Failure::CannotWrite));
    assert_eq!(
        lines_of(&journal).last(),
        Some(&Line::Claimed(target.clone().into()))
    );
    // Once it can be removed, the end of the batch does.
    drop(held);
    drop(journal);
    assert!(!target.exists());
    assert_eq!(journals(cache.path()), 0);
}

/// Makes the empty file `path` impossible to remove while the result lives: held open without
/// sharing on Windows, elsewhere in a folder that cannot be written.
#[cfg(windows)]
fn hold(path: &Path) -> File {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .unwrap()
}

#[cfg(unix)]
struct Held(PathBuf);

#[cfg(unix)]
fn hold(path: &Path) -> Held {
    let dir = path.parent().unwrap().to_path_buf();
    set_mode(&dir, 0o555);
    Held(dir)
}

#[cfg(unix)]
impl Drop for Held {
    fn drop(&mut self) {
        set_mode(&self.0, 0o755);
    }
}

#[cfg(unix)]
fn set_mode(dir: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
}

/// What the journal of a running batch lists, read through the handle that holds its lock.
fn lines_of(journal: &Journal) -> Vec<Line> {
    parse(&read_all(&mut lock(&journal.0.file)).unwrap()).collect()
}

#[test]
fn a_claimed_name_that_is_taken_during_the_retries_is_left_alone() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    let file = filled(&reserved(dir.path(), "song"), &journal, b"mine");
    let mut calls = 0;
    let published = file.publish_with(|from, to| {
        calls += 1;
        if calls == 1 {
            fs::write(to, b"theirs").unwrap();
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        fs::rename(from, to)
    });
    assert_eq!(published.unwrap(), dir.path().join("song (2).wav"));
    assert_eq!(fs::read(dir.path().join("song.wav")).unwrap(), b"theirs");
    assert_eq!(listing(dir.path()), ["song (2).wav", "song.wav"]);
}

#[test]
fn a_rename_that_keeps_failing_leaves_no_file() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    let file = filled(&reserved(dir.path(), "song"), &journal, b"mine");
    let mut calls = 0;
    let published = file.publish_with(|_, _| {
        calls += 1;
        Err(io::ErrorKind::PermissionDenied.into())
    });
    assert_eq!(published, Err(Failure::CannotWrite));
    assert_eq!(calls, RENAME_TRIES);
    assert_eq!(listing(dir.path()), [] as [&str; 0]);
}

#[test]
fn a_journal_is_never_made_over_another() {
    let dir = folder_of(&["a.journal", "b.new"]);
    let mut stems = ["a", "b", "c"].into_iter().map(String::from);
    let (path, _file) = new_journal(dir.path(), || stems.next().unwrap()).unwrap();
    assert_eq!(path, dir.path().join("c.journal"));
    assert_eq!(listing(dir.path()), ["a.journal", "b.new", "c.journal"]);
    assert_eq!(
        fs::read(dir.path().join("a.journal")).unwrap(),
        b"a.journal"
    );
}

#[test]
fn a_new_journal_left_by_a_dead_batch_is_removed() {
    let cache = tempfile::tempdir().unwrap();
    let convert = cache.path().join("convert");
    fs::create_dir_all(&convert).unwrap();
    fs::write(convert.join("dead.new"), b"").unwrap();
    let live = File::create(convert.join("live.new")).unwrap();
    live.try_lock().unwrap();
    let journal = Journal::open(cache.path()).unwrap();
    assert!(!convert.join("dead.new").exists());
    assert!(convert.join("live.new").exists());
    drop(journal);
}

#[test]
fn a_line_after_a_cut_one_is_still_read() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let journal = Journal::open(cache.path()).unwrap();
    lock(&journal.0.file)
        .write_all(b"\n{\"Claimed\":{")
        .unwrap();
    let file = filled(&reserved(dir.path(), "song"), &journal, b"half");
    let listed = Line::Unfinished(file.path().into());
    assert_eq!(lines_of(&journal), [listed]);
}

/// A dead journal that lists a temporary file and a claimed name in `away`, which is not there.
fn left_on_a_disk_that_is_away(cache: &Path, away: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let temporary = away.join(".song.1-2.converting.tmp");
    let claimed = away.join("song.wav");
    let dir = cache.join("convert");
    fs::create_dir_all(&dir).unwrap();
    let lines = [
        Line::Unfinished(temporary.clone().into()),
        Line::Claimed(claimed.clone().into()),
    ];
    let journal = dir.join("1-0.journal");
    fs::write(&journal, text_of(&lines)).unwrap();
    (journal, temporary, claimed)
}

#[test]
fn what_is_left_on_a_disk_that_is_away_is_cleared_when_it_is_back() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let away = dir.path().join("disk");
    let (journal, temporary, claimed) = left_on_a_disk_that_is_away(cache.path(), &away);
    drop(Journal::open(cache.path()).unwrap());
    assert!(journal.exists(), "forgotten while the disk is away");
    fs::create_dir(&away).unwrap();
    for file in [&temporary, &claimed, &away.join("other.wav")] {
        fs::write(file, b"").unwrap();
    }
    drop(Journal::open(cache.path()).unwrap());
    assert_eq!(listing(&away), ["other.wav"]);
    assert!(!journal.exists());
}

#[test]
fn a_disk_that_stays_away_is_forgotten_after_30_days() {
    let (cache, dir) = (tempfile::tempdir().unwrap(), folder_of(&[]));
    let away = dir.path().join("disk");
    let (journal, ..) = left_on_a_disk_that_is_away(cache.path(), &away);
    let age = |days: u64| {
        let then = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
        let file = OpenOptions::new().write(true).open(&journal).unwrap();
        file.set_modified(then).unwrap();
    };
    age(29);
    drop(Journal::open(cache.path()).unwrap());
    assert!(journal.exists());
    age(31);
    drop(Journal::open(cache.path()).unwrap());
    assert!(!journal.exists());
}

/// An empty claim in `dir` and a finished file that waits to take its name.
fn claim_and_finished(dir: &Path) -> (PathBuf, PathBuf) {
    let (claim, finished) = (dir.join("song.wav"), dir.join("finished"));
    fs::write(&claim, b"").unwrap();
    fs::write(&finished, b"made").unwrap();
    (claim, finished)
}

/// What the files of `dir` hold, sorted.
fn contents(dir: &Path) -> Vec<Vec<u8>> {
    let mut held: Vec<Vec<u8>> = listing(dir)
        .iter()
        .map(|name| fs::read(dir.join(name)).unwrap())
        .collect();
    held.sort_unstable();
    held
}

#[test]
fn a_claim_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let (claim, finished) = claim_and_finished(dir.path());
    fs::remove_file(finished).unwrap();
    remove_claim(&claim, |_| {}).unwrap();
    assert_eq!(listing(dir.path()), [] as [&str; 0]);
}

#[test]
fn a_file_that_takes_the_place_of_a_claim_being_removed_is_not_lost() {
    let dir = tempfile::tempdir().unwrap();
    let (claim, finished) = claim_and_finished(dir.path());
    remove_claim(&claim, |moment| {
        if moment == Moment::Seen {
            fs::rename(&finished, &claim).unwrap();
        }
    })
    .unwrap();
    assert_eq!(listing(dir.path()), ["song.wav"]);
    assert_eq!(fs::read(&claim).unwrap(), b"made");
}

#[test]
fn a_file_put_back_never_takes_the_place_of_another() {
    let dir = tempfile::tempdir().unwrap();
    let (claim, finished) = claim_and_finished(dir.path());
    remove_claim(&claim, |moment| match moment {
        Moment::Seen => fs::rename(&finished, &claim).unwrap(),
        Moment::Aside => fs::write(&claim, b"another").unwrap(),
    })
    .unwrap();
    assert_eq!(listing(dir.path()), ["song (2).wav", "song.wav"]);
    assert_eq!(
        contents(dir.path()),
        [b"another".to_vec(), b"made".to_vec()]
    );
}

#[test]
fn a_clearing_that_races_the_publishing_loses_no_file() {
    let dir = tempfile::tempdir().unwrap();
    for _ in 0..6000 {
        let (claim, finished) = claim_and_finished(dir.path());
        let both = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                both.wait();
                // A virus scanner or the clearing itself may hold the claim for a moment.
                while fs::rename(&finished, &claim).is_err() {
                    std::thread::yield_now();
                }
            });
            both.wait();
            let _ = remove_claim(&claim, |_| {});
        });
        assert_eq!(contents(dir.path()), [b"made".to_vec()]);
        for name in listing(dir.path()) {
            fs::remove_file(dir.path().join(name)).unwrap();
        }
    }
}

#[test]
fn two_writers_with_one_process_id_and_count_get_two_temporary_names() {
    let stem = OsStr::new(&"a".repeat(STEM_BYTES)).to_os_string();
    let [first, second] = [(); 2].map(|()| temporary_name(&stem, u32::MAX, 0));
    assert_ne!(first, second);
    for name in [first, second] {
        assert!(is_unfinished_name(&name), "{name:?}");
        assert!(name.len() <= 255, "{}", name.len());
    }
}
