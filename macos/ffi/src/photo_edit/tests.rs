use super::*;
use crate::bar::LayoutRect;
use crate::strings::{Lang, set_language};
use lc::image::edit::Adjustments;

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
fn every_part_crosses_with_a_number_of_its_own_and_a_name() {
    let mut e = editing(true);
    for tab in [
        PartId::TabCrop,
        PartId::TabLight,
        PartId::TabColor,
        PartId::TabCurves,
        PartId::TabEffects,
    ] {
        let _ = e.input(|p| p.press(tab));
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
    let _ = e.input(|p| p.press(PartId::TabCrop));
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
    assert!(!frame.name.is_empty() && !frame.value.is_empty());
    assert!(!frame.focused && !frame.dragged);

    assert!(e.flow.focus_part(&mut e.panel, frame.id));
    assert!(e.flow.picture_down(&mut e.panel, 100.0, 50.0).0);
    let frame = view::of(&e).crop.expect("the frame is there");
    assert!(frame.focused && frame.dragged);
    let _ = e.flow.pointer_up(&mut e.panel, 0.0, 0.0);
    assert!(!view::of(&e).crop.expect("the frame is there").dragged);

    let _ = e.input(|p| p.press(PartId::TabLight));
    assert_eq!(view::of(&e).crop, None);
}

#[test]
fn the_shapes_of_the_crop_frame_cross_in_points() {
    let mut e = editing(false);
    let _ = e.input(|p| p.press(PartId::TabCrop));
    on_picture(&mut e);
    let frame = e.panel.crop_frame().expect("the frame is there");
    let shape = EditorCropShape::from(frame.shape((600.0, 500.0), 2.0, 1.5));
    let whole = LayoutRect {
        x: 50.0,
        y: 25.0,
        width: 400.0,
        height: 300.0,
    };
    assert_eq!(shape.frame, whole);
    assert_eq!((shape.outside.len(), shape.thirds.len()), (4, 4));
    let widths: Vec<_> = shape.arms.iter().map(|a| a.width).collect();
    assert_eq!(widths, [5.5, 3.0]);
    assert!(shape.arms.iter().all(|a| !a.lines.is_empty()));
}

#[test]
fn what_went_wrong_crosses_as_a_warning_to_read_aloud() {
    let mut e = editing(true);
    let _ = e.input(|p| p.save_finished(state(true), Some(&EditError::NotWritable)));
    let view = view::of(&e);
    let message = part_of(&view, PartId::Message);
    assert_eq!(message.tone, EditorTone::Warning);
    assert!(message.spoken && !message.may_need_tip);
}

#[test]
fn a_failure_says_why_in_the_language_of_the_interface() {
    set_language(Lang::En);
    let failure = EditFailure::new(EditError::NotWritable);
    let message = failure.message();
    assert!(!message.is_empty() && !message.contains('_'), "{message}");
    assert!(!edit_file_changed_text().contains('_'));
    for without_transparency in [false, true] {
        let text = edit_saved_text("/tmp/a/beach.jpg".into(), without_transparency);
        // Without the texts of the app, a message is its own name.
        let id = if without_transparency {
            "edit_saved_without_transparency"
        } else {
            "edit_saved"
        };
        assert!(text == id || text.contains("beach.jpg"), "{text}");
    }
}
