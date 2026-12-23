use super::*;

const BAR: Rect = Rect::new(100.0, 600.0, 768.0, 60.0);

fn text(label: &str, at_end: bool) -> PromptText<'_> {
    PromptText {
        label,
        message: None,
        at_end,
    }
}

#[test]
fn they_sit_above_the_two_ends_of_the_bar() {
    let (skip, next) = place_prompts(
        Some(text("Skip intro", false)),
        Some(text("Next episode", true)),
        BAR,
        BAR.y,
    );
    let (skip, next) = (skip.unwrap(), next.unwrap());
    assert_eq!(skip.rect, Rect::new(100.0, 546.0, 112.0, 40.0));
    assert_eq!(next.rect.right(), BAR.right());
    assert!((next.rect.w - (12.0 * 13.0 * 0.6 + 32.0)).abs() < 1e-3);
    assert!(skip.shown && next.shown);
    // A second line may be the longer one, and a wide character counts more.
    let wide = PromptText {
        message: Some("スキップするまであと十秒"),
        ..text("OK", false)
    };
    let (wide, _) = place_prompts(Some(wide), None, BAR, BAR.y);
    assert_eq!(wide.unwrap().rect.w, 12.0 * 12.0 + 32.0);
}

#[test]
fn the_next_episode_wins_over_the_other_button() {
    let shown = |skip_at_end, bar_w| {
        let bar = Rect { w: bar_w, ..BAR };
        let (skip, next) = place_prompts(
            Some(text("Skip", skip_at_end)),
            Some(text("Next", true)),
            bar,
            bar.y,
        );
        (skip.unwrap().shown, next.unwrap().shown)
    };
    assert_eq!(shown(false, 234.0), (true, true));
    assert_eq!(shown(false, 233.0), (false, true));
    assert_eq!(shown(true, 768.0), (false, true));
    assert!(
        place_prompts(Some(text("Skip", true)), None, BAR, BAR.y)
            .0
            .unwrap()
            .shown
    );
}

#[test]
fn a_button_without_room_is_not_shown() {
    let shown = |bar_w, room| {
        let bar = Rect { w: bar_w, ..BAR };
        place_prompts(Some(text("Skip", false)), None, bar, room)
            .0
            .unwrap()
            .shown
    };
    assert!(shown(300.0, 54.0) && !shown(300.0, 53.0));
    assert!(shown(33.0, 600.0) && !shown(32.0, 600.0));
}
