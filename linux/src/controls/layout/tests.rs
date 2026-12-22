use super::*;

fn rect_of(l: &[(WidgetId, Rect)], id: WidgetId) -> Option<Rect> {
    l.iter().find(|(i, _)| *i == id).map(|(_, r)| *r)
}

/// The widgets, left to right, do not overlap and stay within a bar of `width`.
fn assert_row_fits<'a>(width: f32, rects: impl Iterator<Item = &'a (WidgetId, Rect)>) {
    let mut ordered: Vec<_> = rects.collect();
    ordered.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    let mut prev_right = 0.0f32;
    for (id, r) in &ordered {
        assert!(r.x >= prev_right - 0.01, "{id:?} overlaps at width {width}");
        assert!(
            r.right() <= width + 0.01,
            "{id:?} exceeds the bar at width {width}"
        );
        prev_right = r.right();
    }
}

fn params(width: f32, cast: bool, expand: f32) -> LayoutParams {
    LayoutParams {
        width,
        pip_allowed: true,
        cast,
        volume_expand_t: expand,
        ..LayoutParams::default()
    }
}

#[test]
fn single_row_layout_places_controls_left_to_right_with_seek_in_the_middle_and_never_overlaps() {
    let full = compute_layout_params(&params(theme::BAR_MAX_W, true, 1.0));
    let mut ordered = full.clone();
    ordered.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    let ids: Vec<_> = ordered.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        ids,
        vec![
            WidgetId::Previous,
            WidgetId::PlayPause,
            WidgetId::Next,
            WidgetId::Mute,
            WidgetId::Volume,
            WidgetId::Elapsed,
            WidgetId::Seek,
            WidgetId::Total,
            WidgetId::Subtitles,
            WidgetId::Settings,
            WidgetId::Pip,
            WidgetId::Cast,
            WidgetId::Fullscreen,
        ]
    );

    let prev = rect_of(&full, WidgetId::Previous).unwrap();
    let play = rect_of(&full, WidgetId::PlayPause).unwrap();
    let next = rect_of(&full, WidgetId::Next).unwrap();
    assert_eq!((prev.w, prev.h), (36.0, 36.0));
    assert_eq!((play.w, play.h), (40.0, 40.0));
    assert_eq!((next.w, next.h), (36.0, 36.0));
    assert!((play.x - prev.right() - theme::BAR_BUTTON_GAP).abs() < 0.01);
    assert!((next.x - play.right() - theme::BAR_BUTTON_GAP).abs() < 0.01);

    for width in [960.0f32, 800.0, 640.0, 560.0, theme::BAR_FULL_MIN_W] {
        for expand in [0.0f32, 1.0] {
            let l = compute_layout_params(&params(width, true, expand));
            let seek = rect_of(&l, WidgetId::Seek).unwrap();
            assert!(
                seek.w >= theme::SEEK_MIN_W - 0.01,
                "seek shrunk to {} at width {width}",
                seek.w
            );
            for (id, r) in &l {
                assert!(
                    r.y >= 0.0 && r.bottom() <= theme::BAR_H + 0.01,
                    "{id:?} exceeds the single row at width {width}"
                );
            }
            assert_row_fits(width, l.iter());
        }
    }
}

#[test]
fn narrow_bar_hides_in_exact_order_and_keeps_core_controls() {
    let full = compute_layout_params(&params(960.0, true, 0.0));
    for id in [
        WidgetId::Pip,
        WidgetId::Cast,
        WidgetId::Total,
        WidgetId::Previous,
        WidgetId::Next,
        WidgetId::Elapsed,
    ] {
        assert!(rect_of(&full, id).is_some(), "{id:?} should fit at 960");
    }
    // Walking down: Pip, Cast, Total, Previous and Next together, then Elapsed. Play, mute, seek,
    // subtitles, settings and full screen stay.
    let mut dropped_order: Vec<WidgetId> = Vec::new();
    let watched = [
        WidgetId::Pip,
        WidgetId::Cast,
        WidgetId::Total,
        WidgetId::Previous,
        WidgetId::Elapsed,
    ];
    for w in (theme::BAR_FULL_MIN_W as i32..=960).rev() {
        let width = w as f32;
        for expand in [0.0f32, 1.0] {
            let l = compute_layout_params(&params(width, true, expand));
            assert_row_fits(width, l.iter());
            assert_eq!(
                rect_of(&l, WidgetId::Previous).is_some(),
                rect_of(&l, WidgetId::Next).is_some(),
                "Previous and Next hide together at width {width}"
            );
            assert!(rect_of(&l, WidgetId::Seek).unwrap().w >= theme::SEEK_MIN_W - 0.01);
            for must_stay in [
                WidgetId::PlayPause,
                WidgetId::Mute,
                WidgetId::Seek,
                WidgetId::Subtitles,
                WidgetId::Settings,
                WidgetId::Fullscreen,
            ] {
                assert!(
                    rect_of(&l, must_stay).is_some(),
                    "{must_stay:?} dropped at width {width}"
                );
            }
            if expand == 0.0 {
                for &id in &watched {
                    if rect_of(&l, id).is_none() && !dropped_order.contains(&id) {
                        dropped_order.push(id);
                    }
                }
            }
        }
    }
    assert_eq!(dropped_order, watched);
}

#[test]
fn audio_controls_fit_at_minimum_and_wide_widths_without_video_buttons() {
    let h = theme::AUDIO_CLIENT_H as f32;
    let min_bar_w = audio_bar_width(theme::AUDIO_WINDOW_MIN_W as f32, h);
    let default_bar_w = audio_bar_width(theme::AUDIO_WINDOW_DEFAULT_W as f32, h);
    for width in [min_bar_w, default_bar_w, 460.0] {
        let layout = compute_layout_params(&LayoutParams {
            width,
            mode: BarMode::Compact,
            pip_allowed: false,
            cast: true,
            volume_expand_t: 1.0,
            ..LayoutParams::default()
        });
        assert_eq!(rect_of(&layout, WidgetId::Volume).unwrap().w, 48.0);
        for omitted in [
            WidgetId::Subtitles,
            WidgetId::Settings,
            WidgetId::Pip,
            WidgetId::Fullscreen,
        ] {
            assert!(rect_of(&layout, omitted).is_none(), "{omitted:?} in audio");
        }
        assert!(rect_of(&layout, WidgetId::Seek).unwrap().w >= theme::SEEK_MIN_W - 0.01);
        assert!(rect_of(&layout, WidgetId::PlayPause).is_some());
        assert!(rect_of(&layout, WidgetId::Mute).is_some());
        assert_row_fits(width, layout.iter());
        for (_, r) in &layout {
            assert!(r.y >= 0.0 && r.bottom() <= theme::AUDIO_BAR_H + 0.01);
        }
    }
    // The default audio window shows the whole row, left to right.
    let mut wide = compute_layout_params(&LayoutParams {
        width: default_bar_w,
        mode: BarMode::Compact,
        pip_allowed: false,
        cast: true,
        volume_expand_t: 1.0,
        ..LayoutParams::default()
    });
    wide.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    let ids: Vec<_> = wide.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        ids,
        vec![
            WidgetId::Previous,
            WidgetId::PlayPause,
            WidgetId::Next,
            WidgetId::Mute,
            WidgetId::Volume,
            WidgetId::Elapsed,
            WidgetId::Seek,
            WidgetId::Total,
            WidgetId::Cast,
        ]
    );
}

#[test]
fn the_cast_button_shows_only_with_a_tv_and_never_squeezes_the_seek_bar() {
    for width in (theme::BAR_FULL_MIN_W as i32..=960).step_by(4) {
        let width = width as f32;
        let l = compute_layout_params(&params(width, true, 0.0));
        assert_row_fits(width, l.iter());
        assert!(rect_of(&l, WidgetId::Seek).unwrap().w >= theme::SEEK_MIN_W - 0.01);
        if let Some(cast) = rect_of(&l, WidgetId::Cast) {
            let fullscreen = rect_of(&l, WidgetId::Fullscreen).unwrap();
            assert!(cast.right() <= fullscreen.x);
            assert_eq!(cast.y, fullscreen.y);
        }
    }
    assert!(
        rect_of(
            &compute_layout_with(900.0, BarMode::Timeline, true),
            WidgetId::Cast
        )
        .is_some()
    );
    assert!(
        rect_of(
            &compute_layout_with(900.0, BarMode::Timeline, false),
            WidgetId::Cast
        )
        .is_none()
    );
    assert!(
        rect_of(
            &compute_layout_with(theme::BAR_FULL_MIN_W, BarMode::Timeline, true),
            WidgetId::Cast
        )
        .is_none(),
        "dropped when narrow"
    );
    assert!(
        rect_of(
            &compute_layout_with(184.0, BarMode::Pip, true),
            WidgetId::Cast
        )
        .is_none()
    );
}

#[test]
fn previous_and_next_stay_in_the_bar_whatever_the_playlist() {
    for width in [960.0, 800.0, 700.0] {
        let l = compute_layout(width, BarMode::Timeline);
        assert!(rect_of(&l, WidgetId::Previous).is_some(), "{width}");
        assert!(rect_of(&l, WidgetId::Next).is_some(), "{width}");
    }
}

#[test]
fn the_open_volume_slider_never_moves_or_drops_a_control() {
    for width in [960.0f32, 700.0, 560.0, 480.0, theme::BAR_FULL_MIN_W] {
        let closed = compute_layout_params(&params(width, true, 0.0));
        let open = compute_layout_params(&params(width, true, 1.0));
        for (id, r) in &closed {
            let after = rect_of(&open, *id).unwrap_or_else(|| panic!("{id:?} dropped at {width}"));
            // Only what sits right of the speaker may move, and only to the right of the slider.
            if matches!(id, WidgetId::Elapsed | WidgetId::Seek | WidgetId::Total) {
                continue;
            }
            assert_eq!(*r, after, "{id:?} moved at width {width}");
        }
        // The slider has its full width as soon as the speaker is hovered.
        assert_eq!(
            rect_of(&open, WidgetId::Volume).unwrap().w,
            theme::BAR_VOLUME_W
        );
        assert!(rect_of(&closed, WidgetId::Volume).is_none());
    }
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
    let l = compute_layout(240.0, BarMode::Pip);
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
    assert_eq!(bar_rect(400.0, 300.0, 1.0, false).w, 368.0);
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
    let geom = |x, chapter| tooltip_geometry(x, bar_y, w, 80.0, chapter, 16.0 / 9.0, true);
    let mid = geom(500.0, None);
    assert_eq!(mid.body.center().0, 500.0);
    assert!(mid.image.is_some());
    assert!(mid.body.bottom() <= bar_y - theme::TOOLTIP_GAP + 0.01);
    assert_eq!(geom(2.0, None).body.x, 8.0);
    let right = geom(999.0, Some(120.0));
    assert_eq!(right.body.right(), w - 8.0);
    // The picture lies inside the body.
    let img = right.image.unwrap();
    assert!(img.x >= right.body.x && img.right() <= right.body.right());
}

#[test]
fn tooltip_without_picture_or_room() {
    let t = tooltip_geometry(300.0, 400.0, 800.0, 90.0, None, 16.0 / 9.0, false);
    assert!(t.image.is_none() && t.chapter.is_none());
    assert_eq!(t.body.h, theme::TOOLTIP_CAPTION_H);
    // A window too short for a picture above the bar: no picture, still inside the window.
    let s = tooltip_geometry(300.0, 50.0, 800.0, 90.0, None, 16.0 / 9.0, true);
    assert!(s.image.is_none());
    assert!(s.body.y >= 0.0);
    // A narrow window never pushes the tooltip off the left edge.
    let n = tooltip_geometry(50.0, 400.0, 200.0, 90.0, None, 16.0 / 9.0, true);
    assert!(n.body.x >= 8.0);
    // A portrait video keeps its shape inside the maximum height.
    let p = tooltip_geometry(300.0, 600.0, 800.0, 90.0, None, 9.0 / 16.0, true)
        .image
        .unwrap();
    assert!(p.h <= theme::TOOLTIP_THUMB_MAX_H && (p.w / p.h - 9.0 / 16.0).abs() < 0.01);
}

#[test]
fn the_chapter_name_sits_between_the_picture_and_the_time() {
    let with = tooltip_geometry(500.0, 600.0, 1000.0, 40.0, Some(100.0), 16.0 / 9.0, true);
    let picture = with.image.unwrap();
    let chapter = with.chapter.unwrap();
    // One line with the picture's width, then the time under it.
    assert_eq!(chapter.w, picture.w);
    assert!(chapter.y >= picture.bottom());
    assert!(with.time.y >= chapter.bottom() - 0.01 || with.time.y > chapter.y);
    assert!(with.time.bottom() <= with.body.bottom() + 0.01);
    let plain = tooltip_geometry(500.0, 600.0, 1000.0, 40.0, None, 16.0 / 9.0, true);
    assert!(with.body.h > plain.body.h);

    // Without a picture: a small tooltip, chapter above time, wider for a long name.
    let small = tooltip_geometry(500.0, 600.0, 1000.0, 40.0, Some(400.0), 16.0 / 9.0, false);
    assert_eq!(small.body.h, 50.0);
    assert!(small.chapter.unwrap().bottom() <= small.time.y + 0.01);
    assert!(small.body.w <= theme::TOOLTIP_CAPTION_MAX_W);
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
fn audio_bar_and_cover_share_the_window_width() {
    let (w, h) = (440.0, 160.0);
    let side = audio_cover_side(h);
    assert_eq!(side, 128.0);
    let bar = audio_bar_rect(w, h);
    assert_eq!(bar.w, w - 3.0 * theme::AUDIO_PAD - side);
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

fn image_params(width: f32, play_pause: bool, timeline: bool) -> LayoutParams {
    LayoutParams {
        width,
        mode: BarMode::Picture,
        play_pause,
        timeline,
        ..LayoutParams::default()
    }
}

fn has(l: &[(WidgetId, Rect)], id: WidgetId) -> bool {
    rect_of(l, id).is_some()
}

#[test]
fn a_still_picture_bar_is_as_wide_as_its_controls_and_holds_no_time_or_play_button() {
    let (bar_w, l) = compute_layout_with_width(&image_params(theme::BAR_MAX_W, false, false));
    assert!(bar_w < theme::BAR_MAX_W);
    for id in [
        WidgetId::Previous,
        WidgetId::Next,
        WidgetId::Zoom,
        WidgetId::Rotate,
        WidgetId::Slideshow,
        WidgetId::Info,
        WidgetId::Settings,
        WidgetId::Fullscreen,
    ] {
        assert!(has(&l, id), "{id:?}");
    }
    for id in [
        WidgetId::PlayPause,
        WidgetId::Elapsed,
        WidgetId::Seek,
        WidgetId::Total,
    ] {
        assert!(!has(&l, id), "{id:?}");
    }
    assert_row_fits(bar_w, l.iter());
    // The content is padded the same on both sides.
    let first = l.iter().map(|(_, r)| r.x).fold(f32::MAX, f32::min);
    let last = l.iter().map(|(_, r)| r.right()).fold(0.0, f32::max);
    assert!((first - (bar_w - last)).abs() < 0.01);
}

#[test]
fn an_animation_bar_fills_the_width_with_the_timeline_and_the_play_button() {
    let (bar_w, l) = compute_layout_with_width(&image_params(theme::BAR_MAX_W, true, true));
    assert_eq!(bar_w, theme::BAR_MAX_W);
    for id in [
        WidgetId::PlayPause,
        WidgetId::Elapsed,
        WidgetId::Seek,
        WidgetId::Total,
    ] {
        assert!(has(&l, id), "{id:?}");
    }
    assert_row_fits(bar_w, l.iter());
    let seek = rect_of(&l, WidgetId::Seek).unwrap();
    assert!(seek.w >= theme::SEEK_MIN_W);
}

#[test]
fn a_narrow_picture_bar_drops_total_elapsed_information_rotate_zoom_then_previous_and_next() {
    let mut order: Vec<Vec<WidgetId>> = Vec::new();
    let mut last: Option<Vec<WidgetId>> = None;
    let optional = [
        WidgetId::Total,
        WidgetId::Elapsed,
        WidgetId::Info,
        WidgetId::Rotate,
        WidgetId::Zoom,
        WidgetId::Previous,
    ];
    let mut width = theme::BAR_MAX_W;
    while width >= 340.0 {
        let (bar_w, l) = compute_layout_with_width(&image_params(width, true, true));
        assert_row_fits(bar_w, l.iter());
        let kept: Vec<WidgetId> = optional.iter().copied().filter(|id| has(&l, *id)).collect();
        // Next goes with Previous.
        assert_eq!(has(&l, WidgetId::Previous), has(&l, WidgetId::Next));
        if last.as_ref() != Some(&kept) {
            order.push(kept.clone());
            last = Some(kept);
        }
        width -= 1.0;
    }
    // Each step removes the next control of the order and never brings one back.
    assert_eq!(order[0], optional);
    for (i, step) in order.iter().enumerate().skip(1) {
        assert_eq!(step.as_slice(), &optional[i..], "step {i}");
    }
    assert!(order.len() >= 2, "{order:?}");
}

#[test]
fn the_picture_bar_keeps_settings_slideshow_and_full_screen_at_any_width() {
    for width in [360.0, 420.0, 480.0, 640.0] {
        for (play, timeline) in [(false, false), (true, true)] {
            let (bar_w, l) = compute_layout_with_width(&image_params(width, play, timeline));
            assert_row_fits(bar_w, l.iter());
            for id in [
                WidgetId::Slideshow,
                WidgetId::Settings,
                WidgetId::Fullscreen,
            ] {
                assert!(has(&l, id), "{id:?} at {width}");
            }
        }
    }
}

#[test]
fn the_information_button_sits_between_slideshow_and_settings() {
    for (play, timeline) in [(false, false), (true, true)] {
        let (_, l) = compute_layout_with_width(&image_params(theme::BAR_MAX_W, play, timeline));
        let x = |id| rect_of(&l, id).unwrap().x;
        assert!(x(WidgetId::Slideshow) < x(WidgetId::Info), "{timeline}");
        assert!(x(WidgetId::Info) < x(WidgetId::Settings), "{timeline}");
    }
    // Only the picture bar has it.
    let (_, full) = compute_layout_with_width(&params(960.0, false, 0.0));
    assert!(!has(&full, WidgetId::Info));
}

#[test]
fn the_motion_button_sits_between_rotate_and_slideshow_and_widens_a_still_picture_bar() {
    let still = image_params(theme::BAR_MAX_W, false, false);
    let (without_w, without) = compute_layout_with_width(&still);
    assert!(!has(&without, WidgetId::Motion));
    let (with_w, with) = compute_layout_with_width(&LayoutParams {
        motion: true,
        ..still
    });
    let x = |id| rect_of(&with, id).unwrap().x;
    assert!(x(WidgetId::Rotate) < x(WidgetId::Motion));
    assert!(x(WidgetId::Motion) < x(WidgetId::Slideshow));
    assert_row_fits(with_w, with.iter());
    // The bar is as wide as its controls: one button and its gap more.
    assert!((with_w - without_w - (theme::BUTTON_SIZE + theme::BAR_BUTTON_GAP)).abs() < 0.01);
    // Only the picture bar has it, whatever the flag says.
    let (_, full) = compute_layout_with_width(&LayoutParams {
        motion: true,
        ..params(960.0, false, 0.0)
    });
    assert!(!has(&full, WidgetId::Motion));
}

#[test]
fn a_narrow_picture_bar_drops_the_motion_button_after_information_and_before_rotate() {
    let optional = [
        WidgetId::Total,
        WidgetId::Elapsed,
        WidgetId::Info,
        WidgetId::Motion,
        WidgetId::Rotate,
        WidgetId::Zoom,
        WidgetId::Previous,
    ];
    let mut order: Vec<Vec<WidgetId>> = Vec::new();
    let mut width = theme::BAR_MAX_W;
    while width >= 340.0 {
        let (bar_w, l) = compute_layout_with_width(&LayoutParams {
            motion: true,
            ..image_params(width, true, true)
        });
        assert_row_fits(bar_w, l.iter());
        assert!(has(&l, WidgetId::Slideshow), "slideshow at {width}");
        let kept: Vec<WidgetId> = optional.iter().copied().filter(|id| has(&l, *id)).collect();
        if order.last() != Some(&kept) {
            order.push(kept);
        }
        width -= 1.0;
    }
    // Each step removes the next control of the order and never brings one back.
    assert_eq!(order[0], optional);
    for (i, step) in order.iter().enumerate().skip(1) {
        assert_eq!(step.as_slice(), &optional[i..], "step {i}");
    }
    assert!(order.len() > 5, "{order:?}");
}

#[test]
fn the_bar_mode_follows_the_bar_of_the_profile() {
    use lanterna_core::{MediaKind, MediaProfile};
    let mode_of = |kind| BarMode::of(MediaProfile::for_kind(kind).bar);
    assert_eq!(mode_of(MediaKind::Video), BarMode::Timeline);
    assert_eq!(mode_of(MediaKind::Audio), BarMode::Compact);
    assert_eq!(mode_of(MediaKind::Image), BarMode::Picture);
    assert_eq!(mode_of(MediaKind::Model), BarMode::Model);
}

fn model_params(width: f32) -> LayoutParams {
    LayoutParams {
        width,
        mode: BarMode::Model,
        ..LayoutParams::default()
    }
}

#[test]
fn the_model_bar_is_as_wide_as_its_controls_and_has_no_time_or_play_button() {
    let (bar_w, l) = compute_layout_with_width(&model_params(theme::BAR_MAX_W));
    assert!(bar_w < theme::BAR_MAX_W);
    let mut ordered = l.clone();
    ordered.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    let ids: Vec<_> = ordered.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        ids,
        vec![
            WidgetId::Previous,
            WidgetId::Next,
            WidgetId::ResetView,
            WidgetId::Turntable,
            WidgetId::Wireframe,
            WidgetId::Info,
            WidgetId::Fullscreen,
        ]
    );
    for id in [
        WidgetId::PlayPause,
        WidgetId::Elapsed,
        WidgetId::Seek,
        WidgetId::Total,
        WidgetId::Settings,
        WidgetId::Zoom,
    ] {
        assert!(!has(&l, id), "{id:?}");
    }
    assert_row_fits(bar_w, l.iter());
    // The content is padded the same on both sides.
    let first = l.iter().map(|(_, r)| r.x).fold(f32::MAX, f32::min);
    let last = l.iter().map(|(_, r)| r.right()).fold(0.0, f32::max);
    assert!((first - (bar_w - last)).abs() < 0.01);
}

#[test]
fn a_narrow_model_bar_drops_information_wireframe_turntable_reset_view_then_previous_and_next() {
    let optional = [
        WidgetId::Info,
        WidgetId::Wireframe,
        WidgetId::Turntable,
        WidgetId::ResetView,
        WidgetId::Previous,
    ];
    let mut order: Vec<Vec<WidgetId>> = Vec::new();
    let mut width = theme::BAR_MAX_W;
    while width >= 2.0 * theme::BAR_PAD + theme::BUTTON_SIZE {
        let (bar_w, l) = compute_layout_with_width(&model_params(width));
        assert_row_fits(bar_w, l.iter());
        // Full screen stays, and Next goes with Previous.
        assert!(has(&l, WidgetId::Fullscreen), "{width}");
        assert_eq!(has(&l, WidgetId::Previous), has(&l, WidgetId::Next));
        let kept: Vec<WidgetId> = optional.iter().copied().filter(|id| has(&l, *id)).collect();
        if order.last() != Some(&kept) {
            order.push(kept);
        }
        width -= 1.0;
    }
    // Each step removes the next control of the order and never brings one back.
    assert_eq!(order.len(), optional.len() + 1, "{order:?}");
    assert_eq!(order[0], optional);
    for (i, step) in order.iter().enumerate().skip(1) {
        assert_eq!(step.as_slice(), &optional[i..], "step {i}");
    }
}

#[test]
fn the_model_bar_keeps_its_height_and_centres_in_the_row() {
    let (_, l) = compute_layout_with_width(&model_params(theme::BAR_MAX_W));
    let cy = BarMode::Model.height() / 2.0;
    for (id, r) in &l {
        assert!((r.y + r.h / 2.0 - cy).abs() < 0.01, "{id:?}");
        assert_eq!(
            (r.w, r.h),
            (theme::BUTTON_SIZE, theme::BUTTON_SIZE),
            "{id:?}"
        );
    }
}
