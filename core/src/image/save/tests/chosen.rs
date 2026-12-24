//! A copy in a file the user chose ([`Mode::Chosen`]), and pictures whose folder cannot be written.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::common::*;
use super::save::{deny_writing, exposure, jpeg, run};
use crate::image::save::{
    EditError, FileIdentity, Mode, OutputFormat, Refusal, Saved, can_edit, can_overwrite,
    copy_proposal,
};

/// A picture in its own folder, and an empty folder beside it.
fn picture() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = folder();
    let from = dir.path().join("from");
    let to = dir.path().join("to");
    std::fs::create_dir(&from).unwrap();
    std::fs::create_dir(&to).unwrap();
    let path = jpeg(&from, "own.jpg", &gradient(24, 16), None, None);
    (dir, path, to)
}

fn chosen(path: &Path, target: &Path, cancel: &AtomicBool) -> Result<Saved, EditError> {
    run(path, &exposure(), Mode::Chosen { target }, cancel)
}

#[test]
fn a_copy_goes_to_the_file_the_user_chose() {
    let (_dir, path, to) = picture();
    let original = std::fs::read(&path).unwrap();
    let target = to.join("mine.JPEG");
    let saved = chosen(&path, &target, &running()).unwrap();
    assert_eq!(saved.path, target);
    assert_eq!(saved.format, OutputFormat::Jpeg);
    assert_eq!(saved.identity, FileIdentity::of(&target).unwrap());
    assert_eq!(names(&to), ["mine.JPEG"]);
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn a_file_that_has_the_chosen_name_is_replaced() {
    let (_dir, path, to) = picture();
    let target = file(&to, "old.jpg", b"the file the dialog asked about");
    let saved = chosen(&path, &target, &running()).unwrap();
    assert_eq!(std::fs::read(&target).unwrap().len() as u64, saved.bytes);
    assert!(std::fs::read(&target).unwrap().starts_with(&[0xFF, 0xD8]));
    assert_eq!(names(&to), ["old.jpg"]);
}

#[test]
fn a_name_of_another_format_is_not_written() {
    let (_dir, path, to) = picture();
    for name in ["mine.png", "mine"] {
        let error = chosen(&path, &to.join(name), &running()).unwrap_err();
        assert_eq!(error, EditError::BadTarget(Refusal::JpegName), "{name}");
    }
    assert!(names(&to).is_empty());
}

#[test]
fn the_original_is_never_the_chosen_file() {
    let (dir, path, _to) = picture();
    let from = path.parent().unwrap();
    let before = std::fs::read(&path).unwrap();
    let refused = EditError::BadTarget(Refusal::Original);
    assert_eq!(chosen(&path, &path, &running()).unwrap_err(), refused);
    let around = from.join("..").join("from").join("own.jpg");
    assert_eq!(chosen(&path, &around, &running()).unwrap_err(), refused);
    // Another name of the same file.
    let linked = from.join("linked.jpg");
    std::fs::hard_link(&path, &linked).unwrap();
    #[cfg(unix)]
    assert_eq!(chosen(&path, &linked, &running()).unwrap_err(), refused);
    // As the document portal shows it: another file to the system, with the name, size and time.
    let shown = dir.path().join("own.jpg");
    std::fs::copy(&path, &shown).unwrap();
    let time = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::File::options()
        .write(true)
        .open(&shown)
        .unwrap()
        .set_modified(time)
        .unwrap();
    assert_eq!(chosen(&path, &shown, &running()).unwrap_err(), refused);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(names(from), ["linked.jpg", "own.jpg"]);
}

#[test]
fn a_cancelled_or_failed_save_to_a_chosen_file_leaves_nothing() {
    let (_dir, path, to) = picture();
    let cancel = AtomicBool::new(false);
    cancel.store(true, Ordering::Relaxed);
    let error = chosen(&path, &to.join("mine.jpg"), &cancel).unwrap_err();
    assert_eq!(error, EditError::Cancelled);
    assert!(names(&to).is_empty());
    // A folder stands where the file should go: the rename fails after the picture was written.
    std::fs::create_dir(to.join("taken.jpg")).unwrap();
    assert!(chosen(&path, &to.join("taken.jpg"), &running()).is_err());
    assert_eq!(names(&to), ["taken.jpg"]);
}

#[test]
fn a_picture_in_a_read_only_folder_is_saved_elsewhere_only() {
    let (_dir, path, to) = picture();
    let from = path.parent().unwrap().to_path_buf();
    let Some(lock) = deny_writing(&from) else {
        eprintln!("SKIPPED: this account cannot make a folder read-only");
        return;
    };
    assert_eq!(can_edit(&path), Ok(()));
    let told = if cfg!(unix) {
        Err(Refusal::ReadOnly)
    } else {
        Ok(())
    };
    assert_eq!(can_overwrite(&path), told);
    // Windows is not asked beforehand, so nothing is proposed there.
    let proposal = copy_proposal(&path, true);
    assert_eq!(proposal.is_some(), cfg!(unix));
    if let Some(proposal) = proposal {
        assert_eq!(proposal.folder.as_deref(), Some(from.as_path()));
        assert_eq!(proposal.name, "own-edited.jpg");
        assert_eq!(proposal.format, OutputFormat::Jpeg);
    }
    let target = to.join("own-edited.jpg");
    // The cache of the test helper lies beside the picture: it is not needed for a JPEG.
    chosen(&path, &target, &running()).unwrap();
    drop(lock);
    assert_eq!(names(&from), ["own.jpg"]);
    assert_eq!(names(&to), ["own-edited.jpg"]);
}

#[test]
fn the_proposed_name_is_the_first_that_is_free() {
    let (_dir, path, _to) = picture();
    file(path.parent().unwrap(), "own-edited.jpg", b"there");
    assert_eq!(
        copy_proposal(&path, false).unwrap().name,
        "own-edited-2.jpg"
    );
}

#[test]
fn a_place_is_asked_when_a_file_beside_the_picture_would_not_stay() {
    let (_dir, path, _to) = picture();
    // The folder can be written: the copy goes there, unless what is put there is lost.
    assert_eq!(copy_proposal(&path, true), None);
    let proposal = copy_proposal(&path, false).unwrap();
    assert_eq!(proposal.folder, None);
    assert_eq!(proposal.name, "own-edited.jpg");
}
