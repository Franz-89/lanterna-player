use super::*;
use crate::draw::widgets::WidgetId;

fn laid_out(skip: bool, next: bool) -> Prompts {
    let mut p = Prompts::default();
    if skip {
        p.skip = Some(SkipPill::new(Some("Skipping in 3 s".into()), "Skip intro"));
    }
    if next {
        p.next = Some(NextCard::new(
            "Next: S01E02".into(),
            "Starting in 10 s".into(),
            0.0,
            "Play now",
            "Cancel",
            true,
        ));
    }
    p.layout((1280.0, 720.0), 1280.0, 100.0);
    p
}

#[test]
fn the_pill_sits_at_the_right_above_the_controls() {
    let p = laid_out(true, false);
    let body = p.skip.as_ref().unwrap().body;
    assert!(body.right() <= 1280.0 - 24.0 + 0.5);
    assert!(body.bottom() <= 720.0 - 100.0);
}

#[test]
fn the_card_stacks_above_the_pill_without_overlap() {
    let p = laid_out(true, true);
    let pill = p.skip.as_ref().unwrap().body;
    let card = p.next.as_ref().unwrap().body;
    assert!(card.bottom() <= pill.y);
}

#[test]
fn a_click_on_a_button_hits_it_and_one_elsewhere_does_not() {
    let p = laid_out(true, true);
    for id in [WidgetId::Skip, WidgetId::NextPlay, WidgetId::NextCancel] {
        let r = p.widget_rect(id).unwrap();
        let (cx, cy) = r.center();
        assert_eq!(p.hit(cx, cy), Some(id));
    }
    assert_eq!(p.hit(5.0, 5.0), None);
    assert!(!p.covers(5.0, 5.0));
}

#[test]
fn the_card_buttons_do_not_overlap() {
    let p = laid_out(false, true);
    let play = p.widget_rect(WidgetId::NextPlay).unwrap();
    let cancel = p.widget_rect(WidgetId::NextCancel).unwrap();
    assert!(play.right() <= cancel.x);
}

#[test]
fn narrow_windows_keep_the_prompts_inside() {
    let mut p = laid_out(true, true);
    p.layout((300.0, 400.0), 300.0, 100.0);
    for b in [p.skip.as_ref().unwrap().body, p.next.as_ref().unwrap().body] {
        assert!(b.x >= 0.0 && b.right() <= 300.0, "{b:?}");
    }
}

#[test]
fn hidden_prompts_take_no_clicks() {
    let p = laid_out(false, false);
    assert!(p.is_empty());
    assert_eq!(p.hit(600.0, 500.0), None);
}
