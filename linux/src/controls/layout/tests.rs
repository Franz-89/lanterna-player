use super::*;

fn rect_of(l: &[(WidgetId, Rect)], id: WidgetId) -> Option<Rect> {
    l.iter().find(|(i, _)| *i == id).map(|(_, r)| *r)
}

#[test]
fn layout_fits_and_does_not_overlap_at_every_width() {
    for width in (theme::BAR_MIN_W as i32..=960).step_by(4) {
        let width = width as f32;
        let l = compute_layout(width, false);
        let mut ordered: Vec<_> = l.iter().collect();
        ordered.sort_by(|a, b| a.1.x.partial_cmp(&b.1.x).unwrap());
        let mut prev_right = 0.0f32;
        for (id, r) in &ordered {
            assert!(r.x >= prev_right - 0.01, "{id:?} overlaps at width {width}");
            assert!(
                r.right() <= width + 0.01,
                "{id:?} exceeds the bar at width {width}"
            );
            prev_right = r.right();
        }
        assert!(rect_of(&l, WidgetId::Seek).unwrap().w >= 20.0);
        for id in [
            WidgetId::PlayPause,
            WidgetId::Subtitles,
            WidgetId::Fullscreen,
        ] {
            assert!(rect_of(&l, id).is_some(), "{id:?} dropped at width {width}");
        }
    }
}

#[test]
fn the_cast_button_sits_left_of_subtitles_without_overlap_or_squeezing_the_seek_bar() {
    for width in (theme::BAR_MIN_W as i32..=960).step_by(4) {
        let width = width as f32;
        let l = compute_layout_with(width, false, true);
        let mut ordered: Vec<_> = l.iter().collect();
        ordered.sort_by(|a, b| a.1.x.partial_cmp(&b.1.x).unwrap());
        let mut prev_right = 0.0f32;
        for (id, r) in &ordered {
            assert!(r.x >= prev_right - 0.01, "{id:?} overlaps at width {width}");
            assert!(
                r.right() <= width + 0.01,
                "{id:?} exceeds the bar at width {width}"
            );
            prev_right = r.right();
        }
        assert!(
            rect_of(&l, WidgetId::Seek).unwrap().w >= 20.0,
            "seek bar too short at width {width}"
        );
        if let Some(cast) = rect_of(&l, WidgetId::Cast) {
            let subtitles = rect_of(&l, WidgetId::Subtitles).unwrap();
            assert!(cast.right() <= subtitles.x);
            assert_eq!(cast.y, subtitles.y);
        }
    }
    assert!(rect_of(&compute_layout_with(900.0, false, true), WidgetId::Cast).is_some());
    assert!(rect_of(&compute_layout_with(900.0, false, false), WidgetId::Cast).is_none());
    assert!(
        rect_of(&compute_layout_with(300.0, false, true), WidgetId::Cast).is_none(),
        "dropped when narrow"
    );
    assert!(rect_of(&compute_layout_with(184.0, true, true), WidgetId::Cast).is_none());
    assert!(rect_of(&compute_audio_layout(500.0), WidgetId::Cast).is_none());
}

#[test]
fn responsive_breakpoints_shed_controls_in_order() {
    let has = |w: f32, id| rect_of(&compute_layout(w, false), id).is_some();
    // Full: everything.
    assert!(has(960.0, WidgetId::Volume) && has(640.0, WidgetId::Volume));
    // Under 640: no volume slider, but mute, skip and times stay.
    assert!(
        !has(639.0, WidgetId::Volume)
            && has(639.0, WidgetId::Mute)
            && has(639.0, WidgetId::Previous)
    );
    assert!(has(432.0, WidgetId::Mute) && has(432.0, WidgetId::Elapsed));
    // Under 432: no previous / next / mute.
    assert!(
        !has(431.0, WidgetId::Previous)
            && !has(431.0, WidgetId::Next)
            && !has(431.0, WidgetId::Mute)
    );
    assert!(has(308.0, WidgetId::Elapsed) && has(308.0, WidgetId::Total));
    // Under 308: no times either.
    assert!(!has(307.0, WidgetId::Elapsed) && !has(307.0, WidgetId::Total));
    assert!(has(176.0, WidgetId::Seek));
}

#[test]
fn width_is_capped_and_margined() {
    assert_eq!(bar_width(2000.0, false), 960.0);
    assert_eq!(bar_width(500.0, false), 468.0);
    assert_eq!(bar_width(10.0, false), 0.0);
    let r = bar_rect(1280.0, 720.0, 0.0, false);
    assert_eq!((r.x, r.y, r.w, r.h), (160.0, 644.0, 960.0, 60.0));
}

#[test]
fn pip_bar_is_compact_with_three_controls() {
    assert_eq!(bar_width(400.0, true), 240.0);
    assert_eq!(bar_width(200.0, true), 184.0);
    let r = bar_rect(400.0, 225.0, 0.0, true);
    assert_eq!((r.x, r.y, r.w, r.h), (80.0, 169.0, 240.0, 48.0));
    let l = compute_layout(240.0, true);
    let ids: Vec<_> = l.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        ids,
        vec![WidgetId::Restore, WidgetId::PlayPause, WidgetId::Close]
    );
    // Restore on the left, play in the middle, close on the right, all inside the bar.
    let x = |id| rect_of(&l, id).unwrap().x;
    assert!(x(WidgetId::Restore) < x(WidgetId::PlayPause));
    assert!(x(WidgetId::PlayPause) < x(WidgetId::Close));
    assert!(l.iter().all(|(_, r)| r.x >= 0.0 && r.right() <= 240.0));
    assert!(l.iter().all(|(_, r)| r.y >= 0.0 && r.bottom() <= 48.0));
    // The subtitles keep above the smaller footprint.
    assert!(
        subtitle_inset_px(1.0, 1.0, true).unwrap() < subtitle_inset_px(1.0, 1.0, false).unwrap()
    );
}

#[test]
fn the_side_panel_takes_room_from_the_bar() {
    assert_eq!(content_width(1280.0, 0.0), 1280.0);
    assert_eq!(content_width(1280.0, 1.0), 1280.0 - 372.0);
    assert_eq!(content_width(100.0, 1.0), 0.0);
    let open = bar_rect(1280.0, 720.0, 1.0, false);
    assert_eq!(
        open.w,
        908.0 - 32.0,
        "the bar fits the room left of the panel"
    );
    assert_eq!(open.x, 16.0);
    assert_eq!(bar_rect(1280.0, 720.0, 0.0, false).w, 960.0);
    // A small window keeps a usable bar even with the panel over most of it.
    assert_eq!(bar_rect(400.0, 300.0, 1.0, false).w, theme::BAR_MIN_W);
}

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
        .map(|i| sub_pos_for_inset(subtitle_inset_px(i as f32 / 240.0, 1.0, false), 720))
        .collect();
    assert!(steps.len() <= 12, "{steps:?}");
    assert_eq!(sub_pos_for_inset(None, 720), 100);
    assert_eq!(sub_pos_for_inset(Some(84), 720), 91);
}

#[test]
fn slider_has_a_taller_hit_target_and_maps_fractions() {
    let seek = Rect::new(100.0, 26.0, 400.0, 4.0);
    assert!(hit_rect(WidgetId::Seek, seek).contains(300.0, 15.0));
    assert!(!hit_rect(WidgetId::Seek, seek).contains(300.0, 50.0));
    assert!(hit_rect(WidgetId::Seek, seek).contains(95.0, 28.0));
    assert_eq!(fraction_at(seek, 100.0), 0.0);
    assert_eq!(fraction_at(seek, 300.0), 0.5);
    assert_eq!(fraction_at(seek, 900.0), 1.0);
    assert_eq!(fraction_at(seek, -5.0), 0.0);
}

#[test]
fn tooltip_stays_inside_the_window() {
    let (bar_y, w) = (600.0, 1000.0);
    let mid = tooltip_geometry(500.0, bar_y, w, 80.0, 16.0 / 9.0, true);
    assert_eq!(mid.body.center().0, 500.0);
    assert!(mid.image.is_some());
    assert!(mid.body.bottom() <= bar_y - theme::TOOLTIP_GAP + 0.01);
    let left = tooltip_geometry(2.0, bar_y, w, 80.0, 16.0 / 9.0, true);
    assert_eq!(left.body.x, 8.0);
    let right = tooltip_geometry(999.0, bar_y, w, 80.0, 16.0 / 9.0, true);
    assert_eq!(right.body.right(), w - 8.0);
    // The picture lies inside the body.
    let img = right.image.unwrap();
    assert!(img.x >= right.body.x && img.right() <= right.body.right());
}

#[test]
fn tooltip_without_picture_or_room() {
    let t = tooltip_geometry(300.0, 400.0, 800.0, 90.0, 16.0 / 9.0, false);
    assert!(t.image.is_none());
    assert_eq!(t.body.h, theme::TOOLTIP_CAPTION_H);
    // A window too short for a picture above the bar: time only.
    let s = tooltip_geometry(300.0, 50.0, 800.0, 90.0, 16.0 / 9.0, true);
    assert!(s.image.is_none());
    assert!(s.body.y >= 0.0);
    // A narrow window never pushes the tooltip off the left edge.
    let n = tooltip_geometry(50.0, 400.0, 200.0, 90.0, 16.0 / 9.0, true);
    assert!(n.body.x >= 8.0);
    // A portrait video keeps its shape inside the maximum height.
    let p = tooltip_geometry(300.0, 600.0, 800.0, 90.0, 9.0 / 16.0, true)
        .image
        .unwrap();
    assert!(p.h <= theme::TOOLTIP_THUMB_MAX_H && (p.w / p.h - 9.0 / 16.0).abs() < 0.01);
}

#[test]
fn chapter_segments() {
    assert_eq!(track_segments(&[]), vec![(0.0, 1.0)]);
    assert_eq!(
        track_segments(&[0.0, 0.5, 0.5, 1.0, 2.0]),
        vec![(0.0, 0.5), (0.5, 1.0)]
    );
    assert_eq!(
        track_segments(&[0.75, 0.25]),
        vec![(0.0, 0.25), (0.25, 0.75), (0.75, 1.0)]
    );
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
fn audio_controls_fit_in_the_bar_at_the_minimum_width() {
    let h = theme::AUDIO_CLIENT_H as f32;
    let width = audio_bar_width(theme::AUDIO_MIN_W as f32, h);
    let layout = compute_audio_layout(width);
    for (i, (id, r)) in layout.iter().enumerate() {
        assert!(
            r.x >= 0.0 && r.right() <= width && r.y >= 0.0 && r.bottom() <= theme::AUDIO_BAR_H,
            "{id:?} leaves the bar: {r:?}"
        );
        for (other, s) in &layout[..i] {
            assert!(
                r.right() <= s.x || s.right() <= r.x || r.bottom() <= s.y || s.bottom() <= r.y,
                "{id:?} overlaps {other:?}"
            );
        }
    }
}

#[test]
fn audio_bar_and_cover_share_the_window_width() {
    let (w, h) = (440.0, 160.0);
    let side = audio_cover_side(h);
    assert_eq!(side, 128.0);
    let bar = audio_bar_rect(w, h);
    assert_eq!(bar.w, 264.0);
    assert_eq!(bar.right(), w - theme::AUDIO_PAD);
    assert_eq!(bar.bottom(), h - theme::AUDIO_PAD);
    // The cover (at the left padding) and the bar never touch.
    assert!(theme::AUDIO_PAD + side + theme::AUDIO_PAD <= bar.x);
    // Wider windows give the extra width to the bar.
    assert!(audio_bar_rect(600.0, h).w > bar.w);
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
    assert!(g.bounds.y + details.bottom() <= audio_bar_rect(w, h).y);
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
    let bar_top = bar_rect(w, h, 0.0, false).y;
    assert!(g.bounds.bottom() <= bar_top);
    // A short window pushes the block up instead of under the bar.
    let short = audio_geometry(800.0, 300.0, false, true);
    assert!(short.bounds.y >= 0.0);
}
