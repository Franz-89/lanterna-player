use std::rc::Rc;

use super::*;
use crate::engine::player::{EditSave, EditStart};
use crate::image::edit::Adjustments;
use crate::image::save::{CopyProposal, OutputFormat};
use crate::panels::photo_edit::{PartKind, Tab};
use crate::panels::settings::PanelTexts;
use crate::panels::tests::{setting, t};

/// The flow with its panel, as an app holds them.
struct Desk {
    flow: EditFlow,
    panel: EditPanel,
}

fn state(dirty: bool) -> EditState {
    EditState {
        adjustments: Adjustments::default(),
        can_undo: dirty,
        can_redo: false,
        dirty,
        analysis_ready: true,
        comparing: false,
        crop_tool: false,
        saving: false,
        output_size: (4000, 3000),
    }
}

fn desk(dirty: bool) -> Desk {
    let start = EditStart {
        size: (4000, 3000),
        can_overwrite: Ok(()),
        adjustments: Adjustments::default(),
    };
    let texts = PanelTexts {
        text: t,
        note_height: Rc::new(|_, _| 40.0),
        setting: setting(),
    };
    Desk {
        flow: EditFlow::new(),
        panel: EditPanel::new(&start, state(dirty), 900.0, texts),
    }
}

impl Desk {
    fn input(&mut self, act: impl FnOnce(&mut EditPanel) -> Vec<EditRequest>) -> EditTodo {
        self.flow.input(&mut self.panel, act)
    }

    fn press(&mut self, part: PartId) -> EditTodo {
        self.input(|p| p.press(part))
    }

    fn hear(&mut self, answer: EditAnswer) -> EditTodo {
        self.flow.hear(&mut self.panel, answer)
    }

    /// The player runs what waits and says that the session is as `state`.
    fn answer(&mut self, state: EditState) -> EditTodo {
        let (_, sent) = self.flow.queue().take();
        self.hear(EditAnswer::State(sent, state))
    }

    fn waiting(&self) -> Vec<EditRequest> {
        self.flow.queue().take().0
    }

    fn leaving(&self) -> bool {
        self.flow.leaving(&self.panel)
    }

    fn key(&mut self, key: Key, mods: Mods, repeat: bool) -> KeyUse {
        let down = EditKeyDown {
            key: Some(key),
            delete: false,
            mods,
            repeat,
        };
        self.flow.key(&mut self.panel, Platform::Linux, down).0
    }

    fn exposure(&self) -> f64 {
        let parts = self.panel.parts();
        let part = parts.iter().find(|p| p.id == PartId::Exposure).unwrap();
        match &part.kind {
            PartKind::Slider { range, .. } => range.value,
            _ => panic!("a slider"),
        }
    }
}

fn with_exposure(exposure: f32) -> Adjustments {
    Adjustments {
        exposure,
        ..Adjustments::default()
    }
}

fn set(exposure: f32) -> EditRequest {
    EditRequest::Set(with_exposure(exposure))
}

#[test]
fn changes_that_pile_up_become_the_last_one() {
    let queue = EditQueue::default();
    let first = queue.push(vec![EditRequest::BeginGesture, set(0.1)]);
    assert_eq!(first, (1, true));
    assert_eq!(queue.push(vec![set(0.2)]), (2, false), "asked for already");
    queue.push(vec![set(0.3)]);
    queue.push(vec![EditRequest::Commit]);
    let expected = vec![EditRequest::BeginGesture, set(0.3), EditRequest::Commit];
    assert_eq!(queue.take(), (expected, 4));
    assert_eq!(queue.push(Vec::new()), (5, true), "asks for the state only");
}

#[test]
fn the_changes_of_two_gestures_are_not_merged() {
    let queue = EditQueue::default();
    let gesture = |value| vec![EditRequest::BeginGesture, set(value), EditRequest::Commit];
    queue.push(gesture(0.1));
    queue.push(gesture(0.2));
    queue.push(vec![EditRequest::Undo, set(0.4)]);
    let last = vec![EditRequest::Undo, set(0.4)];
    assert_eq!(queue.take().0, [gesture(0.1), gesture(0.2), last].concat());
}

#[test]
fn a_late_answer_opens_nothing() {
    let mut opening = EditOpening::default();
    let first = opening.ask().unwrap();
    assert_eq!(opening.ask(), None, "one is on its way");
    opening.cancel();
    let second = opening.ask().unwrap();
    assert_ne!(first, second);
    assert!(!opening.answered(first));
    assert!(opening.answered(second));
    assert!(!opening.answered(second), "once");
    assert!(opening.ask().is_some());
}

#[test]
fn an_older_state_never_replaces_what_the_panel_shows() {
    let mut e = desk(false);
    let answer = |exposure| EditState {
        adjustments: with_exposure(exposure),
        ..state(true)
    };
    let first = e.input(|p| p.set_value(PartId::Exposure, 1.0));
    assert!(first.requests);
    let (_, sent) = e.flow.queue().take();
    e.input(|p| p.set_value(PartId::Exposure, 2.0));
    let shown = e.exposure();
    e.hear(EditAnswer::State(sent, answer(1.0)));
    assert_eq!(e.exposure(), shown, "the answer to the first change");
    e.answer(answer(0.5));
    assert_ne!(e.exposure(), shown, "the answer to the last one");
}

#[test]
fn what_waits_for_the_editor_waits_for_the_answer_about_unsaved_changes() {
    let mut clean = desk(false);
    let todo = clean.input(EditPanel::request_close);
    assert!(todo.closed && todo.requests && clean.flow.closed());
    assert_eq!(clean.waiting(), [EditRequest::Close]);

    let mut asked = desk(true);
    assert!(!asked.input(EditPanel::request_close).closed);
    assert!(asked.leaving());
    assert_eq!(asked.panel.page(), Some(Page::Close));
    assert!(asked.press(PartId::PageDiscard).closed);

    let mut stays = desk(true);
    stays.input(EditPanel::request_close);
    stays.press(PartId::PageBack);
    assert!(!stays.flow.closed() && !stays.leaving());
}

#[test]
fn a_save_asked_for_on_the_way_out_closes_the_editor_when_it_is_done() {
    let leave = || {
        let mut e = desk(true);
        e.input(EditPanel::request_close);
        e.press(PartId::PageSaveCopy);
        assert!(e.waiting().contains(&EditRequest::Save(EditSave::Copy)));
        assert!(!e.flow.closed() && e.leaving(), "until it is saved");
        e
    };
    let mut saved = leave();
    assert!(saved.flow.save_ended(None).requests, "asks for the state");
    assert!(saved.answer(state(false)).closed);

    let mut failed = leave();
    failed.hear(EditAnswer::NotSaved(EditError::NotWritable));
    assert!(failed.leaving(), "until the panel says why");
    assert!(!failed.answer(state(true)).closed);
    assert!(!failed.leaving());
    let parts = failed.panel.parts();
    let message = parts.iter().find(|p| p.id == PartId::Message);
    assert!(message.unwrap().id.is_spoken());
}

#[test]
fn nothing_reaches_the_player_after_the_end() {
    let mut e = desk(true);
    let end = e.flow.end(true);
    assert!(end.requests && end.closed);
    assert_eq!(e.waiting(), [EditRequest::Close]);
    let nothing = EditTodo::default();
    assert_eq!(e.flow.end(true), nothing, "it ends once");
    assert_eq!(e.input(|p| p.set_value(PartId::Exposure, 1.0)), nothing);
    assert_eq!(e.flow.ask_state(), nothing);
    assert_eq!(e.flow.save_ended(None), nothing);
    assert_eq!(e.hear(EditAnswer::State(9, state(true))), nothing);
    assert_eq!(e.key(Key::Escape, Mods::default(), false), KeyUse::Unused);
    assert!(e.waiting().is_empty());

    let mut told = desk(true);
    assert!(!told.flow.end(false).requests, "the player knows");
    assert!(told.waiting().is_empty());
}

#[test]
fn the_keys_of_the_panel() {
    let plain = Mods::default();
    let of = |platform, key, delete, mods| {
        let down = EditKeyDown {
            key,
            delete,
            mods,
            repeat: false,
        };
        EditKey::of(platform, down)
    };
    let shift = Mods {
        shift: true,
        ..plain
    };
    for platform in [Platform::Windows, Platform::Linux, Platform::MacOs] {
        let of = |key, mods| of(platform, Some(key), false, mods);
        assert_eq!(of(Key::Left, plain), Some(EditKey::Left));
        let back = EditKey::Tab { backwards: true };
        assert_eq!(of(Key::Tab, shift), Some(back));
        assert_eq!(of(Key::Char('m'), plain), None);
    }
    let backspace = |platform| of(platform, Some(Key::Backspace), false, plain);
    assert_eq!(backspace(Platform::MacOs), Some(EditKey::Delete));
    assert_eq!(backspace(Platform::Windows), None);
    let delete = of(Platform::Linux, None, true, plain);
    assert_eq!(delete, Some(EditKey::Delete));

    let alt = Mods { alt: true, ..plain };
    let primary = Mods {
        primary: true,
        ..plain
    };
    let control = Mods {
        control: true,
        ..plain
    };
    assert!(EditKey::Left.is_for_panel(plain, false));
    assert!(EditKey::Left.is_for_panel(alt, true), "resizes the frame");
    assert!(!EditKey::Left.is_for_panel(alt, false));
    assert!(!EditKey::Enter.is_for_panel(alt, true));
    assert!(!EditKey::Left.is_for_panel(primary, true));
    assert!(!EditKey::Left.is_for_panel(control, true));
}

#[test]
fn a_held_escape_leaves_one_thing_and_letters_go_to_the_player() {
    let plain = Mods::default();
    let mut e = desk(true);
    assert_eq!(e.key(Key::Escape, plain, false), KeyUse::Editor);
    assert_eq!(e.panel.page(), Some(Page::Close));
    assert_eq!(e.key(Key::Escape, plain, true), KeyUse::Editor);
    assert_eq!(e.panel.page(), Some(Page::Close), "still the question");
    assert_eq!(e.key(Key::Char('m'), plain, false), KeyUse::Unused);
    assert_eq!(e.key(Key::Tab, plain, false), KeyUse::Panel);
}

#[test]
fn the_histogram_is_wanted_on_the_curves_only() {
    let mut e = desk(false);
    assert!(!e.press(PartId::TabColor).histogram);
    assert!(e.press(PartId::TabCurves).histogram);
    assert!(e.answer(state(true)).histogram, "after a change");
    // Also after a state that is too old for the panel.
    assert!(e.hear(EditAnswer::State(0, state(true))).histogram);
    e.press(PartId::TabLight);
    assert!(!e.answer(state(true)).histogram);
}

#[test]
fn the_place_of_the_picture_is_read_while_something_lies_on_it() {
    let mut e = desk(false);
    assert!(!e.press(PartId::TabColor).picture);
    assert!(e.press(PartId::TabCrop).picture);
    assert!(e.panel.needs_picture());
    e.panel.set_picture(Some([100.0, 50.0, 800.0, 600.0]), 2.0);
    assert!(e.panel.crop_frame().is_some());
    assert!(e.answer(state(true)).picture, "it may lie elsewhere");
    e.press(PartId::TabLight);
    e.press(PartId::TabCrop);
    assert!(e.panel.crop_frame().is_none(), "until it is read again");
}

#[test]
fn following_reads_the_picture_only_while_something_lies_on_it() {
    let place = [100.0, 50.0, 800.0, 600.0];
    let mut e = desk(false);
    e.press(PartId::TabColor);
    let followed = e
        .flow
        .follow_picture(&mut e.panel, 2.0, || panic!("nothing lies on the picture"));
    assert!(!followed);
    e.press(PartId::TabCrop);
    assert!(e.flow.follow_picture(&mut e.panel, 2.0, || Some(place)));
    assert!(e.panel.crop_frame().is_some());
    e.flow.end(true);
    let followed = e
        .flow
        .follow_picture(&mut e.panel, 2.0, || panic!("the editor is over"));
    assert!(!followed);
}

#[test]
fn following_without_a_place_takes_the_frame_away() {
    let mut e = desk(false);
    e.press(PartId::TabCrop);
    e.panel.set_picture(Some([100.0, 50.0, 800.0, 600.0]), 2.0);
    assert!(e.flow.follow_picture(&mut e.panel, 2.0, || None));
    assert!(e.panel.crop_frame().is_none());
}

#[test]
fn the_pointer_holds_the_panel_or_the_picture() {
    let mut e = desk(false);
    let parts = e.panel.parts();
    let tab = parts.iter().find(|p| p.id == PartId::TabCrop).unwrap().rect;
    let (x, y) = (tab.x + 10.0, tab.y + 10.0);
    let Desk { flow, panel } = &mut e;
    assert!(flow.pointer_move(panel, x, y, true).0, "over the tab");
    assert_eq!(flow.hovered(), Some(PartId::TabCrop));
    assert!(!flow.pointer_move(panel, x + 1.0, y, true).0, "still");
    assert!(flow.pointer_move(panel, -1.0, -1.0, false).0, "it left");

    let _ = flow.pointer_down(panel, x, y, false);
    assert_eq!(flow.hold(), Some(EditHold::Panel));
    let _ = flow.pointer_up(panel, x, y);
    assert_eq!((flow.hold(), panel.tab()), (None, Tab::Crop));

    panel.set_picture(Some([100.0, 50.0, 800.0, 600.0]), 1.0);
    assert!(!flow.picture_down(panel, 5.0, 5.0).0, "beside the picture");
    assert!(flow.picture_down(panel, 100.0, 50.0).0);
    assert_eq!(flow.hold(), Some(EditHold::Picture));
    let _ = flow.picture_move(panel, 200.0, 150.0);
    let _ = flow.pointer_cancel(panel);
    assert_eq!(flow.hold(), None);
}

#[test]
fn a_part_that_cannot_be_used_is_not_there_for_assistive_clients() {
    let mut e = desk(false);
    let usable = |e: &Desk, id: PartId| e.flow.usable_part(&e.panel, id.code());
    assert_eq!(usable(&e, PartId::Undo), None, "nothing to undo");
    assert_eq!(usable(&e, PartId::Exposure), Some(PartId::Exposure));
    assert_eq!(usable(&e, PartId::Graph), None, "another tab");
    assert_eq!(e.flow.usable_part(&e.panel, -1), None);
    let frame = PartId::CropFrame.code();
    assert!(!e.flow.focus_part(&mut e.panel, frame));
    e.press(PartId::TabCrop);
    e.panel.set_picture(Some([100.0, 50.0, 800.0, 600.0]), 1.0);
    assert!(e.flow.focus_part(&mut e.panel, frame));
}

fn proposal() -> CopyProposal {
    CopyProposal {
        folder: Some("/photos".into()),
        name: "a-edited.jpg".into(),
        format: OutputFormat::Jpeg,
    }
}

/// A desk whose Save a copy was answered with the question about the place.
fn asked_place() -> Desk {
    let mut d = desk(true);
    d.press(PartId::SaveCopy);
    let (_, sent) = d.flow.queue().take();
    d.hear(EditAnswer::ChoosePlace(proposal()));
    // The state the player says right after: nothing runs yet, the panel waits all the same.
    d.hear(EditAnswer::State(sent, state(true)));
    d
}

#[test]
fn a_save_waits_while_the_user_chooses_the_file() {
    let mut d = asked_place();
    assert!(d.leaving() && d.panel.state.saving);
    d.flow.save_to("/elsewhere/a.jpg".into());
    assert_eq!(
        d.waiting(),
        [EditRequest::SaveTo("/elsewhere/a.jpg".into())]
    );
}

#[test]
fn a_cancelled_dialog_keeps_the_edits_and_forgets_the_way_out() {
    let mut d = asked_place();
    // Something asks to leave while the dialog is open: no question, it waits for the save.
    d.input(EditPanel::request_close);
    assert!(d.panel.page().is_none() && d.leaving());
    d.flow.save_dropped(&mut d.panel);
    assert!(!d.leaving() && !d.panel.state.saving);
    assert!(d.panel.state.dirty && d.panel.message.is_none() && !d.flow.closed());
    // The next save that ends does not close the editor by itself.
    let todo = d.flow.save_ended(None);
    assert!(todo.requests && !d.answer(state(false)).closed);
}

#[test]
fn a_cancelled_dialog_from_the_close_question_stays_in_the_editor() {
    let mut d = desk(true);
    d.input(EditPanel::request_close);
    d.press(PartId::PageSaveCopy);
    d.flow.queue().take();
    d.hear(EditAnswer::ChoosePlace(proposal()));
    d.flow.save_dropped(&mut d.panel);
    assert!(!d.flow.closed() && !d.leaving() && d.panel.state.dirty);
    assert!(d.waiting().is_empty());
}
