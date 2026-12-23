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
fn osd_pill_hugs_the_text_within_limits() {
    assert_eq!(osd_width(100.2, 1280.0), 101.0 + 44.0);
    assert_eq!(osd_width(900.0, 1280.0), 760.0);
    assert_eq!(osd_width(900.0, 300.0), 284.0);
}

#[test]
fn settle_overshoots_a_little_and_ends_at_one() {
    assert_eq!(settle(0.0), 0.0);
    assert_eq!(settle(1.0), 1.0);
    assert!(settle(0.95) > 1.0);
    assert!((0..=100).all(|i| settle(i as f32 / 100.0) <= 1.025));
}

#[test]
fn compact_audio_texts_sit_right_of_the_cover_and_above_the_bar() {
    let (w, h) = (440.0, 160.0);
    let g = audio_geometry(w, h, true, true);
    assert!(!g.centered);
    assert_eq!(g.cover.w, g.cover.h);
    assert!(g.title.x >= g.cover.right());
    let details = g.details.unwrap();
    // In content coordinates the details end above the bar's top edge.
    assert!(g.bounds.y + details.bottom() <= h - theme::AUDIO_PAD - theme::AUDIO_BAR_H);
    // Without a second line the title takes its place.
    let single = audio_geometry(w, h, true, false);
    assert!(single.details.is_none());
    assert!(single.title.y > g.title.y);
}

#[test]
fn fullscreen_audio_centres_a_big_cover_above_the_bar() {
    let (w, h) = (1920.0, 1080.0);
    let g = audio_geometry(w, h, false, true);
    assert!(g.centered);
    assert_eq!(g.cover.w, h * theme::AUDIO_COVER_FRACTION);
    assert!((g.bounds.x + g.bounds.w / 2.0 - w / 2.0).abs() < 0.5);
    let bar_top = h - theme::BAR_MARGIN - theme::BAR_H;
    assert!(g.bounds.bottom() <= bar_top);
    // A short window pushes the block up instead of under the bar.
    let short = audio_geometry(800.0, 300.0, false, true);
    assert!(short.bounds.y >= 0.0);
}
