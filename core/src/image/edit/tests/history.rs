use crate::image::edit::{Adjustments, History, MAX_STEPS};

fn with_exposure(v: f32) -> Adjustments {
    Adjustments {
        exposure: v,
        ..Adjustments::default()
    }
}

#[test]
fn a_drag_is_one_step() {
    let mut h = History::new(Adjustments::default());
    h.begin();
    for i in 1..=20 {
        h.set(with_exposure(i as f32 / 10.0));
    }
    h.commit();
    assert_eq!(h.current().exposure, 2.0);
    assert!(h.undo());
    assert_eq!(h.current().exposure, 0.0);
    assert!(!h.undo());
    assert!(h.redo());
    assert_eq!(h.current().exposure, 2.0);
    assert!(!h.redo());
}

#[test]
fn nothing_is_recorded_when_the_value_did_not_change() {
    let mut h = History::new(Adjustments::default());
    h.begin();
    h.set(with_exposure(1.0));
    h.set(Adjustments::default());
    h.commit();
    assert!(!h.can_undo());
    h.change(Adjustments::default());
    assert!(!h.can_undo());
}

#[test]
fn a_new_step_ends_the_redo_line() {
    let mut h = History::new(Adjustments::default());
    h.change(with_exposure(1.0));
    h.change(with_exposure(2.0));
    h.undo();
    assert!(h.can_redo());
    h.change(with_exposure(3.0));
    assert!(!h.can_redo());
    h.undo();
    assert_eq!(h.current().exposure, 1.0);
}

#[test]
fn reset_is_a_step_that_can_be_undone() {
    let mut h = History::new(with_exposure(1.0));
    h.reset();
    assert!(h.current().is_identity());
    h.undo();
    // The initial value is not a step: undo goes back to what reset replaced.
    assert_eq!(h.current().exposure, 1.0);
}

#[test]
fn undo_during_a_drag_drops_the_drag_and_the_history_is_bounded() {
    let mut h = History::new(Adjustments::default());
    h.begin();
    h.set(with_exposure(1.0));
    assert!(h.undo());
    assert_eq!(h.current().exposure, 0.0);
    assert!(!h.can_undo());
    for i in 0..MAX_STEPS + 50 {
        h.change(with_exposure(((i % 200) as f32 + 1.0) / 100.0));
    }
    let mut steps = 0;
    while h.undo() {
        steps += 1;
    }
    assert_eq!(steps, MAX_STEPS);
}

#[test]
fn values_are_clamped_on_the_way_in() {
    let mut h = History::new(with_exposure(50.0));
    assert_eq!(h.current().exposure, 3.0);
    h.change(with_exposure(f32::NAN));
    assert_eq!(h.current().exposure, 0.0);
}
