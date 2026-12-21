use super::*;
use std::time::Duration;

fn prompts(kind: ChapterKind) -> Prompts {
    Prompts {
        skip: Some(PromptButton::skip(kind, "Skip chapter", None)),
        next: Some(PromptButton::next(
            "Next episode",
            "Next: S01E02".into(),
            CountdownClock::new(5_000, Instant::now(), true),
        )),
    }
}

#[test]
fn prompts_align_with_the_bar_and_follow_its_slide() {
    for (kind, end) in [
        (ChapterKind::Intro, false),
        (ChapterKind::Recap, false),
        (ChapterKind::Credits, true),
        (ChapterKind::Preview, true),
    ] {
        let mut p = prompts(kind);
        p.next = None;
        for y in [600.0, 611.0] {
            let bar = Rect::new(145.0, y, 960.0, 60.0);
            p.layout(bar, true);
            let skip = p.widget_rect(WidgetId::Skip).unwrap();
            assert_eq!(skip.bottom(), y - GAP_ABOVE_BAR);
            assert_eq!(skip.h, 40.0);
            if end {
                assert_eq!(skip.right(), bar.right());
            } else {
                assert_eq!(skip.x, bar.x);
            }
        }
    }
}

#[test]
fn next_and_start_prompts_share_a_row_at_opposite_edges() {
    let mut p = prompts(ChapterKind::Intro);
    let bar = Rect::new(28.0, 260.0, 424.0, 60.0);
    p.layout(bar, true);
    let skip = p.widget_rect(WidgetId::Skip).unwrap();
    let next = p.widget_rect(WidgetId::NextPlay).unwrap();
    assert_eq!(next.right(), bar.right());
    assert_eq!(skip.y, next.y);
    assert!(skip.right() < next.x);
    assert_eq!(
        p.hit(skip.center().0, skip.center().1),
        Some(WidgetId::Skip)
    );
    assert_eq!(
        p.hit(next.center().0, next.center().1),
        Some(WidgetId::NextPlay)
    );
    assert_eq!(p.hit(bar.center().0, next.center().1), None);
}

#[test]
fn next_wins_over_credits_or_preview_and_removal_restores_skip() {
    for kind in [ChapterKind::Credits, ChapterKind::Preview] {
        let mut p = prompts(kind);
        let bar = Rect::new(28.0, 260.0, 424.0, 60.0);
        p.layout(bar, true);
        assert!(p.widget(WidgetId::Skip).is_none());
        assert_eq!(p.visible().count(), 1);
        p.next = None;
        p.layout(bar, true);
        assert_eq!(p.widget_rect(WidgetId::Skip).unwrap().right(), bar.right());
    }
}

#[test]
fn narrow_collision_hides_the_start_prompt_and_modal_hides_both() {
    let mut p = prompts(ChapterKind::Intro);
    let bar = Rect::new(8.0, 200.0, 210.0, 60.0);
    p.layout(bar, true);
    assert!(p.widget(WidgetId::Skip).is_none());
    assert_eq!(
        p.widget_rect(WidgetId::NextPlay).unwrap().right(),
        bar.right()
    );
    p.layout(bar, false);
    assert_eq!(p.visible().count(), 0);
    p.layout(Rect { w: 424.0, ..bar }, true);
    assert_eq!(p.visible().count(), 2);
}

#[test]
fn elapsed_countdown_lights_the_button_from_left_to_right() {
    assert_eq!(countdown_progress(COUNTDOWN_MS + 1), 0.0);
    assert_eq!(countdown_progress(COUNTDOWN_MS), 0.0);
    assert_eq!(countdown_progress(COUNTDOWN_MS / 2), 0.5);
    assert_eq!(countdown_progress(0), 1.0);
    let mut p = prompts(ChapterKind::Intro);
    p.layout(Rect::new(0.0, 200.0, 424.0, 60.0), true);
    assert_eq!(p.description(WidgetId::NextPlay), Some("Next: S01E02"));
}

#[test]
fn smooth_countdown_clock_advances_with_elapsed_time_and_freezes_when_paused() {
    let start = Instant::now();
    let running = CountdownClock::new(COUNTDOWN_MS, start, true);
    assert_eq!(running.progress_at(start), 0.0);
    assert!((running.progress_at(start + Duration::from_millis(1_250)) - 0.125).abs() < 1e-5);
    assert!((running.progress_at(start + Duration::from_millis(5_000)) - 0.5).abs() < 1e-5);
    assert_eq!(
        running.progress_at(start + Duration::from_millis(15_000)),
        1.0
    );

    let paused = CountdownClock::new(4_000, start, false);
    assert!((paused.progress_at(start) - 0.6).abs() < 1e-5);
    assert!((paused.progress_at(start + Duration::from_millis(3_000)) - 0.6).abs() < 1e-5);
}
