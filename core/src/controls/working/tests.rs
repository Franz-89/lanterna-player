use super::*;

#[test]
fn it_fades_in_and_is_held_before_it_fades_out() {
    let start = Instant::now();
    let mut slot = None;
    assert!(!Working::set(&mut slot, None, start));
    assert!(Working::set(&mut slot, Some("Translating"), start));
    assert!(
        !Working::set(&mut slot, Some("Translating"), start),
        "same text, nothing to redraw"
    );
    let opacity = |slot: &mut Option<Working>, at: Instant| {
        let work = slot.as_mut().unwrap();
        work.frame_at = at;
        work.opacity()
    };
    assert_eq!(opacity(&mut slot, start), 0.0);
    assert_eq!(opacity(&mut slot, start + theme::WORKING_FADE), 1.0);

    // Let go at once: it stays its least time, then fades.
    let gone = start + theme::WORKING_MIN_SHOW;
    assert!(Working::set(&mut slot, None, start + theme::WORKING_FADE));
    assert_eq!(opacity(&mut slot, gone), 1.0);
    assert!(opacity(&mut slot, gone + theme::WORKING_FADE / 2) < 1.0);
    let end = gone + theme::WORKING_FADE;
    assert!(slot.as_ref().is_some_and(|w| w.expired(end)));
    assert!(Working::set(&mut slot, None, end), "the last redraw");
    assert!(slot.is_none());
}
