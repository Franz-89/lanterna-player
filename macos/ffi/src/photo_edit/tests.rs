use std::sync::mpsc::channel;

use lc::EditSave;
use lc::image::edit::Adjustments;
use lc::input::{Key, Mods};
use lc::panels::photo_edit::{EditKey, Page, Tab};

use super::editing::{Hold, edit_key_of, takes_key};
use super::requests::{News, Queue};
use super::*;
use crate::bar::LayoutRect;
use crate::strings::{Lang, set_language};

const SIZE: (u32, u32) = (4000, 3000);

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
        output_size: SIZE,
    }
}

fn editing(dirty: bool) -> Editing {
    set_language(Lang::En);
    let start = EditStart {
        size: SIZE,
        can_overwrite: Ok(()),
        adjustments: Adjustments::default(),
    };
    let texts = PanelTexts {
        text: by_id,
        note_height: Rc::new(|_, _| 40.0),
        setting: Rc::new(|| NoteSetting {
            language: "",
            scale: 1.0,
        }),
    };
    Editing::new(EditPanel::new(&start, state(dirty), 900.0, texts))
}

fn set(exposure: f32) -> EditRequest {
    EditRequest::Set(Adjustments {
        exposure,
        ..Adjustments::default()
    })
}

/// The view with its place on the picture known, as `PhotoEditor::follow_picture` leaves it.
fn on_picture(editing: &mut Editing) -> EditorView {
    editing
        .panel
        .set_picture(Some([100.0, 50.0, 800.0, 600.0]), 2.0);
    view::of(editing)
}

fn part_of(view: &EditorView, id: PartId) -> &EditorPart {
    view.parts
        .iter()
        .find(|p| p.id == id.code())
        .expect("the part is there")
}

#[test]
fn changes_that_pile_up_become_the_last_one() {
    let queue = Queue::default();
    assert_eq!(
        queue.push(vec![EditRequest::BeginGesture, set(0.1)]),
        (1, true)
    );
    assert_eq!(queue.push(vec![set(0.2)]), (2, false), "asked for already");
    queue.push(vec![set(0.3)]);
    queue.push(vec![EditRequest::Commit]);
    let (requests, sent) = queue.take();
    assert_eq!(
        requests,
        [EditRequest::BeginGesture, set(0.3), EditRequest::Commit]
    );
    assert_eq!(sent, 4);
    assert_eq!(queue.push(Vec::new()), (5, true), "asks for the state only");
}

#[test]
fn the_changes_of_two_gestures_are_not_merged() {
    let queue = Queue::default();
    let gesture = |value| vec![EditRequest::BeginGesture, set(value), EditRequest::Commit];
    queue.push(gesture(0.1));
    queue.push(gesture(0.2));
    queue.push(vec![EditRequest::Undo, set(0.4)]);
    let expected = [
        gesture(0.1),
        gesture(0.2),
        vec![EditRequest::Undo, set(0.4)],
    ]
    .concat();
    assert_eq!(queue.take().0, expected);
}

#[test]
fn an_older_state_never_replaces_what_the_panel_shows() {
    let mut e = editing(false);
    let exposure = |e: &Editing| match part_of(&view::of(e), PartId::Exposure).kind {
        EditorPartKind::Slider { range, .. } => range.value,
        _ => panic!("a slider"),
    };
    let first = e.input(|p| p.set_value(PartId::Exposure, 1.0));
    assert!(first.requests);
    let (_, sent) = e.queue().take();
    e.input(|p| p.set_value(PartId::Exposure, 2.0));
    let answer = |value: f32| EditState {
        adjustments: Adjustments {
            exposure: value,
            ..Adjustments::default()
        },
        ..state(true)
    };
    let shown = exposure(&e);
    e.hear(News::State(sent, answer(1.0)));
    assert_eq!(exposure(&e), shown, "the answer to the first change");
    let (_, sent) = e.queue().take();
    e.hear(News::State(sent, answer(0.5)));
    assert_ne!(exposure(&e), shown, "the answer to the last one");
}

#[test]
fn what_waits_for_the_editor_waits_for_the_answer_about_unsaved_changes() {
    let mut clean = editing(false);
    clean.input(EditPanel::request_close);
    assert!(clean.closed, "nothing to lose");
    assert!(clean.queue().take().0.contains(&EditRequest::Close));

    let mut asked = editing(true);
    asked.input(EditPanel::request_close);
    assert!(!asked.closed && asked.leaving());
    assert_eq!(asked.panel.page(), Some(Page::Close));
    asked.input(|p| p.press(PartId::PageDiscard));
    assert!(asked.closed);

    let mut stays = editing(true);
    stays.input(EditPanel::request_close);
    stays.input(|p| p.press(PartId::PageBack));
    assert!(!stays.closed && !stays.leaving());
}

#[test]
fn a_save_asked_for_on_the_way_out_closes_the_editor_when_it_is_done() {
    let leave = || {
        let mut e = editing(true);
        e.input(EditPanel::request_close);
        e.input(|p| p.press(PartId::PageSaveCopy));
        let (requests, _) = e.queue().take();
        assert!(requests.contains(&EditRequest::Save(EditSave::Copy)));
        assert!(!e.closed && e.leaving(), "until it is saved");
        e
    };
    let mut saved = leave();
    assert!(saved.save_ended(None).requests, "asks for the state");
    let (_, sent) = saved.queue().take();
    saved.hear(News::State(sent, state(false)));
    assert!(saved.closed);

    let mut failed = leave();
    failed.hear(News::NotSaved(EditError::NotWritable));
    let (_, sent) = failed.queue().take();
    failed.hear(News::State(sent, state(true)));
    assert!(!failed.closed && !failed.leaving());
    let view = view::of(&failed);
    let message = part_of(&view, PartId::Message);
    assert_eq!(message.tone, EditorTone::Warning);
    assert!(message.spoken);
}

#[test]
fn nothing_reaches_the_player_after_the_end() {
    let mut e = editing(true);
    assert!(e.end(true).requests);
    assert_eq!(e.queue().take().0, [EditRequest::Close]);
    assert_eq!(e.end(true), Todo::default());
    assert_eq!(
        e.input(|p| p.set_value(PartId::Exposure, 1.0)),
        Todo::default()
    );
    assert_eq!(e.ask_state(), Todo::default());
    assert!(!e.key(Key::Escape, Mods::default(), false).0);
    assert!(e.queue().take().0.is_empty());

    let mut told = editing(true);
    assert_eq!(told.end(false), Todo::default(), "the player knows");
    assert!(told.queue().take().0.is_empty());
}

#[test]
fn an_open_editor_leaves_only_zoom_and_pan_of_the_viewer() {
    let all = MediaProfile {
        rotate: true,
        slideshow: true,
        view360: true,
        fill_screen: true,
        aspect: true,
        cast: true,
        zoom_pan: true,
        edit: true,
        ..lc::MediaProfile::default().into()
    };
    let reduced = profile_while_editing(all);
    let expected = MediaProfile {
        rotate: false,
        slideshow: false,
        view360: false,
        fill_screen: false,
        aspect: false,
        cast: false,
        ..all
    };
    assert_eq!(reduced, expected);
}

#[test]
fn the_keys_of_the_panel() {
    let plain = Mods::default();
    let with = |change: fn(&mut Mods)| {
        let mut mods = plain;
        change(&mut mods);
        mods
    };
    let (option, command, control) = (
        with(|m| m.alt = true),
        with(|m| m.primary = true),
        with(|m| m.control = true),
    );
    assert_eq!(edit_key_of(Key::Left, false), Some(EditKey::Left));
    let back = EditKey::Tab { backwards: true };
    assert_eq!(edit_key_of(Key::Tab, true), Some(back));
    assert_eq!(edit_key_of(Key::Backspace, false), Some(EditKey::Delete));
    assert_eq!(edit_key_of(Key::Char('m'), false), None);

    assert!(takes_key(EditKey::Left, plain, false));
    assert!(takes_key(EditKey::Left, option, true));
    assert!(!takes_key(EditKey::Left, option, false));
    assert!(!takes_key(EditKey::Enter, option, true));
    assert!(!takes_key(EditKey::Left, command, true));
    assert!(!takes_key(EditKey::Left, control, true));
}

#[test]
fn a_held_escape_leaves_one_thing_and_letters_go_to_the_player() {
    let plain = Mods::default();
    let mut e = editing(true);
    assert!(e.key(Key::Escape, plain, false).0);
    assert_eq!(e.panel.page(), Some(Page::Close));
    assert!(e.key(Key::Escape, plain, true).0);
    assert_eq!(e.panel.page(), Some(Page::Close), "still the question");
    assert!(!e.key(Key::Char('m'), plain, false).0);
}

#[test]
fn the_histogram_is_wanted_on_the_curves_only() {
    let mut e = editing(false);
    assert!(!e.input(|p| p.press(PartId::TabColor)).histogram);
    assert!(e.input(|p| p.press(PartId::TabCurves)).histogram);
    assert_eq!(e.panel.tab(), Tab::Curves);
    let (_, sent) = e.queue().take();
    assert!(
        e.hear(News::State(sent, state(true))).histogram,
        "after a change"
    );
    e.input(|p| p.press(PartId::TabLight));
    let (_, sent) = e.queue().take();
    assert!(!e.hear(News::State(sent, state(true))).histogram);
}

#[test]
fn questions_for_the_histogram_that_piled_up_count_as_one() {
    let (tx, rx) = channel();
    for _ in 0..3 {
        tx.send(()).unwrap();
    }
    assert!(histogram::wait(&rx));
    assert!(rx.try_recv().is_err());
    drop(tx);
    assert!(!histogram::wait(&rx), "the thread ends");
}

#[test]
fn every_part_crosses_with_a_number_of_its_own_and_a_name() {
    let mut e = editing(true);
    for tab in [
        PartId::TabCrop,
        PartId::TabLight,
        PartId::TabColor,
        PartId::TabCurves,
        PartId::TabEffects,
    ] {
        e.input(|p| p.press(tab));
        let view = view::of(&e);
        let mut ids: Vec<_> = view.parts.iter().map(|p| p.id).collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
        assert!(!ids.contains(&PartId::CropFrame.code()));
        for part in &view.parts {
            assert!(
                !part.name.is_empty() && !part.name.contains('_'),
                "{part:?}"
            );
        }
        assert_eq!(view.needs_picture, tab == PartId::TabCrop);
        assert!(!part_of(&view, PartId::Undo).scrolls || view.footer_top.is_none());
    }
}

#[test]
fn the_crop_frame_crosses_in_pixels_and_goes_with_its_tab() {
    let mut e = editing(false);
    assert_eq!(on_picture(&mut e).crop, None, "another tab is open");
    e.input(|p| p.press(PartId::TabCrop));
    let frame = on_picture(&mut e).crop.expect("the frame is there");
    assert_eq!(
        frame.rect,
        LayoutRect {
            x: 100.0,
            y: 50.0,
            width: 800.0,
            height: 600.0
        }
    );
    assert_eq!(frame.thirds.len(), 4);
    assert!(!frame.name.is_empty() && !frame.value.is_empty());
    assert!(!frame.focused && !frame.dragged);

    assert!(e.focus_part(frame.id));
    assert!(e.picture_down(100.0, 50.0).0);
    assert_eq!(e.hold, Some(Hold::Picture));
    let frame = view::of(&e).crop.expect("the frame is there");
    assert!(frame.focused && frame.dragged);
    e.pointer_up(0.0, 0.0);
    assert_eq!(e.hold, None);

    e.input(|p| p.press(PartId::TabLight));
    assert_eq!(view::of(&e).crop, None);
    assert!(!e.focus_part(frame.id));
}

#[test]
fn the_pointer_says_when_the_panel_has_to_be_painted_again() {
    let mut e = editing(false);
    let rect = part_of(&view::of(&e), PartId::TabColor).rect;
    let (x, y) = ((rect.x + 10.0) as f32, (rect.y + 10.0) as f32);
    assert!(e.pointer_move(x, y, true).0, "over the tab");
    assert!(part_of(&view::of(&e), PartId::TabColor).hovered);
    assert!(!e.pointer_move(x + 1.0, y, true).0, "still over it");
    assert!(e.pointer_move(-1.0, -1.0, false).0, "it left");
    assert!(!part_of(&view::of(&e), PartId::TabColor).hovered);

    e.pointer_down(x, y, false);
    assert_eq!(e.hold, Some(Hold::Panel));
    e.pointer_up(x, y);
    assert_eq!(e.panel.tab(), Tab::Color);
}

#[test]
fn a_part_that_cannot_be_used_is_not_there_for_voiceover() {
    let e = editing(false);
    assert_eq!(e.usable_part(PartId::Undo.code()), None, "nothing to undo");
    assert_eq!(
        e.usable_part(PartId::Exposure.code()),
        Some(PartId::Exposure)
    );
    assert_eq!(e.usable_part(PartId::Graph.code()), None, "another tab");
    assert_eq!(e.usable_part(-1), None);
}

#[test]
fn the_curves_cross_only_when_they_are_others() {
    let source = EditPassSource::new();
    let table = Arc::new(vec![0x0102_u16, 0xFFFF]);
    let sent = source.curves(Arc::clone(&table)).expect("the first ones");
    assert_eq!(sent.width, 1024);
    let bytes: Vec<u8> = [0x0102_u16, 0xFFFF]
        .iter()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    assert_eq!(sent.pixels, bytes);
    assert_eq!(source.curves(Arc::clone(&table)), None);
    // The same numbers in another session are another table.
    assert!(source.curves(Arc::new(table.to_vec())).is_some());
}

#[test]
fn the_shader_is_the_one_of_the_layers_context() {
    let text = edit_pass_shader();
    assert!(text.starts_with("#version 150\n"));
    for name in ["uTex", "uCurves", "uTarget", "uFlip"] {
        assert!(text.contains(name), "{name}");
    }
}

#[test]
fn a_failure_says_why_in_the_language_of_the_interface() {
    set_language(Lang::En);
    let failure = EditFailure::new(EditError::NotWritable);
    let message = failure.message();
    assert!(!message.is_empty() && !message.contains('_'), "{message}");
    assert!(!edit_file_changed_text().contains('_'));
    assert!(edit_saved_text("/tmp/a/beach.jpg".into()).contains("beach.jpg"));
}
