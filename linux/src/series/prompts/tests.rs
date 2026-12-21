use super::*;
use crate::controls::layout::WidgetId;
use crate::controls::model::Bar;
use std::time::Duration;

fn next_prompt() -> Prompt {
    Prompt::next(
        "Next episode",
        "Next: S01E02".into(),
        CountdownClock::new(5_000, Instant::now(), true),
    )
}

fn bar_with(kind: ChapterKind, next: bool, width: f32) -> Bar {
    let mut bar = Bar::new();
    bar.set_width(width);
    bar.set_prompt(
        WidgetId::Skip,
        Some(Prompt::skip(kind, "Skip chapter", None)),
    );
    if next {
        bar.set_prompt(WidgetId::NextPlay, Some(next_prompt()));
    }
    bar
}

fn rect(bar: &Bar, id: WidgetId) -> Option<Rect> {
    bar.widget(id).filter(|w| w.visible).map(|w| w.rect)
}

#[test]
fn prompts_sit_above_the_bar_at_its_left_or_right_end() {
    for (kind, end) in [
        (ChapterKind::Intro, false),
        (ChapterKind::Recap, false),
        (ChapterKind::Credits, true),
        (ChapterKind::Preview, true),
    ] {
        let bar = bar_with(kind, false, 960.0);
        let skip = rect(&bar, WidgetId::Skip).unwrap();
        assert_eq!(skip.bottom(), -GAP_ABOVE_BAR);
        assert_eq!(skip.h, 40.0);
        if end {
            assert_eq!(skip.right(), 960.0);
        } else {
            assert_eq!(skip.x, 0.0);
        }
    }
}

#[test]
fn next_and_start_prompts_share_a_row_at_opposite_edges() {
    let bar = bar_with(ChapterKind::Intro, true, 424.0);
    let skip = rect(&bar, WidgetId::Skip).unwrap();
    let next = rect(&bar, WidgetId::NextPlay).unwrap();
    assert_eq!(next.right(), 424.0);
    assert_eq!(skip.y, next.y);
    assert!(skip.right() < next.x);
    assert_eq!(
        bar.prompt_hit(skip.center().0, skip.center().1),
        Some(WidgetId::Skip)
    );
    assert_eq!(
        bar.prompt_hit(next.center().0, next.center().1),
        Some(WidgetId::NextPlay)
    );
    assert_eq!(bar.prompt_hit(212.0, next.center().1), None);
}

#[test]
fn next_wins_over_credits_or_preview_and_removal_restores_skip() {
    for kind in [ChapterKind::Credits, ChapterKind::Preview] {
        let mut bar = bar_with(kind, true, 424.0);
        assert!(rect(&bar, WidgetId::Skip).is_none());
        assert!(rect(&bar, WidgetId::NextPlay).is_some());
        bar.set_prompt(WidgetId::NextPlay, None);
        assert_eq!(rect(&bar, WidgetId::Skip).unwrap().right(), 424.0);
        assert!(rect(&bar, WidgetId::NextPlay).is_none());
    }
}

#[test]
fn a_narrow_collision_hides_the_start_prompt() {
    let mut bar = bar_with(ChapterKind::Intro, true, 210.0);
    assert!(rect(&bar, WidgetId::Skip).is_none());
    assert_eq!(rect(&bar, WidgetId::NextPlay).unwrap().right(), 210.0);
    bar.set_width(424.0);
    assert!(rect(&bar, WidgetId::Skip).is_some());
}

#[test]
fn a_removed_prompt_forgets_its_pointer_state() {
    let mut bar = bar_with(ChapterKind::Intro, false, 424.0);
    let skip = bar.widget_mut(WidgetId::Skip).unwrap();
    skip.hover_t = 1.0;
    skip.pressed = true;
    skip.focused = true;
    bar.set_prompt(WidgetId::Skip, None);
    let skip = bar.widget(WidgetId::Skip).unwrap();
    assert!(!skip.visible && !skip.pressed && !skip.focused);
    assert_eq!(skip.hover_t, 0.0);
    assert!(bar.focus_order().is_empty() || !bar.focus_order().contains(&WidgetId::Skip));
}

#[test]
fn the_prompts_can_be_reached_by_tab_after_the_bar() {
    let bar = bar_with(ChapterKind::Intro, true, 960.0);
    let order = bar.focus_order();
    // The bar first, then the buttons above it.
    assert_eq!(order.first(), Some(&WidgetId::Previous));
    assert_eq!(
        order[order.len() - 2..],
        [WidgetId::Skip, WidgetId::NextPlay]
    );
}

#[test]
fn the_countdown_fills_the_button_from_left_to_right() {
    assert_eq!(countdown_progress(COUNTDOWN_MS + 1), 0.0);
    assert_eq!(countdown_progress(COUNTDOWN_MS), 0.0);
    assert_eq!(countdown_progress(COUNTDOWN_MS / 2), 0.5);
    assert_eq!(countdown_progress(0), 1.0);
    assert_eq!(next_prompt().help(), Some("Next: S01E02"));
}

#[test]
fn the_clock_advances_with_elapsed_time_and_freezes_when_paused() {
    let start = Instant::now();
    let running = CountdownClock::new(COUNTDOWN_MS, start, true);
    assert_eq!(running.progress_at(start), 0.0);
    assert!((running.progress_at(start + Duration::from_millis(1_250)) - 0.125).abs() < 1e-5);
    assert!((running.progress_at(start + Duration::from_millis(5_000)) - 0.5).abs() < 1e-5);
    assert_eq!(
        running.progress_at(start + Duration::from_millis(15_000)),
        1.0
    );
    assert!(running.animating(start));
    assert!(!running.animating(start + Duration::from_millis(15_000)));
    let paused = CountdownClock::new(4_000, start, false);
    assert!((paused.progress_at(start) - 0.6).abs() < 1e-5);
    assert!((paused.progress_at(start + Duration::from_millis(3_000)) - 0.6).abs() < 1e-5);
    assert!(!paused.animating(start));
}

#[test]
fn a_prompt_with_a_message_is_wide_enough_for_its_second_line() {
    let plain = Prompt::skip(ChapterKind::Intro, "Skip", None);
    let long = Prompt::skip(
        ChapterKind::Intro,
        "Skip",
        Some("Skipping automatically in 3 s".into()),
    );
    assert_eq!(plain.width(960.0), 112.0);
    assert!(long.width(960.0) > plain.width(960.0));
    assert_eq!(long.width(100.0), 100.0);
}
