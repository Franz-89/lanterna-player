//! The pointer over the panel, and what becomes one step to undo.

use super::*;

#[test]
fn a_drag_of_a_slider_is_one_step() {
    let mut b = Bench::new();
    let (x, y) = b.on_track(PartId::Contrast, None);
    let mut out = b.down(x, y);
    for i in 1..=20 {
        out.extend(b.to(x + i as f32 * 3.0, y + 40.0));
    }
    out.extend(b.up(x + 60.0, y + 40.0));
    assert_eq!(out.first(), Some(&EditRequest::BeginGesture));
    assert_eq!(out.last(), Some(&EditRequest::Commit));
    assert!(sets(&out) > 10);
    assert_eq!(b.steps(), 1);
    assert!(b.a().contrast > 0.3);
    b.press(PartId::Undo);
    assert_eq!(*b.a(), Adjustments::default());
}

#[test]
fn taking_the_knob_does_not_move_it_and_leaves_no_step() {
    let mut b = Bench::new();
    let (x, y) = b.on_track(PartId::Shadows, None);
    b.down(x + 6.0, y);
    assert_eq!(b.a().shadows, 0.0);
    b.up(x + 6.0, y);
    assert_eq!(b.steps(), 0);
    let (x, y) = b.on_track(PartId::Shadows, Some(0.9));
    b.down(x, y);
    assert!(
        (b.a().shadows - 0.8).abs() < 0.01,
        "a press on the line jumps"
    );
    b.up(x, y);
    assert_eq!(b.steps(), 1);
}

#[test]
fn the_name_of_a_slider_does_not_take_the_pointer() {
    let mut b = Bench::new();
    let rect = b.part(PartId::Exposure).rect;
    assert_eq!(b.panel.hit(rect.x + 5.0, rect.y + 5.0), None);
    assert!(b.down(rect.x + 5.0, rect.y + 5.0).is_empty());
}

#[test]
fn a_double_click_sets_the_neutral_value_in_one_step() {
    let mut b = Bench::new();
    let out = b.panel.set_value(PartId::Contrast, 60.0);
    b.run(out);
    let (x, y) = b.on_track(PartId::Contrast, Some(0.2));
    b.down(x, y);
    b.up(x, y);
    let out = b.panel.double_click(x, y);
    b.run(out);
    b.up(x, y);
    assert_eq!(b.a().contrast, 0.0);
    assert_eq!(b.steps(), 2, "the value, then the double click");
    b.press(PartId::Undo);
    assert!((b.a().contrast - 0.6).abs() < 1e-6);
}

#[test]
fn a_disabled_part_takes_no_input() {
    let mut b = Bench::new();
    b.ready = false;
    b.run(Vec::new());
    for id in [
        PartId::Undo,
        PartId::Redo,
        PartId::Reset,
        PartId::Overwrite,
        PartId::Enhance,
    ] {
        let part = b.part(id);
        assert!(!part.enabled, "{id:?}");
        let (x, y) = part.rect.center();
        assert_eq!(b.panel.hit(x, y), None);
        assert!(b.down(x, y).is_empty() && b.up(x, y).is_empty(), "{id:?}");
        assert!(b.panel.press(id).is_empty(), "{id:?}");
    }
    b.press(PartId::TabEffects);
    assert!(b.panel.set_value(PartId::EffectAmount, 20.0).is_empty());
    let (x, y) = b.on_track(PartId::EffectAmount, Some(0.2));
    assert!(b.down(x, y).is_empty());
    assert!(b.panel.press(PartId::Mirror).is_empty(), "not on this tab");
}

#[test]
fn a_button_acts_when_it_is_let_go_on_itself() {
    let mut b = Bench::new();
    let (x, y) = b.part(PartId::Enhance).rect.center();
    b.down(x, y);
    assert!(b.part(PartId::Enhance).pressed);
    b.to(x, y + 60.0);
    assert!(!b.part(PartId::Enhance).pressed);
    assert!(b.up(x, y + 60.0).is_empty());
    assert_eq!(b.click(PartId::Enhance), [EditRequest::Enhance]);
}

#[test]
fn the_original_shows_while_the_button_is_held() {
    let mut b = Bench::new();
    let (x, y) = b.part(PartId::Compare).rect.center();
    assert_eq!(b.down(x, y), [EditRequest::Compare(true)]);
    b.to(x, y - 200.0);
    assert!(b.comparing);
    assert_eq!(b.up(x, y - 200.0), [EditRequest::Compare(false)]);
    assert_eq!(b.press(PartId::Compare), [EditRequest::Compare(true)]);
    let out = b.panel.set_value(PartId::Contrast, 10.0);
    assert_eq!(out[0], EditRequest::Compare(false), "a change is seen");
    b.run(out);
}

#[test]
fn a_lost_pointer_ends_the_drag() {
    let mut b = Bench::new();
    let (x, y) = b.on_track(PartId::Contrast, Some(0.8));
    b.down(x, y);
    let out = b.panel.pointer_cancel();
    assert_eq!(out, [EditRequest::Commit]);
    b.run(out);
    assert!(b.to(x - 50.0, y).is_empty());
    assert_eq!(b.steps(), 1);
}

#[test]
fn a_scrolled_part_under_the_footer_takes_nothing() {
    let mut b = Bench::with(SIZE, Ok(()), 420.0);
    let view = b.panel.viewport();
    let hidden = b
        .panel
        .parts()
        .into_iter()
        .find(|p| p.clip == view && p.id.is_interactive() && p.rect.y > view.bottom())
        .unwrap();
    assert_eq!(hidden.visible(), None);
    let (x, y) = b.on_track(hidden.id, None);
    assert_ne!(b.panel.hit(x, y), Some(hidden.id));
    b.panel.wheel(1e9);
    assert_eq!(b.panel.scroll(), b.panel.max_scroll());
    let (x, y) = b.on_track(PartId::Shadows, None);
    assert_eq!(b.panel.hit(x, y), Some(PartId::Shadows));
    b.panel.wheel(-1e9);
    assert_eq!(b.panel.scroll(), 0.0);
}

#[test]
fn the_crop_tool_is_open_on_its_tab_only() {
    let mut b = Bench::new();
    assert_eq!(b.click(PartId::TabCrop), [EditRequest::CropTool(true)]);
    assert!(b.click(PartId::TabCrop).is_empty());
    assert_eq!(b.click(PartId::TabColor), [EditRequest::CropTool(false)]);
    assert!(b.click(PartId::TabCurves).is_empty());
    assert!(b.panel.wants_histogram());
}
