use super::*;

#[test]
fn subtitles_lift_by_the_bar_footprint_and_follow_its_fade() {
    assert_eq!(subtitle_inset_px(1.0, 1.0, false), Some(84));
    assert_eq!(subtitle_inset_px(1.0, 2.0, false), Some(168));
    assert_eq!(subtitle_inset_px(0.5, 1.0, false), Some(42));
    assert_eq!(subtitle_inset_px(0.0, 2.0, false), None);
    assert_eq!(
        subtitle_inset_px(0.004, 1.0, false),
        None,
        "less than a pixel is nothing"
    );
}

#[test]
fn many_fade_steps_give_few_subtitle_positions() {
    let steps: std::collections::BTreeSet<i64> = (0..=240)
        .map(|i| {
            lanterna_core::subtitle_pos_for_inset(
                subtitle_inset_px(i as f32 / 240.0, 1.0, false),
                720,
            )
        })
        .collect();
    assert!(steps.len() <= 12, "{steps:?}");
    assert_eq!(lanterna_core::subtitle_pos_for_inset(None, 720), 100);
    assert_eq!(lanterna_core::subtitle_pos_for_inset(Some(84), 720), 91);
}

#[test]
fn settle_overshoots_a_little_and_ends_at_one() {
    assert_eq!(settle(0.0), 0.0);
    assert_eq!(settle(1.0), 1.0);
    assert!(settle(0.95) > 1.0);
    assert!((0..=100).all(|i| settle(i as f32 / 100.0) <= 1.025));
}
