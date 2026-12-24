//! The row of the footer every part sits in, and the room a failure gets.

use super::*;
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
            vec![vec![Stop], vec![StopTranslation]],
        ),
        (
            working(),
            T::None,
            plain(),
            vec![vec![Stop], vec![Translate, Copy, Save]],
        ),
        (
            working(),
            translating(),
            translated(),
            vec![
                vec![ShowTranslations, Stop],
                vec![StopTranslation, Copy, Save],
            ],
        ),
        (
            stopped,
            T::None,
            plain(),
            vec![vec![Start], vec![Translate, Copy, Save]],
        ),
        (
            stopped,
            T::Partial,
            translated(),
            vec![vec![ShowTranslations, Start], vec![Translate, Copy, Save]],
        ),
        (failed, T::None, vec![], vec![vec![Start]]),
        (Ready, T::None, plain(), vec![vec![Translate, Copy, Save]]),
        (
            Ready,
            T::SameLanguage,
            plain(),
            vec![vec![Translate, Copy, Save]],
        ),
        (
            Ready,
            translating(),
            plain(),
            vec![vec![StopTranslation, Copy, Save]],
        ),
        (
            Ready,
            T::Ready,
            translated(),
            vec![vec![ShowTranslations, Copy, Save]],
        ),
        (Ready, T::Ready, plain(), vec![vec![Copy, Save]]),
        (
            Ready,
            T::Failed(TFail::Engine),
            translated(),
            vec![vec![ShowTranslations], vec![Translate, Copy, Save]],
        ),
        (NoSpeech, T::None, vec![], vec![]),
        (Reading, T::None, vec![], vec![]),
        (casting, T::None, plain(), vec![vec![Translate, Copy, Save]]),
        (
            casting,
            T::Partial,
            translated(),
            vec![vec![ShowTranslations], vec![Translate, Copy, Save]],
        ),
        (
            casting,
            T::Ready,
            translated(),
            vec![vec![ShowTranslations, Copy, Save]],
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
fn a_failure_beside_two_buttons_gets_a_row_of_its_own() {
    for (status, translation) in [
        (
            Status::Stopped { percent: 40 },
            Translation::Failed(TFail::Engine),
        ),
        (working(), Translation::Failed(TFail::Engine)),
        (Status::Failed(Fail::Disk), Translation::Partial),
    ] {
        let panel = footer(status, translation, &translated());
        let (_, message) = panel.message().unwrap();
        assert_eq!((message.x, message.w), (16.0, 400.0), "{status:?}");
        assert_eq!(button_rows(&panel).len(), 2);
        for part in panel.buttons() {
            let r = panel.part_rect(part).unwrap();
            assert!(r.y >= message.bottom() && r.bottom() <= 160.0, "{r:?}");
        }
        assert_eq!(message.y, panel.list_rect().bottom() + 8.0);
        assert_eq!(panel.list_rect().h, 32.0);
    }
    // Beside one button it stays on the row, and so does what is no failure.
    for (status, translation, shown) in [
        (Status::Failed(Fail::Disk), Translation::None, plain()),
        (
            Status::Stopped { percent: 40 },
            Translation::Partial,
            translated(),
        ),
    ] {
        let panel = footer(status, translation, &shown);
        let (_, message) = panel.message().unwrap();
        let button = panel.part_rect(Part::Start).unwrap();
        assert_eq!(message.y, button.y, "{status:?}");
        assert!(message.right() <= button.x);
    }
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
