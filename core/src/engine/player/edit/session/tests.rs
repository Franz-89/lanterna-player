use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use super::super::WATCH_INTERVAL;
use super::*;
use crate::image::edit::{Curve, Samples};
use crate::image::save::OutputFormat;

struct Desk {
    slot: EditSlot,
    path: PathBuf,
    dir: tempfile::TempDir,
}

const FILE: u64 = 7;

/// A slot with a session on a file of 400 x 300 pixels.
fn desk(first: Adjustments) -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.jpg");
    std::fs::write(&path, "one").unwrap();
    let session = Session::new(Opened {
        generation: FILE,
        identity: FileIdentity::of(&path).unwrap(),
        path: path.clone(),
        start: EditStart {
            size: (400, 300),
            can_overwrite: Ok(()),
            adjustments: first,
        },
        decoded: Decoded {
            size: (400, 300),
            orientation: 1,
            turned: 0,
            converted: false,
        },
        base_turns: 0,
        folder: Arc::new(Folder::create(dir.path()).unwrap()),
    });
    Desk {
        slot: EditSlot {
            session: Some(session),
            ..EditSlot::default()
        },
        path,
        dir,
    }
}

impl Desk {
    fn session(&mut self) -> &mut Session {
        self.slot.session.as_mut().unwrap()
    }

    fn state(&mut self) -> EditState {
        self.session().state(false)
    }
}

fn exposed(exposure: f32) -> Adjustments {
    Adjustments {
        exposure,
        ..Adjustments::default()
    }
}

fn ramp(w: u32, h: u32) -> PixelBuf {
    let data = (0..h)
        .flat_map(|y| (0..w).flat_map(move |x| [x as u8, y as u8, 200]))
        .collect();
    PixelBuf::new(w, h, 3, Samples::Eight(data)).unwrap()
}

#[test]
fn a_drag_is_one_step_and_undo_and_redo_go_through_it() {
    let mut d = desk(Adjustments::default());
    assert!(!d.state().dirty && !d.state().can_undo);
    let s = d.session();
    s.change(History::begin);
    for step in 1..=50 {
        assert_eq!(
            s.change(|h| h.set(exposed(step as f32 / 50.0))),
            Change::Values
        );
    }
    s.change(History::commit);
    let state = d.state();
    assert_eq!(state.adjustments, exposed(1.0));
    assert!(state.dirty && state.can_undo && !state.can_redo);
    d.session().change(|h| {
        h.undo();
    });
    let state = d.state();
    assert_eq!(state.adjustments, Adjustments::default());
    assert!(!state.dirty && !state.can_undo && state.can_redo);
    d.session().change(|h| {
        h.redo();
    });
    assert_eq!(d.state().adjustments, exposed(1.0));
    d.session().change(History::reset);
    assert!(!d.state().dirty && d.state().can_undo);
}

#[test]
fn only_what_changed_counts() {
    let mut d = desk(Adjustments::default());
    let s = d.session();
    let (revision, curves) = (s.revision(), s.curves_revision());
    assert_eq!(s.change(|h| h.set(exposed(0.0))), Change::Nothing);
    assert_eq!(s.revision(), revision);
    s.change(|h| h.set(exposed(0.5)));
    assert_ne!(s.revision(), revision);
    assert_eq!(s.curves_revision(), curves, "the curve table stays");
    s.change(|h| {
        h.set(Adjustments {
            red: Curve::new(&[(0.0, 0.1), (1.0, 1.0)]),
            ..Adjustments::default()
        });
    });
    assert_ne!(s.curves_revision(), curves);
    assert_eq!(
        s.change(|h| h.set(Adjustments {
            turns: 1,
            ..Adjustments::default()
        })),
        Change::Turn
    );
    assert_eq!(s.shown_size(), (300, 400));
    assert_eq!(d.state().output_size, (300, 400));
}

#[test]
fn the_turn_of_the_viewer_is_where_the_session_starts() {
    let turned = Adjustments {
        turns: 3,
        ..Adjustments::default()
    };
    let mut d = desk(turned.clone());
    let state = d.state();
    assert_eq!(state.adjustments, turned);
    assert!(!state.dirty && !state.can_undo);
    assert_eq!(state.output_size, (300, 400));
}

#[test]
fn compare_and_the_crop_tool_change_the_picture_and_not_the_adjustments() {
    let mut d = desk(Adjustments::default());
    let wanted = Adjustments {
        exposure: 1.0,
        mirror: true,
        crop: Crop {
            x: 0.5,
            y: 0.0,
            width: 0.5,
            height: 0.5,
        },
        ..Adjustments::default()
    };
    let s = d.session();
    s.change(|h| h.set(wanted.clone()));
    s.change(History::commit);
    assert_eq!(s.shown_size(), (200, 150));
    assert!(s.set_comparing(true) && !s.set_comparing(true));
    assert_eq!(s.shown().exposure, 0.0);
    assert!(s.shown().mirror);
    assert_eq!(s.shown().crop, wanted.crop);
    s.set_comparing(false);
    assert!(s.set_crop_tool(true));
    assert_eq!(s.shown_size(), (400, 300), "the whole picture");
    assert_eq!(s.shown().exposure, 1.0);
    let state = d.state();
    assert!(state.crop_tool && !state.comparing);
    assert_eq!(state.adjustments, wanted);
    assert_eq!(state.output_size, (200, 150));
}

#[test]
fn a_save_makes_the_session_clean_and_later_changes_dirty() {
    let mut d = desk(Adjustments::default());
    d.session().change(|h| h.set(exposed(1.0)));
    d.session().change(History::commit);
    // The user went on while the save ran.
    d.session().change(|h| h.set(exposed(0.3)));
    std::fs::write(&d.path, "another").unwrap();
    let saved = Saved {
        path: d.path.clone(),
        format: OutputFormat::Jpeg,
        size: (400, 300),
        bytes: 7,
        dropped: Vec::new(),
        identity: FileIdentity::of(&d.path).unwrap(),
    };
    d.session().was_saved(exposed(1.0), &saved, true);
    assert!(d.state().dirty);
    d.session().change(|h| h.set(exposed(1.0)));
    assert!(!d.state().dirty);
    let now = FileIdentity::of(&d.path).ok();
    let path = d.path.clone();
    assert!(!d.slot.file_changed(&path, now), "it is our own file");
}

#[test]
fn a_file_that_changed_or_went_is_noticed_and_looked_at_once_a_second() {
    let mut d = desk(Adjustments::default());
    let path = d.path.clone();
    let same = FileIdentity::of(&path).ok();
    assert!(!d.slot.file_changed(&path, same));
    assert!(d.slot.file_changed(&path, None));
    assert!(!d.slot.file_changed(Path::new("other.jpg"), None));
    std::fs::write(&path, "longer than before").unwrap();
    assert!(d.slot.file_changed(&path, FileIdentity::of(&path).ok()));

    let now = Instant::now();
    assert_eq!(d.slot.due_look(now), Some(path.clone()));
    assert_eq!(d.slot.due_look(now + WATCH_INTERVAL / 2), None);
    assert_eq!(d.slot.due_look(now + WATCH_INTERVAL), Some(path.clone()));
    // A save changes the file itself.
    d.slot.saving = Some(Saving {
        cancel: Arc::default(),
        thread: None,
    });
    assert!(!d.slot.file_changed(&path, None));
    assert_eq!(d.slot.due_look(now + WATCH_INTERVAL * 5), None);
}

#[test]
fn the_end_stops_the_reader_tells_why_and_removes_the_files() {
    let mut d = desk(Adjustments::default());
    let cancel = Arc::clone(&d.session().cancel);
    let hook = d.session().opened.folder.file("hook.glsl");
    std::fs::write(&hook, "x").unwrap();
    assert!(d.slot.of(FILE + 1).is_none(), "of another file");
    assert!(d.slot.of(FILE).is_some());
    let ended = d.slot.end(Some(EditEnd::OtherFile));
    assert!(ended.is_some() && cancel.load(Ordering::Relaxed));
    assert!(matches!(
        d.slot.notices.as_slice(),
        [Notice::Ended(EditEnd::OtherFile)]
    ));
    assert!(d.slot.end(Some(EditEnd::FileChanged)).is_none());
    assert_eq!(d.slot.notices.len(), 1, "told once");
    drop(ended);
    assert!(!hook.exists());
    drop(d.dir);
}

#[test]
fn the_analysis_works_on_a_reduced_picture() {
    let mut d = desk(Adjustments::default());
    assert!(!d.state().analysis_ready && d.session().reduced().is_none());
    let big = PixelBuf::new(3000, 2000, 3, Samples::Eight(vec![128; 18_000_000])).unwrap();
    let reduced = Reduced::new(&big, ColorSpace::srgb()).unwrap();
    let pixels = u64::from(reduced.size().0) * u64::from(reduced.size().1);
    assert!((500_000..=1_000_000).contains(&pixels), "{pixels}");
    d.session().analysed(Ok(Arc::new(reduced)));
    let state = d.state();
    assert!(state.analysis_ready && !state.dirty);
    assert_eq!(state.output_size, (3000, 2000), "the size of the file");
    d.session().analysed(Err(()));
    assert!(!d.state().analysis_ready);
}

#[test]
fn a_kept_histogram_is_of_the_picture_now() {
    let mut d = desk(Adjustments::default());
    let reduced = Arc::new(Reduced::new(&ramp(200, 100), ColorSpace::srgb()).unwrap());
    d.session().analysed(Ok(Arc::clone(&reduced)));
    let of_now = Arc::new(reduced.histogram(d.session().adjustments()).unwrap());
    let revision = d.session().revision();
    d.session().keep_histogram(revision, of_now);
    assert!(d.session().histogram().is_some());
    d.session().change(|h| h.set(exposed(1.0)));
    assert!(d.session().histogram().is_none());
}

#[test]
fn a_point_of_the_shown_picture_is_found_in_the_reduced_one() {
    let reduced = Reduced::new(&ramp(200, 100), ColorSpace::srgb()).unwrap();
    let at = |a: &Adjustments, x, y| reduced.pixel_at(a, x, y);
    let mut a = Adjustments::default();
    assert_eq!(at(&a, 0.25, 0.5), (50, 50));
    assert_eq!(at(&a, 1.0, 1.0), (199, 99));
    a.turns = 1;
    // A clockwise turn has the left column of the picture on top, from its bottom.
    assert_eq!(at(&a, 0.999, 0.001), (0, 0));
    a.turns = 0;
    a.crop = Crop {
        x: 0.5,
        y: 0.5,
        width: 0.5,
        height: 0.5,
    };
    assert_eq!(at(&a, 0.001, 0.001), (100, 50));
}
