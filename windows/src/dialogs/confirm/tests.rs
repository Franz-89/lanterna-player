use super::*;

use super::layout::BUTTON_GAP;
use super::layout::BUTTON_MIN_W;
use super::layout::CHECK;
use super::layout::KeyAction;
use super::layout::PAD_BOTTOM;
use super::layout::PAD_X;
use super::layout::PRIMARY;
use super::layout::TEXT_GAP;
use super::layout::TEXT_W;
use super::layout::is_affirmative;
use super::layout::key_action;
use super::layout::layout;
use super::layout::pixels;
use super::layout::place;
use lanterna_kit::strings::Key;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_LEFT;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_RIGHT;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_SPACE;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB;
#[test]
fn the_first_link_of_a_message_is_found_without_its_punctuation() {
    assert_eq!(
        first_link("Terms: https://ai.google.dev/gemma/terms\n(click)").as_deref(),
        Some("https://ai.google.dev/gemma/terms")
    );
    assert_eq!(
        first_link("See https://a.b/c.").as_deref(),
        Some("https://a.b/c")
    );
    assert_eq!(first_link("no link, http://plain"), None);
}

#[test]
fn the_buttons_sit_on_the_bottom_right() {
    let l = layout(60.0, [20.0, 40.0], None);
    let [first, second] = l.buttons;
    assert_eq!(
        l.size.0,
        TEXT_W + 2.0 * PAD_X,
        "narrow labels keep the text column width"
    );
    assert_eq!(second.right(), l.size.0 - PAD_X);
    assert_eq!(first.right() + BUTTON_GAP, second.x);
    assert_eq!(first.y, second.y);
    assert_eq!(l.text.bottom() + TEXT_GAP, first.y);
    assert_eq!(l.size.1, first.bottom() + PAD_BOTTOM);
    assert!(first.w >= BUTTON_MIN_W && second.w >= BUTTON_MIN_W);
}

#[test]
fn a_check_box_fits_between_the_message_and_the_buttons() {
    let plain = layout(60.0, [20.0, 40.0], None);
    let checked = layout(60.0, [20.0, 40.0], Some(120.0));
    let check = checked.check.unwrap();
    assert_eq!(plain.check, None);
    assert_eq!(plain.text, checked.text);
    assert_eq!(plain.size.0, checked.size.0);
    assert!(check.y > checked.text.bottom());
    assert!(check.bottom() <= checked.buttons[0].y);
    assert_eq!(checked.size.1 - plain.size.1, check.h);
}

#[test]
fn a_taller_message_makes_a_taller_window() {
    let short = layout(20.0, [30.0, 30.0], None);
    let tall = layout(120.0, [30.0, 30.0], None);
    assert_eq!(tall.size.1 - short.size.1, 100.0);
    assert_eq!(tall.size.0, short.size.0);
}

#[test]
fn long_labels_widen_the_window_without_overlap() {
    let l = layout(40.0, [220.0, 220.0], None);
    let [first, second] = l.buttons;
    assert!(l.size.0 > TEXT_W + 2.0 * PAD_X);
    assert!(first.x >= PAD_X && first.right() < second.x);
    assert_eq!(second.right(), l.size.0 - PAD_X);
}

#[test]
fn keys_move_the_focus_press_and_dismiss() {
    let action = |key, focus| key_action(key, focus, false, false);
    assert_eq!(action(VK_TAB.0, 0), Some(KeyAction::Focus(1)));
    assert_eq!(action(VK_TAB.0, 1), Some(KeyAction::Focus(0)));
    assert_eq!(action(VK_LEFT.0, 1), Some(KeyAction::Focus(0)));
    assert_eq!(action(VK_RIGHT.0, 0), Some(KeyAction::Focus(1)));
    assert_eq!(action(VK_RETURN.0, 1), Some(KeyAction::Press(1)));
    assert_eq!(action(VK_SPACE.0, 0), Some(KeyAction::Press(0)));
    assert_eq!(action(VK_ESCAPE.0, 0), Some(KeyAction::Dismiss));
    assert_eq!(action(u16::from(b'A'), 0), None);
}

#[test]
fn the_check_box_is_in_the_tab_order_and_space_toggles_it() {
    let action = |key, focus| key_action(key, focus, true, false);
    assert_eq!(action(VK_TAB.0, CHECK), Some(KeyAction::Focus(PRIMARY)));
    assert_eq!(action(VK_TAB.0, PRIMARY), Some(KeyAction::Focus(1)));
    assert_eq!(action(VK_TAB.0, 1), Some(KeyAction::Focus(CHECK)));
    assert_eq!(
        key_action(VK_TAB.0, PRIMARY, true, true),
        Some(KeyAction::Focus(CHECK))
    );
    assert_eq!(action(VK_SPACE.0, CHECK), Some(KeyAction::Toggle));
    assert_eq!(action(VK_RETURN.0, CHECK), Some(KeyAction::Press(PRIMARY)));
    assert_eq!(action(VK_ESCAPE.0, CHECK), Some(KeyAction::Dismiss));
}

#[test]
fn only_the_primary_button_answers_yes() {
    assert!(is_affirmative(Some(PRIMARY)));
    assert!(!is_affirmative(Some(1)));
    assert!(!is_affirmative(None), "closing the window is a no");
}

#[test]
fn the_labels_follow_the_kind_of_question() {
    assert!(matches!(
        label_keys(Buttons::OkCancel),
        [Key::DialogOk, Key::SetupCancel]
    ));
    assert!(matches!(
        label_keys(Buttons::YesNo),
        [Key::SettingYes, Key::SettingNo]
    ));
    assert!(matches!(
        label_keys(Buttons::Download),
        [Key::SpeechDownloadButton, Key::SetupCancel]
    ));
    assert!(matches!(
        label_keys(Buttons::Translate),
        [Key::TranslateAskYes, Key::TranslateAskNo]
    ));
    assert!(matches!(
        label_keys(Buttons::DeleteKeep),
        [Key::TranslationDeleteModel, Key::TranslationKeepModel]
    ));
}

#[test]
fn a_two_button_dialog_has_the_delete_button_as_default() {
    let keys = label_keys(Buttons::DeleteKeep);
    assert_eq!(keys[PRIMARY], Key::TranslationDeleteModel);
    assert_eq!(keys[1], Key::TranslationKeepModel);
    assert!(
        is_affirmative(Some(PRIMARY)),
        "pressing the primary (delete) button answers yes"
    );
    assert!(!is_affirmative(Some(1)), "pressing keep answers no");
    assert!(
        !is_affirmative(None),
        "dismissing the dialog keeps the model"
    );
    assert_eq!(
        key_action(VK_RETURN.0, PRIMARY, false, false),
        Some(KeyAction::Press(PRIMARY))
    );

    let l = layout(72.0, [130.0, 70.0], None);
    let [delete_btn, keep_btn] = l.buttons;
    assert!(delete_btn.x >= PAD_X);
    assert!(delete_btn.right() + BUTTON_GAP <= keep_btn.x + 0.01);
    assert_eq!(keep_btn.right(), l.size.0 - PAD_X);
}

#[test]
fn the_window_is_centred_and_kept_on_the_work_area() {
    let work = [0, 0, 1920, 1040];
    // Centred over the owner.
    assert_eq!(place([100, 100, 900, 700], (400, 200), work), (300, 300));
    // An owner that sticks out of the screen: the dialog stays inside.
    assert_eq!(place([-500, 900, 100, 1300], (400, 200), work), (0, 840));
    assert_eq!(place([1800, -200, 2400, 100], (400, 200), work), (1520, 0));
    // The work area of a second monitor.
    assert_eq!(
        place([2000, 0, 3000, 800], (400, 200), [1920, 0, 3840, 1040]),
        (2300, 300)
    );
}

#[test]
fn dip_lengths_cover_the_client_area() {
    assert_eq!(pixels(420.0, 1.0), 420);
    assert_eq!(pixels(420.5, 1.25), 526);
    assert_eq!(pixels(100.0, 1.5), 150);
}

#[test]
fn the_owner_is_enabled_again_only_when_the_last_dialog_closes() {
    // Distinct fake owner handles: the registry is process-wide and the tests run in parallel.
    let owner = 0x7001;
    assert!(owner_enter(owner, true));
    assert!(!owner_enter(owner, false));
    assert!(!owner_leave(owner), "one dialog is still open");
    assert!(owner_leave(owner), "the last one enables the owner");
    assert!(!owner_leave(owner), "nothing left to release");
}

#[test]
fn an_owner_that_was_disabled_stays_disabled() {
    let owner = 0x7002;
    assert!(owner_enter(owner, false));
    assert!(!owner_leave(owner));
}
