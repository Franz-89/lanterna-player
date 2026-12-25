use super::effects::skip_prompt;
use super::power::run_power;
use crate::i18n::{self, Key};
use crate::platform::power::{Power, fake::RecordingPower};
use lanterna_core::media::chapters::ChapterKind;
use lanterna_core::media::skip::SkipShown;
use lanterna_core::media::sleep::SleepAction;

#[test]
fn only_suspend_and_shutdown_call_the_system() {
    let power = RecordingPower::default();
    for action in SleepAction::ALL {
        let result = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = std::rc::Rc::clone(&result);
        run_power(&power, action, Box::new(move |r| seen.set(r.is_ok())));
        assert!(result.get());
    }
    assert_eq!(*power.calls.borrow(), ["suspend", "shutdown"]);
}

#[test]
fn an_action_the_system_cannot_do_is_not_offered() {
    let none: &dyn Power = &RecordingPower::default();
    assert!(none.can(SleepAction::Pause) && none.can(SleepAction::Close));
    assert!(!none.can(SleepAction::Suspend) && !none.can(SleepAction::Shutdown));
    let both = RecordingPower {
        suspend_ok: true,
        shutdown_ok: true,
        ..Default::default()
    };
    let both: &dyn Power = &both;
    assert!(both.can(SleepAction::Suspend) && both.can(SleepAction::Shutdown));
}

#[test]
fn logind_answers_that_allow_an_action() {
    use crate::platform::power::allows;
    assert!(allows("yes"));
    assert!(allows("challenge"));
    assert!(!allows("no"));
    assert!(!allows("na"));
    assert!(!allows(""));
}

#[test]
fn the_skip_button_keeps_its_action_and_message() {
    let intro = ChapterKind::Intro;
    let offer = skip_prompt(SkipShown::Offer(intro), Some("Skipping in 3 s".into())).unwrap();
    assert_eq!(offer.label, i18n::text(Key::SkipIntro));
    assert_eq!(offer.message.as_deref(), Some("Skipping in 3 s"));
    assert!(!offer.end);
    let undo = skip_prompt(
        SkipShown::Undo(intro),
        Some(i18n::text(Key::SkippedIntro).into()),
    )
    .unwrap();
    assert_eq!(undo.label, i18n::text(Key::SkipUndo));
    assert_eq!(undo.message.as_deref(), Some(i18n::text(Key::SkippedIntro)));
    assert!(skip_prompt(SkipShown::Hidden, None).is_none());
    assert!(
        skip_prompt(SkipShown::Offer(ChapterKind::Credits), None)
            .unwrap()
            .end
    );
}
