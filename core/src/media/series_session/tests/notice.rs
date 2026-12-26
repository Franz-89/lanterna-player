//! The words and the severity of every notice.

use super::*;
use crate::controls::notice::Severity;
use crate::media::intro::IntroError;
use crate::media::intro::session::MarkRefusal;
use std::collections::HashMap;
use std::sync::OnceLock;

fn english(id: &'static str) -> &'static str {
    static CATALOG: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    let catalog = CATALOG.get_or_init(|| {
        let table: toml::Table = include_str!("../../../../../shared/i18n/en.toml")
            .parse()
            .unwrap();
        table
            .into_iter()
            .filter_map(|(key, value)| {
                let text: &'static str = Box::leak(value.as_str()?.to_string().into_boxed_str());
                Some((key, text))
            })
            .collect()
    });
    catalog
        .get(id)
        .unwrap_or_else(|| panic!("en.toml has no text {id}"))
}

fn all() -> Vec<(Notice, Severity)> {
    use Severity::{Error, Info, Warning};
    vec![
        (Notice::NothingToSkip, Info),
        (Notice::NextCancelled, Info),
        (Notice::SleepSet(SleepSetting::Off), Info),
        (Notice::SleepSet(SleepSetting::Minutes(30)), Info),
        (Notice::SleepSet(SleepSetting::EndOfFile), Info),
        (Notice::SleepSet(SleepSetting::EndOfPlaylist), Info),
        (Notice::SleepPaused, Info),
        (Notice::SleepCancelled, Info),
        (Notice::SleepWaitsForConversion, Info),
        (
            Notice::SleepIn {
                action: SleepAction::Suspend,
                seconds: 12,
            },
            Info,
        ),
        (
            Notice::SleepIn {
                action: SleepAction::Shutdown,
                seconds: 12,
            },
            Info,
        ),
        (Notice::PowerFailed, Error),
        (Notice::IntroUnavailable, Warning),
        (Notice::IntroStartSet(75.0), Info),
        (Notice::IntroNoStart, Info),
        (Notice::IntroBadRange, Warning),
        (Notice::IntroNoFfmpeg, Error),
        (Notice::IntroFailed, Error),
        (Notice::IntroUnreadable, Warning),
        (Notice::IntroTooQuiet, Warning),
        (Notice::IntroLearning, Info),
        (Notice::IntroSearching, Info),
        (Notice::IntroMarked, Info),
        (Notice::IntroFoundIn { found: 3, total: 7 }, Info),
        (Notice::IntroCleared, Info),
    ]
}

#[test]
fn every_notice_has_a_text_that_exists_and_is_filled_in() {
    for (notice, _) in all() {
        let text = notice.text(&english);
        assert!(!text.is_empty(), "{notice:?}");
        assert!(!text.contains('{'), "{notice:?}: {text}");
    }
}

#[test]
fn the_texts_carry_their_values() {
    let say = |n: Notice| n.text(&english);
    let sleep_in = |action| Notice::SleepIn {
        action,
        seconds: 12,
    };
    assert!(say(sleep_in(SleepAction::Suspend)).contains("12"));
    assert!(say(sleep_in(SleepAction::Shutdown)).contains("12"));
    assert_ne!(
        say(sleep_in(SleepAction::Suspend)),
        say(sleep_in(SleepAction::Shutdown))
    );
    assert!(say(Notice::IntroStartSet(75.0)).contains("01:15"));
    let found = say(Notice::IntroFoundIn { found: 3, total: 7 });
    assert!(found.contains('3') && found.contains('7'), "{found}");
    assert!(say(Notice::SleepSet(SleepSetting::Minutes(30))).contains("30"));
}

#[test]
fn the_question_before_the_computer_goes_down_names_the_action_and_the_seconds() {
    let suspend = power_question(&english, SleepAction::Suspend, 30);
    let shutdown = power_question(&english, SleepAction::Shutdown, 30);
    assert!(suspend.contains("30") && shutdown.contains("30"));
    assert_ne!(suspend, shutdown);
}

#[test]
fn every_notice_has_its_severity() {
    for (notice, severity) in all() {
        assert_eq!(notice.severity(), severity, "{notice:?}");
    }
}

#[test]
fn the_seconds_before_power_down_are_brief_and_the_waiting_is_long_enough_to_be_read() {
    for (notice, _) in all() {
        let hold = match notice {
            Notice::SleepIn { .. } => Some(1_500),
            Notice::SleepWaitsForConversion => Some(8_000),
            _ => None,
        };
        assert_eq!(notice.hold_ms(), hold, "{notice:?}");
    }
}

#[test]
fn a_refused_mark_says_why() {
    assert_eq!(Notice::from(MarkRefusal::NoStart), Notice::IntroNoStart);
    assert_eq!(Notice::from(MarkRefusal::BadRange), Notice::IntroBadRange);
    assert_eq!(
        Notice::from(MarkRefusal::Unavailable),
        Notice::IntroNoFfmpeg
    );
    assert_eq!(Notice::from(MarkRefusal::CannotStart), Notice::IntroFailed);
}

#[test]
fn a_failed_mark_says_what_went_wrong() {
    use super::super::notice::mark_failed;
    assert_eq!(mark_failed(&IntroError::BadRange), Notice::IntroBadRange);
    assert_eq!(mark_failed(&IntroError::TooQuiet), Notice::IntroTooQuiet);
    assert_eq!(
        mark_failed(&IntroError::Audio("x".into())),
        Notice::IntroUnreadable
    );
    assert_eq!(
        mark_failed(&IntroError::Store("x".into())),
        Notice::IntroUnreadable
    );
}
