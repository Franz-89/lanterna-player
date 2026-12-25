//! Saving, and the questions in the panel.

use super::*;

fn changed() -> Bench {
    let mut b = Bench::new();
    let out = b.panel.set_value(PartId::Contrast, 20.0);
    b.run(out);
    b
}

fn listed(b: &Bench, id: PartId) -> bool {
    b.panel.parts().iter().any(|p| p.id == id)
}

#[test]
fn overwriting_asks_first_with_the_keyboard_on_cancel() {
    let mut b = changed();
    b.panel.focus_part(PartId::Overwrite);
    assert_eq!(b.press(PartId::Overwrite), [EditRequest::AskLosses]);
    let dropped = vec![Dropped::GainMap, Dropped::Xmp];
    b.panel.ask_overwrite(Ok(dropped.clone()));
    assert_eq!(b.panel.page(), Some(Page::Overwrite));
    assert_eq!(b.panel.focus(), PartId::PageBack);
    assert_eq!(b.part(PartId::PageBack).name, t("setup_cancel"));
    assert_eq!(b.part(PartId::Title).name, t("edit_overwrite_title"));
    let losses = b.part(PartId::Losses).name;
    assert_eq!(losses.lines().count(), 3);
    assert!(dropped.iter().all(|d| losses.contains(t(dropped_id(*d)))));
    assert!(!listed(&b, PartId::Close));
    b.key(EditKey::Enter);
    assert_eq!(b.panel.page(), None);
    assert_eq!(b.panel.focus(), PartId::Overwrite, "where it was");
    b.panel.ask_overwrite(Ok(Vec::new()));
    assert!(!listed(&b, PartId::Losses));
    let out = b.press(PartId::PageOverwrite);
    assert_eq!(out, [EditRequest::Save(EditSave::Overwrite)]);
    assert!(listed(&b, PartId::Saving));
}

#[test]
fn only_the_texts_that_come_or_change_are_spoken() {
    let mut b = changed();
    let before = b.panel.spoken();
    assert!(
        before.iter().all(|(id, _)| id.is_spoken()),
        "a part that is not a text to read is left out"
    );
    b.panel.ask_overwrite(Ok(vec![Dropped::Xmp]));
    let after = b.panel.spoken();
    let said = newly_spoken(&before, &after);
    assert!(!said.is_empty());
    assert!(said.contains(&b.part(PartId::PageText).name));
    assert!(newly_spoken(&after, &b.panel.spoken()).is_empty(), "once");
}

#[test]
fn a_text_whose_words_changed_is_spoken_again() {
    let before = vec![
        (PartId::Message, "a".to_owned()),
        (PartId::Saving, "s".to_owned()),
    ];
    let after = vec![
        (PartId::Message, "b".to_owned()),
        (PartId::Saving, "s".to_owned()),
    ];
    assert_eq!(newly_spoken(&before, &after), ["b"]);
    assert_eq!(newly_spoken(&[], &before), ["a", "s"]);
}

#[test]
fn a_file_that_is_not_overwritten_says_why() {
    let mut b = Bench::with(SIZE, Err(Refusal::MotionPhoto), TALL);
    let out = b.panel.set_value(PartId::Contrast, 20.0);
    b.run(out);
    assert!(!b.part(PartId::Overwrite).enabled);
    assert_eq!(b.part(PartId::Refusal).name, t("edit_refusal_motion"));
    assert!(b.part(PartId::SaveCopy).enabled);
}

#[test]
fn closing_with_changes_asks_with_the_keyboard_on_keep_editing() {
    let mut b = changed();
    assert!(b.press(PartId::Close).is_empty());
    assert_eq!(b.panel.page(), Some(Page::Close));
    let focused = b.part(b.panel.focus());
    assert_eq!(focused.name, t("edit_keep_editing"));
    b.key(EditKey::Space);
    assert_eq!(b.panel.page(), None);
    b.press(PartId::Close);
    assert_eq!(b.press(PartId::PageDiscard), [EditRequest::Close]);
    let mut clean = Bench::new();
    assert_eq!(clean.press(PartId::Close), [EditRequest::Close]);
}

#[test]
fn save_and_close_closes_after_the_save_and_not_when_it_failed() {
    for error in [None, Some(EditError::NotWritable)] {
        let mut b = changed();
        b.press(PartId::Close);
        let out = b.press(PartId::PageSaveCopy);
        assert_eq!(out, [EditRequest::Save(EditSave::Copy)]);
        assert!(!b.closed);
        b.saving = false;
        if error.is_none() {
            b.saved = b.a().clone();
        }
        let out = b.panel.save_finished(b.state(), error.as_ref());
        b.run(out);
        assert_eq!(b.closed, error.is_none());
        assert_eq!(listed(&b, PartId::Message), error.is_some());
        if error.is_some() {
            let said = b.part(PartId::Message).name;
            assert_eq!(said, t("edit_error_not_writable"));
        }
    }
}

#[test]
fn a_save_that_runs_can_be_cancelled_and_closing_waits_for_it() {
    let mut b = changed();
    b.panel.focus_part(PartId::SaveCopy);
    b.key(EditKey::Enter);
    assert_eq!(b.panel.focus(), PartId::CancelSave);
    assert!(!listed(&b, PartId::SaveCopy));
    assert_eq!(b.press(PartId::CancelSave), [EditRequest::CancelSave]);
    assert!(b.press(PartId::Close).is_empty());
    assert_eq!(b.panel.page(), None);
    b.saving = false;
    b.saved = b.a().clone();
    let out = b.panel.save_finished(b.state(), None);
    assert_eq!(out, [EditRequest::Close]);
}

#[test]
fn after_a_save_the_keyboard_is_back_on_the_button() {
    let mut b = changed();
    b.panel.focus_part(PartId::SaveCopy);
    b.key(EditKey::Enter);
    b.saving = false;
    let out = b
        .panel
        .save_finished(b.state(), Some(&EditError::Cancelled));
    assert!(out.is_empty());
    assert_eq!(b.panel.focus(), PartId::SaveCopy);
    assert!(listed(&b, PartId::Message));
    b.press(PartId::Enhance);
    assert!(!listed(&b, PartId::Message), "gone with the next action");
}
