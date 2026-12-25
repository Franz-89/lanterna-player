//! Which parts and words exist in every state.

use super::*;
use Part::{Copy, Language, Save, ShowTranslations, Start, Stop, StopTranslation, Translate};

/// A state of the text, what starts or stops it, what it says and the words on its button.
type State = (
    Status,
    &'static [Part],
    Option<Message>,
    Option<&'static str>,
);

fn statuses() -> Vec<State> {
    let working = |phase| Status::Working { phase, percent: 34 };
    let text = |id| Some(Message::Text(id));
    let percent = |id| Some(Message::Percent(id, 34));
    let unavailable = |why, id| -> State { (Status::Unavailable(why), &[], text(id), None) };
    let stop =
        |phase, message| -> State { (working(phase), &[Stop], message, Some("transcript_stop")) };
    vec![
        unavailable(Unavailable::NotLocal, "transcript_not_local"),
        unavailable(Unavailable::NoAudio, "transcript_unavailable"),
        unavailable(Unavailable::UnknownLength, "transcript_unavailable"),
        unavailable(Unavailable::Casting, "transcript_casting"),
        unavailable(Unavailable::NoEngine, "speech_error_unavailable"),
        (
            Status::Empty,
            &[Start],
            text("transcript_empty"),
            Some("transcript_start"),
        ),
        stop(Phase::Preparing, text("transcript_preparing")),
        stop(
            Phase::Downloading(Download::Engine),
            percent("transcript_downloading"),
        ),
        stop(Phase::Generating, percent("transcript_working")),
        stop(Phase::Waiting, percent("transcript_working")),
        (
            Status::Stopped { percent: 34 },
            &[Start],
            percent("transcript_stopped"),
            Some("transcript_continue"),
        ),
        (Status::Reading, &[], text("transcript_preparing"), None),
        (Status::Ready, &[], None, None),
        (Status::NoSpeech, &[], text("transcript_no_speech"), None),
        (
            Status::Failed(Fail::Disk),
            &[Start],
            Some(Message::Failed(Fail::Disk)),
            Some("transcript_retry"),
        ),
    ]
}

fn translations() -> [Translation; 7] {
    let working = |phase| Translation::Working { phase, percent: 7 };
    [
        Translation::None,
        working(TPhase::Translating),
        working(TPhase::Downloading),
        Translation::Partial,
        Translation::Ready,
        Translation::Failed(TFail::Engine),
        Translation::Failed(TFail::Unknown),
    ]
}

fn check(
    state: &State,
    translation: Translation,
    shown: &[Line],
    can_save: bool,
    can_translate: bool,
) {
    let (status, action, message, start_label) = *state;
    let case = format!(
        "{status:?} {translation:?} {} lines, save {can_save}, translate {can_translate}",
        shown.len()
    );
    let mut panel = TranscriptPanel::new(432.0, 160.0);
    let v = View {
        status,
        translation,
        can_save,
        can_translate,
        ..view(shown, None)
    };
    panel.update(v, Instant::now(), &mut wrapped);

    let has_lines = !shown.is_empty();
    let translated = shown.iter().any(|line| line.translation.is_some());
    let translating_now = matches!(translation, Translation::Working { .. });
    let language = matches!(
        status,
        Status::Empty
            | Status::Ready
            | Status::NoSpeech
            | Status::Stopped { .. }
            | Status::Failed(_)
    ) && !translating_now;
    // It gives way to a failure that would not fit before the buttons.
    let failure = match status {
        Status::Failed(_) => true,
        Status::Stopped { .. } => {
            matches!(translation, Translation::Failed(_))
        }
        _ => false,
    };
    let language = language && !(has_lines && failure);
    let mut expected: Vec<Part> = language.then_some(Language).into_iter().collect();
    expected.extend(action);
    expected.extend(match translation {
        Translation::Working { .. } => Some(StopTranslation),
        _ => has_lines.then_some(Translate),
    });
    expected.extend(translated.then_some(ShowTranslations));
    if has_lines {
        expected.extend([Copy, Save]);
    }
    assert_eq!(panel.buttons().collect::<Vec<_>>(), expected, "{case}");

    for part in [
        Language,
        Start,
        Stop,
        Translate,
        StopTranslation,
        ShowTranslations,
        Copy,
        Save,
    ] {
        let there = expected.contains(&part);
        let off = (part == Translate && !can_translate) || (part == Save && !can_save);
        assert_eq!(panel.part_rect(part).is_some(), there, "{case} {part:?}");
        assert_eq!(panel.label(part).is_some(), there, "{case} {part:?}");
        assert_eq!(panel.enabled(part), there && !off, "{case} {part:?}");
        let outcome = if there && !off {
            Outcome::Do(part)
        } else {
            Outcome::None
        };
        assert_eq!(panel.click(part), outcome, "{case} {part:?}");
    }
    let ids: Vec<&str> = expected
        .iter()
        .map(|part| panel.label(*part).unwrap().id)
        .collect();
    for (i, id) in ids.iter().enumerate() {
        assert!(!ids[i + 1..].contains(id), "{case}: two buttons say {id}");
    }
    let start = start_label.filter(|_| expected.contains(&Start));
    assert_eq!(panel.label(Start).map(|l| l.id), start, "{case}");
    if expected.contains(&Translate) {
        assert_eq!(
            panel.label(Translate).map(|l| l.id),
            Some("transcript_translate"),
            "{case}"
        );
    }
    if expected.contains(&StopTranslation) {
        let label = if matches!(status, Status::Working { .. }) {
            Label {
                id: "transcript_stop_translation",
            }
        } else {
            Label {
                id: "transcript_stop",
            }
        };
        assert_eq!(panel.label(StopTranslation), Some(label), "{case}");
    }

    let translating = match translation {
        Translation::Working {
            phase: TPhase::Downloading,
            ..
        } => Some(Message::Percent("transcript_downloading", 7)),
        Translation::Working { .. } => Some(Message::Percent("transcript_translating", 7)),
        // The words of the subtitles for an unknown failure name subtitles there are none of.
        Translation::Failed(TFail::Unknown) => Some(Message::Text("transcript_translation_failed")),
        Translation::Failed(fail) => Some(Message::TranslationFailed(fail)),
        _ => None,
    };
    let urgent = matches!(translation, Translation::Failed(_))
        || translating == Some(Message::Percent("transcript_downloading", 7));
    let preparing = (!has_lines).then_some(Message::Text("transcript_preparing"));
    let words = match status {
        Status::Ready => translating.or(preparing),
        // Translation needs no recognition engine: what it does is said over the lack of one.
        Status::Unavailable(Unavailable::NoEngine) => translating.or(message),
        Status::Stopped { .. } => translating.or(message),
        Status::Working { .. } if urgent => translating,
        _ => message,
    };
    assert_eq!(panel.message().map(|m| m.0), words, "{case}");
    let message_id = match words {
        Some(Message::Text(id) | Message::Percent(id, _)) => Some(id),
        _ => None,
    };
    for id in ids.into_iter().chain(message_id) {
        assert!(super::super::text_ids().contains(&id), "{case}: {id}");
    }
    assert!(
        words.is_some() || !expected.is_empty(),
        "{case}: nothing shows"
    );
    if let Some((_, rect)) = panel.message() {
        assert!(rect.w > 0.0 && rect.h > 0.0, "{case} {rect:?}");
    }
}

#[test]
fn every_state_has_its_parts() {
    let mut translated = lines(2);
    translated[0].translation = Some("Frase".into());
    let texts = [Vec::new(), lines(2), translated];
    for state in statuses() {
        for translation in translations() {
            for shown in &texts {
                for can in [false, true] {
                    check(&state, translation, shown, can, true);
                    check(&state, translation, shown, can, false);
                }
            }
        }
    }
}
