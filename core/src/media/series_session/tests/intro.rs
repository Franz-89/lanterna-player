//! The intro found by sound: lookup, marking, and what the reports of the intro session change. The
//! scanner is a fake whose answers the test sets; its reports go through a channel and come back through
//! `intro_reported` when the test says so.

use super::*;
use crate::media::chapters::ChapterKind;
use crate::media::intro::session::{IntroReport, IntroReporter, IntroScanner, IntroSession};
use crate::media::intro::{EpisodeIdentity, Found, IntroError, IntroMark, MarkInfo};
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(10);

fn mark(id: &str) -> IntroMark {
    serde_json::from_value(serde_json::json!({
        "version": 2, "id": id, "seconds": 5.0, "episode_seconds": 60.0,
        "audio_index": 0, "hashes": vec![1; 100], "times": vec![0; 100]
    }))
    .unwrap()
}

fn found(start: f64, end: f64) -> Found {
    Found {
        start,
        end,
        votes: 50,
        partial: false,
    }
}

fn story_only() -> Vec<crate::engine::player::Chapter> {
    vec![chapter("Story", 0.0)]
}

#[derive(Default)]
struct Fake {
    not_ready: AtomicBool,
    saved: Mutex<Option<IntroMark>>,
    answers: Mutex<HashMap<PathBuf, Found>>,
    searches: AtomicUsize,
    others: Mutex<Vec<PathBuf>>,
    /// A search of this file waits until the flag is set.
    gate: Mutex<Option<(PathBuf, Arc<AtomicBool>)>>,
    make_error: Mutex<Option<IntroError>>,
    clear_fails: AtomicBool,
}

impl IntroScanner for Fake {
    fn ready(&self) -> bool {
        !self.not_ready.load(Ordering::SeqCst)
    }

    fn load_mark(&self, _folder: &Path) -> Option<IntroMark> {
        self.saved.lock().unwrap().clone()
    }

    fn mark_absent(&self, _folder: &Path) -> bool {
        self.saved.lock().unwrap().is_none()
    }

    fn make_mark(
        &self,
        path: &Path,
        (start, end): (f64, f64),
        _info: &MarkInfo,
        _stop: &Arc<AtomicBool>,
    ) -> Result<(IntroMark, EpisodeIdentity, Found), IntroError> {
        if let Some(error) = self.make_error.lock().unwrap().clone() {
            return Err(error);
        }
        *self.saved.lock().unwrap() = Some(mark("m1"));
        Ok((mark("m1"), EpisodeIdentity::read(path)?, found(start, end)))
    }

    fn search(
        &self,
        media: &Path,
        _mark: &IntroMark,
        stop: &Arc<AtomicBool>,
    ) -> Result<(EpisodeIdentity, Option<Found>), IntroError> {
        self.searches.fetch_add(1, Ordering::SeqCst);
        let episode = EpisodeIdentity::read(media)?;
        let gate = self.gate.lock().unwrap().clone();
        if let Some((path, open)) = gate.filter(|(path, _)| path == media) {
            let until = Instant::now() + WAIT;
            while !open.load(Ordering::SeqCst) {
                if stop.load(Ordering::SeqCst) {
                    return Err(IntroError::Cancelled);
                }
                assert!(Instant::now() < until, "the gate of {path:?} never opened");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let found = self.answers.lock().unwrap().get(media).copied();
        Ok((episode, found))
    }

    fn identity(&self, path: &Path) -> Result<EpisodeIdentity, IntroError> {
        EpisodeIdentity::read(path)
    }

    fn others(&self, _path: &Path) -> Vec<PathBuf> {
        self.others.lock().unwrap().clone()
    }

    fn clear_mark(&self, _folder: &Path) -> Result<(), IntroError> {
        if self.clear_fails.load(Ordering::SeqCst) {
            return Err(IntroError::Store("locked".into()));
        }
        *self.saved.lock().unwrap() = None;
        Ok(())
    }

    fn prune(&self, _folder: &Path) {}
}

/// A rig with an intro session over three real (empty) files in a folder of its own.
struct IntroRig {
    rig: Rig,
    scan: Arc<Fake>,
    rx: Receiver<IntroReport>,
    dir: tempfile::TempDir,
    /// The open file started a lookup whose report has not been taken yet. It is always sent unless
    /// something cancels the run first, and a mark cancels it: marking before it was taken would let
    /// the test see it or not depending on the speed of the machine.
    lookup_due: bool,
}

impl Deref for IntroRig {
    type Target = Rig;
    fn deref(&self) -> &Rig {
        &self.rig
    }
}

impl DerefMut for IntroRig {
    fn deref_mut(&mut self) -> &mut Rig {
        &mut self.rig
    }
}

impl IntroRig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in ["e1", "e2", "e3"] {
            std::fs::write(dir.path().join(format!("{name}.mkv")), name).unwrap();
        }
        let scan = Arc::new(Fake::default());
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let report: IntroReporter = Arc::new(move |report| {
            let _ = tx.lock().unwrap().send(report);
        });
        let session = IntroSession::new(Arc::clone(&scan) as Arc<dyn IntroScanner>, report);
        let mut rig = Rig::new();
        rig.s.attach_intro(session.clone());
        Self {
            rig,
            scan,
            rx,
            dir,
            lookup_due: false,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(format!("{name}.mkv"))
    }

    fn file(&self, name: &str, audio: bool) -> IntroFile {
        IntroFile {
            path: self.path(name),
            duration: 40.0,
            audio: audio.then(|| MarkAudio {
                index: 0,
                language: Some("eng".into()),
            }),
        }
    }

    fn open(&mut self, name: &str, audio: bool, chapters: &[crate::engine::player::Chapter]) {
        let file = self.file(name, audio);
        let load = self.rig.load + 1;
        self.rig
            .open_file(load, &file.path, chapters, None, Some(&file));
        self.lookup_due = audio && !self.rig.s.intro_wanted();
    }

    fn answer(&self, name: &str, found: Found) {
        self.scan
            .answers
            .lock()
            .unwrap()
            .insert(self.path(name), found);
    }

    fn report(&self) -> IntroReport {
        self.rx.recv_timeout(WAIT).expect("a report")
    }

    fn silent(&self) {
        std::thread::sleep(Duration::from_millis(100));
        assert!(self.rx.try_recv().is_err(), "nothing should be reported");
    }

    /// Hands a report to the session, as the app does.
    fn feed(&mut self, report: IntroReport, file: Option<&IntroFile>) -> Vec<Fx> {
        let out = self.rig.s.intro_reported(report, file, &self.rig.f);
        self.rig.fx.extend(out.clone());
        out
    }

    /// The next report, fed.
    fn pump(&mut self, file: Option<&IntroFile>) -> (IntroReport, Vec<Fx>) {
        let report = self.report();
        let out = self.feed(report.clone(), file);
        (report, out)
    }

    /// The user marks `from..to` in the open file.
    fn mark_range(&mut self, file: &IntroFile, from: f64, to: f64) {
        // The report of the lookup the open started comes first: the mark would cancel it.
        if std::mem::take(&mut self.lookup_due) {
            let report = self.report();
            assert!(
                matches!(
                    report,
                    IntroReport::NoMark { .. } | IntroReport::Searched { .. }
                ),
                "{report:?}"
            );
            self.feed(report, Some(file));
        }
        let out = self.rig.s.mark_intro_start(Some(file), from, &self.rig.f);
        assert_eq!(out, [Effect::Notice(Notice::IntroStartSet(from))]);
        let out = self.rig.s.mark_intro_end(Some(file), to, &self.rig.f);
        assert_eq!(out, [Effect::Notice(Notice::IntroLearning)]);
    }

    fn intro_segments(&self) -> Vec<(f64, f64)> {
        self.rig
            .s
            .skip
            .segments()
            .iter()
            .filter(|s| s.kind == ChapterKind::Intro)
            .map(|s| (s.start, s.end))
            .collect()
    }

    fn searches(&self) -> usize {
        self.scan.searches.load(Ordering::SeqCst)
    }
}

#[test]
fn the_lookup_waits_for_the_audio_track_then_applies_the_answer_once() {
    let mut ir = IntroRig::new();
    *ir.scan.saved.lock().unwrap() = Some(mark("m1"));
    ir.answer("e1", found(5.0, 25.0));
    ir.open("e1", false, &story_only());
    assert!(ir.rig.s.intro_wanted());
    // The track is not known: every change of state leaves it alone.
    let waiting = ir.file("e1", false);
    ir.rig.s.intro_state_changed(Some(&waiting), &ir.rig.f);
    ir.silent();
    assert_eq!(ir.searches(), 0);
    // The track arrives.
    let file = ir.file("e1", true);
    ir.rig.s.intro_state_changed(Some(&file), &ir.rig.f);
    assert!(!ir.rig.s.intro_wanted());
    let (report, out) = ir.pump(Some(&file));
    assert!(matches!(
        report,
        IntroReport::Searched { found: Some(_), .. }
    ));
    assert!(out.is_empty());
    assert_eq!(ir.intro_segments(), [(5.0, 25.0)]);
    // No second lookup, whatever the state does.
    ir.rig.s.intro_state_changed(Some(&file), &ir.rig.f);
    ir.silent();
    assert_eq!(ir.searches(), 1);
    // The offer shows over the skip button.
    ir.at(10.0);
    ir.beat();
    assert_eq!(
        ir.take(),
        [skip_fx(SkipShown::Offer(ChapterKind::Intro), None, true)]
    );
}

#[test]
fn a_file_without_series_features_never_waits_for_a_lookup() {
    let mut ir = IntroRig::new();
    let path = ir.path("song");
    let file = OpenFile {
        load: 1,
        path: &path,
        series: false,
        duration: 40.0,
        chapters: &[],
        intro: None,
    };
    let out = ir.rig.s.loaded(file, None, &ir.rig.f);
    assert!(out.is_empty());
    assert!(!ir.rig.s.intro_wanted());
}

#[test]
fn an_intro_chapter_wins_and_nothing_is_looked_up() {
    let mut ir = IntroRig::new();
    *ir.scan.saved.lock().unwrap() = Some(mark("m1"));
    ir.answer("e1", found(12.0, 32.0));
    ir.open("e1", true, &show_chapters());
    ir.silent();
    assert_eq!(ir.searches(), 0);
    assert!(!ir.rig.s.intro_wanted());
    assert_eq!(ir.intro_segments(), [(5.0, 10.0)]);
}

#[test]
fn an_answer_the_session_knows_when_the_track_arrives_is_applied_without_a_search() {
    let mut ir = IntroRig::new();
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    ir.answer("e2", found(12.0, 32.0));
    *ir.scan.others.lock().unwrap() = vec![ir.path("e2")];
    let open = Arc::new(AtomicBool::new(false));
    *ir.scan.gate.lock().unwrap() = Some((ir.path("e2"), Arc::clone(&open)));
    ir.mark_range(&e1, 5.0, 25.0);
    let (report, out) = ir.pump(Some(&e1));
    assert!(matches!(report, IntroReport::Marked { .. }));
    assert_eq!(out, [Effect::Notice(Notice::IntroSearching)]);
    assert_eq!(ir.intro_segments(), [(5.0, 25.0)]);
    // The next file opens before its track is known; the scan reaches it meanwhile.
    ir.open("e2", false, &story_only());
    assert!(ir.intro_segments().is_empty());
    open.store(true, Ordering::SeqCst);
    let no_audio = ir.file("e2", false);
    let (report, out) = ir.pump(Some(&no_audio));
    assert!(matches!(
        report,
        IntroReport::Searched { found: Some(_), .. }
    ));
    assert!(out.is_empty());
    let (report, out) = ir.pump(Some(&no_audio));
    assert!(matches!(report, IntroReport::ScanDone { .. }));
    assert_eq!(
        out,
        [Effect::Notice(Notice::IntroFoundIn { found: 1, total: 1 })]
    );
    assert!(ir.intro_segments().is_empty());
    assert!(ir.rig.s.intro_wanted());
    let e2 = ir.file("e2", true);
    ir.rig.s.intro_state_changed(Some(&e2), &ir.rig.f);
    assert_eq!(ir.intro_segments(), [(12.0, 32.0)]);
    assert_eq!(ir.searches(), 1, "the answer came from memory");
}

#[test]
fn the_first_mark_joins_the_skip_button_and_says_it_is_searching() {
    let mut ir = IntroRig::new();
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    ir.mark_range(&e1, 5.0, 25.0);
    let (report, out) = ir.pump(Some(&e1));
    assert!(matches!(report, IntroReport::Marked { hashes: 100, .. }));
    assert_eq!(out, [Effect::Notice(Notice::IntroSearching)]);
    ir.at(6.0);
    ir.beat();
    assert_eq!(
        ir.take()[1..],
        [skip_fx(SkipShown::Offer(ChapterKind::Intro), None, true)]
    );
    let (report, out) = ir.pump(Some(&e1));
    assert!(matches!(report, IntroReport::ScanDone { total: 0, .. }));
    assert_eq!(out, [Effect::Notice(Notice::IntroMarked)]);
}

#[test]
fn a_search_result_for_another_file_is_not_applied_to_the_open_one() {
    let mut ir = IntroRig::new();
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    ir.answer("e2", found(30.0, 38.0));
    *ir.scan.others.lock().unwrap() = vec![ir.path("e2")];
    ir.mark_range(&e1, 5.0, 25.0);
    let (_, _) = ir.pump(Some(&e1));
    let (report, out) = ir.pump(Some(&e1));
    assert!(matches!(&report, IntroReport::Searched { path, .. } if *path == ir.path("e2")));
    assert!(out.is_empty());
    let (_, out) = ir.pump(Some(&e1));
    assert_eq!(
        out,
        [Effect::Notice(Notice::IntroFoundIn { found: 1, total: 1 })]
    );
    assert_eq!(ir.intro_segments(), [(5.0, 25.0)]);
}

#[test]
fn the_reports_of_a_cancelled_run_are_dropped() {
    let mut ir = IntroRig::new();
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    ir.mark_range(&e1, 5.0, 25.0);
    let report = ir.report();
    assert!(matches!(report, IntroReport::Marked { .. }));
    ir.rig.s.close_intro();
    assert!(ir.feed(report, Some(&e1)).is_empty());
    assert!(ir.intro_segments().is_empty());
}

#[test]
fn a_failed_mark_says_what_went_wrong_and_looks_the_file_up_again() {
    for (error, notice) in [
        (IntroError::TooQuiet, Notice::IntroTooQuiet),
        (IntroError::BadRange, Notice::IntroBadRange),
        (IntroError::Audio("x".into()), Notice::IntroUnreadable),
    ] {
        let mut ir = IntroRig::new();
        let e1 = ir.file("e1", true);
        ir.open("e1", true, &story_only());
        *ir.scan.make_error.lock().unwrap() = Some(error);
        ir.mark_range(&e1, 5.0, 25.0);
        let (report, out) = ir.pump(Some(&e1));
        assert!(matches!(report, IntroReport::MarkFailed { .. }));
        assert_eq!(out, [Effect::Notice(notice)]);
        // There is no mark, so the lookup that follows has nothing to say.
        let (report, out) = ir.pump(Some(&e1));
        assert!(matches!(report, IntroReport::NoMark { .. }));
        assert!(out.is_empty());
    }
}

#[test]
fn marking_is_refused_with_a_notice_that_says_why() {
    let mut ir = IntroRig::new();
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    let end = |ir: &mut IntroRig, at: f64| ir.rig.s.mark_intro_end(Some(&e1), at, &ir.rig.f);
    assert_eq!(end(&mut ir, 25.0), [Effect::Notice(Notice::IntroNoStart)]);
    ir.rig.s.mark_intro_start(Some(&e1), 5.0, &ir.rig.f);
    assert_eq!(end(&mut ir, 7.0), [Effect::Notice(Notice::IntroBadRange)]);
    assert_eq!(end(&mut ir, 400.0), [Effect::Notice(Notice::IntroBadRange)]);
    ir.scan.not_ready.store(true, Ordering::SeqCst);
    assert_eq!(end(&mut ir, 25.0), [Effect::Notice(Notice::IntroNoFfmpeg)]);
    ir.scan.not_ready.store(false, Ordering::SeqCst);
    assert_eq!(end(&mut ir, 25.0), [Effect::Notice(Notice::IntroLearning)]);
}

#[test]
fn a_file_that_cannot_be_marked_says_the_intro_is_unavailable() {
    let mut ir = IntroRig::new();
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    let unavailable = [Effect::Notice(Notice::IntroUnavailable)];
    let none = ir.rig.s.mark_intro_start(None, 5.0, &ir.rig.f);
    assert_eq!(none, unavailable);
    let no_audio = ir.file("e1", false);
    assert_eq!(
        ir.rig.s.mark_intro_end(Some(&no_audio), 25.0, &ir.rig.f),
        unavailable
    );
    for change in 0..3 {
        let mut f = ir.rig.f;
        match change {
            0 => f.casting = true,
            1 => f.loading = true,
            _ => f.has_media = false,
        }
        assert_eq!(ir.rig.s.mark_intro_start(Some(&e1), 5.0, &f), unavailable);
        assert_eq!(ir.rig.s.mark_intro_end(Some(&e1), 25.0, &f), unavailable);
    }
    // No intro session at all.
    let mut r = Rig::episode();
    assert_eq!(r.s.mark_intro_start(Some(&e1), 5.0, &r.f), unavailable);
    assert_eq!(r.s.mark_intro_end(Some(&e1), 25.0, &r.f), unavailable);
    assert!(!r.s.intro_wanted());
}

#[test]
fn the_mark_key_marks_the_start_then_the_end_and_a_position_before_the_start_marks_again() {
    let mut ir = IntroRig::new();
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    let key = |ir: &mut IntroRig, at: f64| ir.rig.s.mark_intro(Some(&e1), at, &ir.rig.f);
    assert_eq!(
        key(&mut ir, 5.0),
        [Effect::Notice(Notice::IntroStartSet(5.0))]
    );
    assert_eq!(
        key(&mut ir, 4.0),
        [Effect::Notice(Notice::IntroStartSet(4.0))]
    );
    assert_eq!(
        key(&mut ir, -3.0),
        [Effect::Notice(Notice::IntroStartSet(0.0))]
    );
    assert_eq!(key(&mut ir, 25.0), [Effect::Notice(Notice::IntroLearning)]);
}

#[test]
fn the_intro_menu_shows_the_start_waiting_and_whether_there_is_a_mark() {
    let mut ir = IntroRig::new();
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    let menu = ir.rig.s.intro_menu(Some(&e1), &ir.rig.f);
    assert_eq!(
        (menu.can_mark, menu.start_at, menu.has_mark),
        (true, None, false)
    );
    ir.rig.s.mark_intro_start(Some(&e1), 5.0, &ir.rig.f);
    let menu = ir.rig.s.intro_menu(Some(&e1), &ir.rig.f);
    assert_eq!(
        (menu.can_mark, menu.start_at, menu.has_mark),
        (true, Some(5.0), true)
    );
    let menu = ir.rig.s.intro_menu(None, &ir.rig.f);
    assert!(!menu.can_mark);
    assert_eq!(menu.start_at, None);
}

#[test]
fn forgetting_the_mark_removes_the_intro_and_says_so() {
    let mut ir = IntroRig::new();
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    ir.mark_range(&e1, 5.0, 25.0);
    ir.pump(Some(&e1));
    ir.pump(Some(&e1));
    assert_eq!(ir.intro_segments(), [(5.0, 25.0)]);
    let out = ir.rig.s.clear_intro(Some(&e1), &ir.rig.f);
    assert_eq!(out, [Effect::Notice(Notice::IntroCleared)]);
    assert!(ir.intro_segments().is_empty());
    assert!(!ir.rig.s.intro_wanted());
    assert!(!ir.rig.s.intro_menu(Some(&e1), &ir.rig.f).has_mark);
}

#[test]
fn forgetting_a_mark_that_stays_says_nothing_and_keeps_the_intro() {
    let mut ir = IntroRig::new();
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    ir.mark_range(&e1, 5.0, 25.0);
    ir.pump(Some(&e1));
    ir.pump(Some(&e1));
    ir.scan.clear_fails.store(true, Ordering::SeqCst);
    let out = ir.rig.s.clear_intro(Some(&e1), &ir.rig.f);
    assert!(out.is_empty());
    assert_eq!(ir.intro_segments(), [(5.0, 25.0)]);
}

#[test]
fn a_mark_that_changed_elsewhere_is_rebuilt_when_forgetting_it_fails() {
    let mut ir = IntroRig::new();
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    ir.mark_range(&e1, 5.0, 25.0);
    ir.pump(Some(&e1));
    ir.pump(Some(&e1));
    // Another window made another mark meanwhile.
    *ir.scan.saved.lock().unwrap() = Some(mark("m2"));
    ir.answer("e1", found(8.0, 28.0));
    ir.scan.clear_fails.store(true, Ordering::SeqCst);
    let out = ir.rig.s.clear_intro(Some(&e1), &ir.rig.f);
    assert!(out.is_empty());
    assert!(ir.intro_segments().is_empty());
    let (report, _) = ir.pump(Some(&e1));
    assert!(matches!(
        report,
        IntroReport::Searched { found: Some(_), .. }
    ));
    assert_eq!(ir.intro_segments(), [(8.0, 28.0)]);
}

#[test]
fn forgetting_with_no_file_or_no_session_does_nothing() {
    let mut r = Rig::episode();
    assert!(r.s.clear_intro(None, &r.f).is_empty());
    let mut ir = IntroRig::new();
    assert!(ir.rig.s.clear_intro(None, &ir.rig.f).is_empty());
}

#[test]
fn a_cast_closes_the_intro_and_the_file_is_looked_up_again_when_it_plays_here() {
    let mut ir = IntroRig::new();
    *ir.scan.saved.lock().unwrap() = Some(mark("m1"));
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    let (report, _) = ir.pump(Some(&e1));
    assert!(matches!(report, IntroReport::Searched { found: None, .. }));
    assert_eq!(ir.searches(), 1);
    assert!(!ir.rig.s.intro_wanted());
    ir.rig.s.cast_started();
    assert!(ir.rig.s.intro_wanted());
    ir.f.casting = true;
    ir.rig.s.intro_state_changed(Some(&e1), &ir.rig.f);
    ir.silent();
    assert_eq!(ir.searches(), 1);
    ir.f.casting = false;
    ir.rig.s.intro_state_changed(Some(&e1), &ir.rig.f);
    ir.pump(Some(&e1));
    assert_eq!(ir.searches(), 2);
    assert!(!ir.rig.s.intro_wanted());
}

#[test]
fn a_new_file_stops_the_lookup_of_the_old_one_and_its_report_is_dropped() {
    let mut ir = IntroRig::new();
    *ir.scan.saved.lock().unwrap() = Some(mark("m1"));
    ir.answer("e1", found(5.0, 25.0));
    let e1 = ir.file("e1", true);
    ir.open("e1", true, &story_only());
    let report = ir.report();
    // Another file opens before the report was handled.
    ir.open("e2", false, &story_only());
    assert!(ir.feed(report, Some(&e1)).is_empty());
    assert!(ir.intro_segments().is_empty());
}
