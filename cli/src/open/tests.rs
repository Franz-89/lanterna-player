use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

use super::open_files;

static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// One test at a time looks at [`OPENED`].
static TURN: Mutex<()> = Mutex::new(());

fn record(files: &[PathBuf]) -> io::Result<()> {
    let mut opened = OPENED.lock().unwrap();
    opened.push("(opened)".into());
    opened.extend_from_slice(files);
    Ok(())
}

fn open(args: &[OsString]) -> (i32, Vec<PathBuf>) {
    let code = open_files(args, &record);
    (code, std::mem::take(&mut *OPENED.lock().unwrap()))
}

#[test]
fn nothing_opens_the_player() {
    let _turn = TURN.lock().unwrap();
    assert_eq!(open(&[]), (0, vec![PathBuf::from("(opened)")]));
}

#[test]
fn files_and_addresses_go_to_the_player() {
    let _turn = TURN.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let film = dir.path().join("film.mkv");
    std::fs::write(&film, "x").unwrap();
    let address = "https://example.com/a.m3u8";
    let (code, opened) = open(&[film.clone().into(), address.into()]);
    assert_eq!(code, 0);
    assert_eq!(opened, ["(opened)".into(), film, PathBuf::from(address)]);
}

#[test]
fn a_missing_file_fails_and_the_others_open() {
    let _turn = TURN.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let film = dir.path().join("film.mkv");
    std::fs::write(&film, "x").unwrap();
    let (code, opened) = open(&[dir.path().join("no.mkv").into(), film.clone().into()]);
    assert_eq!(code, 1);
    assert_eq!(opened, ["(opened)".into(), film]);
}

#[test]
fn with_no_file_there_nothing_opens() {
    let _turn = TURN.lock().unwrap();
    assert_eq!(open(&["no.mkv".into()]), (1, vec![]));
    assert_eq!(open(&["nothing".into()]), (2, vec![]));
    assert_eq!(open(&["--nothing".into()]), (2, vec![]));
}

#[test]
fn a_player_that_cannot_be_started_fails() {
    fn broken(_: &[PathBuf]) -> io::Result<()> {
        Err(io::ErrorKind::NotFound.into())
    }
    assert_eq!(open_files(&[], &broken), 1);
}
