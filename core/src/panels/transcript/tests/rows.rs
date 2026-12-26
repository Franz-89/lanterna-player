//! The row of the footer every part sits in, and the room a failure gets.

use super::*;
use crate::controls::Rect;
use Part::{Copy, Language, Save, ShowTranslations, Start, Stop, StopTranslation, Translate};

fn working() -> Status {
    Status::Working {
        phase: Phase::Generating,
        percent: 34,
    }
}

fn translating() -> Translation {
    Translation::Working {
        phase: TPhase::Translating,
        percent: 7,
    }
}

/// The buttons of the footer, a list for each of its rows from the top.
fn button_rows(panel: &TranscriptPanel) -> Vec<Vec<Part>> {
    let mut rows: Vec<(f32, Vec<Part>)> = Vec::new();
    for part in panel.buttons() {
        let y = panel.part_rect(part).unwrap().y;
        match rows.iter_mut().find(|row| row.0 == y) {
            Some(row) => row.1.push(part),
            None => rows.push((y, vec![part])),
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|row| row.1).collect()
}

fn footer(status: Status, translation: Translation, shown: &[Line]) -> TranscriptPanel {
    let mut panel = TranscriptPanel::new(432.0, 160.0);
    let v = View {
        status,
        translation,
        ..view(shown, None)
    };
    panel.update(v, Instant::now(), &mut wrapped);
    panel
}

fn plain() -> Vec<Line> {
    lines(2)
}

fn translated() -> Vec<Line> {
    let mut lines = lines(2);
    lines[0].translation = Some("Frase".into());
    lines
}

/// A state, its lines and the buttons expected in each row.
type Case = (Status, Translation, Vec<Line>, Vec<Vec<Part>>);

#[test]
fn every_part_sits_in_its_row() {
    use Status::{Empty, Failed, NoSpeech, Reading, Ready, Stopped, Unavailable as Off};
    use Translation as T;
    let stopped = Stopped { percent: 40 };
    let failed = Failed(Fail::Engine);
    let casting = Off(Unavailable::Casting);
    let cases: Vec<Case> = vec![
        (Empty, T::None, vec![], vec![vec![Language, Start]]),
        (working(), T::None, vec![], vec![vec![Stop]]),
        (
            working(),
            translating(),
            vec![],
            vec![vec![Stop, StopTranslation]],
        ),
        (
            working(),
            T::None,
            plain(),
            vec![vec![Stop, Translate], vec![Copy, Save]],
        ),
        (
            working(),
            translating(),
            translated(),
            vec![
                vec![Stop, StopTranslation],
                vec![ShowTranslations, Copy, Save],
            ],
        ),
        (
            stopped,
            T::None,
            plain(),
            vec![vec![Language, Start], vec![Translate, Copy, Save]],
        ),
        (
            stopped,
            T::Partial,
            translated(),
            vec![
                vec![Language, Start],
                vec![Translate, ShowTranslations, Copy, Save],
            ],
        ),
        (failed, T::None, vec![], vec![vec![Language, Start]]),
        (
            Ready,
            T::None,
            plain(),
            vec![vec![Language, Translate], vec![Copy, Save]],
        ),
        (
            Ready,
            translating(),
            plain(),
            vec![vec![StopTranslation], vec![Copy, Save]],
        ),
        (
            Ready,
            T::Ready,
            translated(),
            vec![
                vec![Language, Translate],
                vec![ShowTranslations, Copy, Save],
            ],
        ),
        (
            Ready,
            T::Failed(TFail::Engine),
            translated(),
            vec![
                vec![Language],
                vec![Translate, ShowTranslations, Copy, Save],
            ],
        ),
        (NoSpeech, T::None, vec![], vec![vec![Language]]),
        (Reading, T::None, vec![], vec![]),
        (
            casting,
            T::None,
            plain(),
            vec![vec![Translate], vec![Copy, Save]],
        ),
        (
            casting,
            T::Partial,
            translated(),
            vec![vec![Translate, ShowTranslations], vec![Copy, Save]],
        ),
    ];
    for (status, translation, shown, expected) in cases {
        let panel = footer(status, translation, &shown);
        assert_eq!(
            button_rows(&panel),
            expected,
            "{status:?} {translation:?} {} lines",
            shown.len()
        );
    }
}

#[test]
fn a_finished_text_takes_two_rows_and_one_when_it_fits() {
    let shown = translated();
    for (width, rows) in [(432.0, 2), (560.0, 2), (660.0, 1), (900.0, 1)] {
        let mut panel = TranscriptPanel::new(width, 160.0);
        let ready = View {
            status: Status::Ready,
            translation: Translation::Ready,
            ..view(&shown, None)
        };
        panel.update(ready, Instant::now(), &mut wrapped);
        let found = button_rows(&panel);
        assert_eq!(found.len(), rows, "at {width}: {found:?}");
        let order: Vec<Part> = found.concat();
        assert_eq!(
            order,
            [
                Part::Language,
                Part::Translate,
                Part::ShowTranslations,
                Part::Copy,
                Part::Save
            ]
        );
        // Nothing overlaps and nothing leaves the panel.
        for row in &found {
            let rects: Vec<Rect> = row.iter().map(|p| panel.part_rect(*p).unwrap()).collect();
            assert!(rects[0].x >= 16.0 && rects.last().unwrap().right() <= width - 16.0);
            assert!(
                rects
                    .windows(2)
                    .all(|w| w[0].right() + 8.0 <= w[1].x + 0.01),
                "{rects:?}"
            );
        }
    }
}

#[test]
fn a_failure_that_does_not_fit_beside_the_buttons_gets_a_row_of_its_own() {
    // Narrower than the narrowest window: the language giving way would not be enough.
    for (status, translation) in [
        (
            Status::Stopped { percent: 40 },
            Translation::Failed(TFail::Engine),
        ),
        (Status::Failed(Fail::Disk), Translation::Partial),
    ] {
        let mut panel = TranscriptPanel::new(360.0, 160.0);
        let shown = translated();
        let v = View {
            status,
            translation,
            ..view(&shown, None)
        };
        panel.update(v, Instant::now(), &mut wrapped);
        assert!(panel.enabled(Part::Language), "it stays: {status:?}");
        let (_, message) = panel.message().unwrap();
        assert_eq!((message.x, message.w), (16.0, 328.0), "{status:?}");
        assert_eq!(button_rows(&panel).len(), 2, "{status:?}");
        for part in panel.buttons() {
            let r = panel.part_rect(part).unwrap();
            assert!(r.y >= message.bottom() && r.bottom() <= 160.0, "{r:?}");
        }
        assert_eq!(message.y, panel.list_rect().bottom() + 8.0);
        assert_eq!(panel.list_rect().h, 32.0);
    }
    // Where it fits it stays on the row, and so does what is no failure.
    for (width, status, translation, shown, first) in [
        (
            432.0,
            working(),
            Translation::Failed(TFail::Engine),
            translated(),
            Part::Stop,
        ),
        (
            660.0,
            Status::Failed(Fail::Disk),
            Translation::None,
            plain(),
            Part::Language,
        ),
        (
            432.0,
            Status::Stopped { percent: 40 },
            Translation::Partial,
            translated(),
            Part::Language,
        ),
    ] {
        let mut panel = TranscriptPanel::new(width, 160.0);
        let v = View {
            status,
            translation,
            ..view(&shown, None)
        };
        panel.update(v, Instant::now(), &mut wrapped);
        let (_, message) = panel.message().unwrap();
        let button = panel.part_rect(first).unwrap();
        assert_eq!(message.y, button.y, "{status:?} at {width}");
        assert!(message.right() <= button.x);
    }
}

#[test]
fn the_language_button_is_there_when_nothing_runs() {
    use Status::{Empty, Failed, NoSpeech, Ready, Stopped, Unavailable as Off};
    let failed = Failed(Fail::Engine);
    let stopped = Stopped { percent: 40 };
    for status in [Empty, Ready, NoSpeech, failed, stopped] {
        // (A failure with a text takes its place: see below.)
        let shown = match status {
            Failed(_) => Vec::new(),
            _ => plain(),
        };
        let panel = footer(status, Translation::Ready, &shown);
        assert!(panel.enabled(Part::Language), "{status:?}");
        let panel = footer(status, translating(), &plain());
        assert_eq!(panel.part_rect(Part::Language), None, "{status:?}");
    }
    for status in [working(), Off(Unavailable::Casting), Status::Reading] {
        let panel = footer(status, Translation::None, &plain());
        assert_eq!(panel.part_rect(Part::Language), None, "{status:?}");
    }
}

#[test]
fn at_nothing_done_yet_the_panel_says_it_is_preparing() {
    let preparing = Some(Message::Text("transcript_preparing"));
    let status = |phase| Status::Working { phase, percent: 0 };
    for phase in [Phase::Generating, Phase::Waiting] {
        let panel = footer(status(phase), Translation::None, &plain());
        assert_eq!(panel.message().map(|m| m.0), preparing, "{phase:?}");
    }
    for phase in [TPhase::Translating, TPhase::Waiting] {
        let translation = Translation::Working { phase, percent: 0 };
        let panel = footer(Status::Ready, translation, &plain());
        assert_eq!(panel.message().map(|m| m.0), preparing, "{phase:?}");
    }
}

/// The keyboard is on `part` of a finished text, or of `status`; the panel then shows `next`.
fn focus_after(before: (Status, Translation), part: Part, next: (Status, Translation)) -> Part {
    let shown = translated();
    let mut panel = footer(before.0, before.1, &shown);
    assert!(panel.focus_part(part, &mut wrapped), "{part:?}");
    let v = View {
        status: next.0,
        translation: next.1,
        ..view(&shown, None)
    };
    panel.update(v, Instant::now(), &mut wrapped);
    panel.focus
}

#[test]
fn the_focus_of_a_button_that_goes_stays_among_the_buttons() {
    use Status::{Ready, Stopped};
    let ready = (Ready, Translation::Ready);
    let stopped = (Stopped { percent: 40 }, Translation::None);
    let busy = (working(), Translation::None);
    assert_eq!(focus_after(stopped, Part::Start, busy), Part::Stop);
    assert_eq!(focus_after(busy, Part::Stop, stopped), Part::Start);
    assert_eq!(
        focus_after(ready, Part::Translate, (Ready, translating())),
        Part::StopTranslation
    );
    for gone in [
        (stopped, Part::Language, busy),
        (ready, Part::Language, (Ready, translating())),
    ] {
        let focus = focus_after(gone.0, gone.1, gone.2);
        assert!(!matches!(focus, Part::Line(_)), "{focus:?}");
    }
    // Stop goes when the text is done: the button nearest to where it was.
    let focus = focus_after(busy, Part::Stop, ready);
    assert!(!matches!(focus, Part::Line(_)), "{focus:?}");
}

#[test]
fn narrowing_a_failure_keeps_the_focus_among_the_buttons() {
    let shown = translated();
    let mut panel = footer(Status::Failed(Fail::Disk), Translation::None, &shown);
    panel.set_size(660.0, 320.0, &mut wrapped);
    assert!(panel.focus_part(Part::Language, &mut wrapped));
    panel.set_size(432.0, 320.0, &mut wrapped);
    assert!(!panel.enabled(Part::Language));
    assert!(
        panel.enabled(panel.focus) && !matches!(panel.focus, Part::Line(_)),
        "{:?}",
        panel.focus
    );
}

#[test]
fn the_stop_that_names_the_translation_has_room_for_it() {
    let shown = translated();
    let panel = footer(working(), translating(), &shown);
    let stop = panel.part_rect(Part::StopTranslation).unwrap();
    assert!(stop.w >= 152.0, "{}", stop.w);
}

#[test]
fn the_language_button_has_room_for_its_name_and_value() {
    let now = Instant::now();
    for (width, language) in [
        (432.0, 225.0),
        (660.0, 225.0),
        (360.0, 208.0),
        (320.0, 168.0),
    ] {
        let mut panel = TranscriptPanel::new(width, 160.0);
        let empty = View {
            status: Status::Empty,
            ..view(&[], None)
        };
        panel.update(empty, now, &mut wrapped);
        let chosen = panel.part_rect(Part::Language).unwrap();
        let start = panel.part_rect(Part::Start).unwrap();
        assert_eq!(chosen.w, language, "at {width}");
        assert_eq!(
            (start.w, start.right()),
            (112.0, width - 16.0),
            "at {width}"
        );
        assert_eq!(chosen.y, start.y);
        assert!(chosen.x >= 16.0 && chosen.right() + 8.0 <= start.x);
    }
}

#[test]
fn the_language_gives_way_to_a_failure_that_would_need_a_row_of_its_own() {
    for (status, translation) in [
        (Status::Failed(Fail::Disk), Translation::None),
        (
            Status::Stopped { percent: 40 },
            Translation::Failed(TFail::Engine),
        ),
    ] {
        let panel = footer(status, translation, &translated());
        assert_eq!(panel.part_rect(Part::Language), None, "{status:?}");
        let (_, message) = panel.message().unwrap();
        let start = panel.part_rect(Part::Start).unwrap();
        assert_eq!(message.y, start.y, "{status:?}");
        assert!(message.right() <= start.x && message.w >= 240.0);
    }
    // With no text the message has the list to itself and the button stays.
    let panel = footer(Status::Failed(Fail::Disk), Translation::None, &[]);
    assert!(panel.enabled(Part::Language));
}

#[test]
fn the_language_comes_back_when_the_failure_notice_ends() {
    let now = Instant::now();
    let shown = translated();
    let mut panel = TranscriptPanel::new(432.0, 160.0);
    let v = View {
        status: Status::Stopped { percent: 40 },
        ..view(&shown, None)
    };
    panel.update(v, now, &mut wrapped);
    assert!(panel.focus_part(Part::Language, &mut wrapped));
    panel.show_notice(Notice::CopyFailed, now, &mut wrapped);
    assert_eq!(panel.part_rect(Part::Language), None);
    assert!(panel.enabled(panel.focus), "{:?}", panel.focus);
    assert!(!matches!(panel.focus, Part::Line(_)), "{:?}", panel.focus);
    assert!(panel.tick(now + std::time::Duration::from_secs(60), &mut wrapped));
    assert!(panel.enabled(Part::Language));
}

#[test]
fn no_state_takes_three_rows_at_432() {
    use Status::*;
    let now = Instant::now();
    let statuses = [
        Unavailable(super::Unavailable::Casting),
        Unavailable(super::Unavailable::NoEngine),
        Unavailable(super::Unavailable::NotLocal),
        Empty,
        working(),
        Stopped { percent: 40 },
        Reading,
        Ready,
        NoSpeech,
        Failed(Fail::Disk),
    ];
    let translations = [
        Translation::None,
        translating(),
        Translation::Partial,
        Translation::Ready,
        Translation::Failed(TFail::Engine),
    ];
    let notices = [
        None,
        Some(Notice::Copied),
        Some(Notice::CopyFailed),
        Some(Notice::Saved),
        Some(Notice::SaveFailed),
    ];
    for status in statuses {
        for translation in translations {
            for shown in [Vec::new(), plain(), translated()] {
                for notice in notices {
                    for can in [false, true] {
                        let mut panel = TranscriptPanel::new(432.0, 160.0);
                        let v = View {
                            status,
                            translation,
                            can_translate: can,
                            can_recognise: can,
                            ..view(&shown, None)
                        };
                        panel.update(v, now, &mut wrapped);
                        if let Some(notice) = notice {
                            panel.show_notice(notice, now, &mut wrapped);
                        }
                        let case = format!(
                            "{status:?} {translation:?} {} lines {notice:?}",
                            shown.len()
                        );
                        // Two rows of buttons or message, and the gaps.
                        assert!(panel.list_rect().h >= 160.0 - 88.0, "{case}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_language_is_off_where_recognition_cannot_start() {
    let shown = plain();
    for status in [Status::Ready, Status::NoSpeech] {
        let mut panel = TranscriptPanel::new(432.0, 160.0);
        let v = View {
            status,
            can_recognise: false,
            ..view(&shown, None)
        };
        panel.update(v, Instant::now(), &mut wrapped);
        assert!(panel.part_rect(Part::Language).is_some(), "{status:?}");
        assert!(!panel.enabled(Part::Language), "{status:?}");
    }
}
