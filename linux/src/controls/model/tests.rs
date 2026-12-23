use super::*;
use crate::controls::layout;
use lanterna_core::MediaKind;

#[test]
fn the_cast_button_shows_only_with_a_tv_and_lights_up_while_casting() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    assert!(!bar.widget(WidgetId::Cast).unwrap().visible, "no TV known");
    let mut v = BarView {
        has_media: true,
        duration: 60.0,
        cast_available: true,
        ..BarView::default()
    };
    assert!(bar.apply_view(&v));
    assert!(bar.widget(WidgetId::Cast).unwrap().visible);
    assert!(!bar.widget(WidgetId::Cast).unwrap().active);
    assert!(bar.focus_order().contains(&WidgetId::Cast));
    v.casting = true;
    assert!(bar.apply_view(&v));
    assert!(bar.widget(WidgetId::Cast).unwrap().active);
    bar.set_width(840.0);
    assert!(
        bar.widget(WidgetId::Cast).unwrap().visible,
        "a resize keeps it"
    );
    v.cast_available = false;
    v.casting = false;
    assert!(bar.apply_view(&v));
    assert!(!bar.widget(WidgetId::Cast).unwrap().visible);
    assert!(!bar.focus_order().contains(&WidgetId::Cast));
}

#[test]
fn volume_slider_collapses_until_expanded_and_a11y_keeps_it() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    bar.apply_view(&BarView {
        has_media: true,
        duration: 60.0,
        ..BarView::default()
    });
    assert!(!bar.widget(WidgetId::Volume).unwrap().visible);
    // Screen readers still reach it, right after the speaker.
    let order: Vec<_> = bar.a11y_widgets().iter().map(|w| w.id).collect();
    let mute = order.iter().position(|id| *id == WidgetId::Mute).unwrap();
    assert_eq!(order[mute + 1], WidgetId::Volume);
    let elapsed_x_collapsed = bar.widget(WidgetId::Elapsed).unwrap().rect.x;
    assert!(bar.set_volume_expand(1.0));
    assert!(bar.widget(WidgetId::Volume).unwrap().visible);
    assert!(bar.widget(WidgetId::Elapsed).unwrap().rect.x > elapsed_x_collapsed);

    // A tiny change never drops the exact closed or open end.
    assert!(bar.set_volume_expand(5e-5));
    assert!(bar.set_volume_expand(0.0));
    assert_eq!(bar.volume_expand_t(), 0.0);
    assert!(!bar.widget(WidgetId::Volume).unwrap().visible);
    assert!(bar.set_volume_expand(1.0 - 5e-5));
    assert!(bar.set_volume_expand(1.0));
    assert_eq!(bar.volume_expand_t(), 1.0);
}

#[test]
fn the_volume_zone_is_the_speaker_the_slider_and_the_gap_between_while_open() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    let mute = bar.widget(WidgetId::Mute).unwrap().rect;
    let (mx, my) = mute.center();
    assert!(bar.is_in_volume_zone(mx, my));
    // Closed: right of the speaker is not the zone.
    assert!(!bar.is_in_volume_zone(mute.right() + 3.0, my));
    bar.set_volume_expand(1.0);
    let volume = bar.widget(WidgetId::Volume).unwrap().rect;
    assert!(bar.is_in_volume_zone(mute.right() + 2.0, my));
    assert!(bar.is_in_volume_zone(volume.center().0, volume.center().1));
    assert!(!bar.is_in_volume_zone(volume.right() + 30.0, my));
}

#[test]
fn previous_and_next_are_always_shown_and_reflect_enablement() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    let mut v = BarView {
        has_media: true,
        duration: 120.0,
        ..BarView::default()
    };
    bar.apply_view(&v);
    let prev = bar.widget(WidgetId::Previous).unwrap();
    let next = bar.widget(WidgetId::Next).unwrap();
    assert!(prev.visible && !prev.enabled);
    assert!(next.visible && !next.enabled);
    assert_eq!(
        prev.kind,
        Kind::Icon {
            icon: Icon::SkipPrevious,
            size: theme::PANEL_ICON_SIZE
        }
    );
    assert!(matches!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::Icon { size, .. } if size == theme::BAR_ICON_SIZE
    ));
    v.has_previous = true;
    v.has_next = true;
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Previous).unwrap().enabled);
    assert!(bar.widget(WidgetId::Next).unwrap().enabled);
}

#[test]
fn subtitles_button_reflects_track_presence_and_active_state() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    let mut v = BarView {
        has_media: true,
        duration: 60.0,
        ..BarView::default()
    };
    bar.apply_view(&v);
    let cc = bar.widget(WidgetId::Subtitles).unwrap();
    assert!(!cc.enabled && !cc.active);
    assert!(matches!(
        cc.kind,
        Kind::Icon {
            icon: Icon::ClosedCaptionDisabled,
            ..
        }
    ));
    v.has_subtitles = true;
    v.subtitles_on = true;
    bar.apply_view(&v);
    let cc = bar.widget(WidgetId::Subtitles).unwrap();
    assert!(cc.enabled && cc.active);
    assert!(matches!(
        cc.kind,
        Kind::Icon {
            icon: Icon::ClosedCaption,
            ..
        }
    ));
}

#[test]
fn the_gear_and_the_pip_button_follow_the_view() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    let mut v = BarView {
        has_media: true,
        duration: 60.0,
        gear_open: true,
        ..BarView::default()
    };
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Settings).unwrap().active);
    assert!(bar.widget(WidgetId::Pip).unwrap().enabled);
    // An audio file has no Picture-in-Picture.
    v.profile = MediaProfile::for_kind(MediaKind::Audio);
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Pip).unwrap().visible);
}

#[test]
fn focus_order_follows_visual_reading_order() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    bar.apply_view(&BarView {
        has_media: true,
        duration: 120.0,
        has_previous: true,
        has_next: true,
        has_subtitles: true,
        cast_available: true,
        ..BarView::default()
    });
    assert_eq!(
        bar.focus_order(),
        vec![
            WidgetId::Previous,
            WidgetId::PlayPause,
            WidgetId::Next,
            WidgetId::Mute,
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
}

#[test]
fn nearest_interactive_reconciles_a_hidden_focused_control() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    bar.apply_view(&BarView {
        has_media: true,
        duration: 120.0,
        has_previous: true,
        has_next: true,
        cast_available: true,
        ..BarView::default()
    });
    assert_eq!(bar.nearest_interactive(WidgetId::Pip), Some(WidgetId::Pip));
    // A narrower bar hides it: the focus goes to its neighbour.
    bar.set_width(500.0);
    assert!(!bar.widget(WidgetId::Pip).unwrap().visible);
    assert_eq!(
        bar.nearest_interactive(WidgetId::Pip),
        Some(WidgetId::Settings)
    );
}

#[test]
fn the_times_are_clickable_only_with_a_duration() {
    let mut bar = Bar::new();
    bar.apply_view(&BarView {
        has_media: true,
        duration: 0.0,
        ..BarView::default()
    });
    assert!(!bar.widget(WidgetId::Seek).unwrap().enabled);
    assert!(!bar.widget(WidgetId::Elapsed).unwrap().clickable);
    assert!(!bar.widget(WidgetId::Total).unwrap().clickable);
    bar.apply_view(&BarView {
        has_media: true,
        duration: 60.0,
        ..BarView::default()
    });
    assert!(bar.widget(WidgetId::Elapsed).unwrap().clickable);
    assert!(bar.widget(WidgetId::Total).unwrap().clickable);
}

#[test]
fn the_bar_formats_times_without_a_leading_zero_on_the_largest_unit() {
    let mut bar = Bar::new();
    let text = |bar: &Bar, id| match &bar.widget(id).unwrap().kind {
        Kind::Label { text, .. } => text.clone(),
        k => panic!("unexpected {k:?}"),
    };
    let mut v = BarView {
        has_media: true,
        position: 7.0,
        duration: 50.0,
        ..BarView::default()
    };
    bar.apply_view(&v);
    assert_eq!(text(&bar, WidgetId::Elapsed), "0:07");
    assert_eq!(text(&bar, WidgetId::Total), "0:50");
    v.position = 3725.0;
    v.duration = 7325.0;
    v.show_remaining = true;
    bar.apply_view(&v);
    assert_eq!(text(&bar, WidgetId::Elapsed), "1:02:05");
    assert_eq!(text(&bar, WidgetId::Total), "\u{2212}1:00:00");
}

#[test]
fn the_play_button_offers_replay_at_the_end() {
    let mut bar = Bar::new();
    bar.apply_view(&BarView {
        has_media: true,
        duration: 60.0,
        paused: true,
        ended: true,
        ..BarView::default()
    });
    assert!(matches!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::Icon {
            icon: Icon::Replay,
            ..
        }
    ));
}

#[test]
fn the_volume_slider_has_a_boost_mark_and_a_tv_one_is_linear() {
    let mut bar = Bar::new();
    let mut v = BarView {
        has_media: true,
        duration: 60.0,
        volume: 130.0,
        ..BarView::default()
    };
    bar.apply_view(&v);
    let slider = bar
        .widget(WidgetId::Volume)
        .unwrap()
        .slider()
        .unwrap()
        .clone();
    assert_eq!(slider.value, 1.0);
    assert_eq!(slider.ticks, vec![NORMAL_FRACTION]);
    v.casting = true;
    v.volume = 50.0;
    bar.apply_view(&v);
    let slider = bar.widget(WidgetId::Volume).unwrap().slider().unwrap();
    assert_eq!(slider.value, 0.5);
    assert!(slider.ticks.is_empty());
}

#[test]
fn a_padded_slider_hit_cannot_take_a_visible_neighbours_click() {
    let mut bar = Bar::new();
    let place = |bar: &mut Bar, id, rect| {
        let w = bar.widget_mut(id).unwrap();
        w.rect = rect;
        w.visible = true;
        w.enabled = true;
    };
    for neighbour in [WidgetId::Mute, WidgetId::Volume] {
        bar.widgets.iter_mut().for_each(|w| w.visible = false);
        place(&mut bar, neighbour, Rect::new(0.0, 20.0, 30.0, 4.0));
        place(&mut bar, WidgetId::Seek, Rect::new(34.0, 20.0, 96.0, 4.0));
        assert_eq!(bar.hit(29.0, 22.0), Some(neighbour));
        bar.widget_mut(neighbour).unwrap().enabled = false;
        assert_eq!(bar.hit(29.0, 22.0), None);
        assert_eq!(bar.hit(42.0, 22.0), Some(WidgetId::Seek));
    }
}

#[test]
fn the_seek_knob_clears_its_neighbours_at_both_extremes() {
    let audio_min = layout::audio_bar_width(
        theme::AUDIO_WINDOW_MIN_W as f32,
        theme::AUDIO_CLIENT_H as f32,
    );
    for (mode, min, pad) in [
        (BarMode::Timeline, theme::BAR_FULL_MIN_W, theme::BAR_PAD),
        (BarMode::Compact, audio_min, 6.0),
    ] {
        for width in min as u32..=theme::BAR_MAX_W as u32 {
            for expand in [0.0, 0.1, 0.5, 1.0] {
                let mut l = layout::compute_layout_params(&LayoutParams {
                    mode,
                    width: width as f32,
                    cast: true,
                    volume_expand_t: expand,
                    ..LayoutParams::default()
                });
                l.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
                let i = l.iter().position(|(id, _)| *id == WidgetId::Seek).unwrap();
                let seek = l[i].1;
                let before = l[i - 1].1.right();
                let after = l.get(i + 1).map_or(width as f32, |(_, r)| r.x);
                assert!(seek.x - theme::BAR_KNOB_HOVER_R >= before + pad - 0.01);
                assert!(seek.right() + theme::BAR_KNOB_HOVER_R <= after - pad + 0.01);
                assert!(seek.w >= theme::SEEK_MIN_W - 0.01);
            }
        }
    }
}

#[test]
fn pip_bar_shows_only_restore_play_and_close() {
    let mut bar = Bar::new();
    bar.set_width(240.0);
    bar.set_pip(true);
    let visible: Vec<_> = bar
        .widgets
        .iter()
        .filter(|w| w.visible)
        .map(|w| w.id)
        .collect();
    assert_eq!(
        visible,
        vec![WidgetId::PlayPause, WidgetId::Restore, WidgetId::Close]
    );
    assert!(!bar.widget(WidgetId::Volume).unwrap().visible);
    // Back to the full bar: the compact buttons go and the rest returns.
    bar.set_pip(false);
    assert!(!bar.widget(WidgetId::Restore).unwrap().visible);
    assert!(bar.widget(WidgetId::Fullscreen).unwrap().visible);
}

#[test]
fn ab_menu_label_follows_the_next_press() {
    use crate::i18n::Key;
    assert_eq!(ab_menu_key(AbLoop::Off), Key::MenuRepeatAb);
    assert_eq!(ab_menu_key(AbLoop::Point(1.0)), Key::MenuSetPointB);
    assert_eq!(ab_menu_key(AbLoop::Range(1.0, 2.0)), Key::MenuClearAb);
}

#[test]
fn seek_track_shows_the_pending_marker_and_the_completed_range() {
    let mut bar = Bar::new();
    let mut view = BarView {
        duration: 100.0,
        has_media: true,
        ab_loop: AbLoop::Point(25.0),
        ..BarView::default()
    };
    let points = |b: &Bar| {
        b.widget(WidgetId::Seek)
            .unwrap()
            .slider()
            .unwrap()
            .loop_points
    };
    assert!(bar.apply_view(&view));
    assert_eq!(points(&bar), Some((0.25, None)));
    view.ab_loop = AbLoop::Range(25.0, 75.0);
    assert!(bar.apply_view(&view));
    assert_eq!(points(&bar), Some((0.25, Some(0.75))));
    view.ab_loop = AbLoop::Off;
    assert!(bar.apply_view(&view));
    assert_eq!(points(&bar), None);
}

#[test]
fn view_drives_widgets_and_reports_changes() {
    let mut bar = Bar::new();
    let mut v = BarView {
        has_media: true,
        position: 30.0,
        duration: 120.0,
        buffered: 60.0,
        paused: false,
        volume: 100.0,
        has_next: true,
        chapters: vec![0.0, 60.0],
        ..BarView::default()
    };
    assert!(bar.apply_view(&v));
    assert!(!bar.apply_view(&v), "the same view changes nothing");
    let seek = bar.widget(WidgetId::Seek).unwrap().slider().unwrap();
    assert_eq!((seek.value, seek.buffered), (0.25, 0.5));
    assert_eq!(seek.ticks, vec![0.0, 0.5]);
    assert!(!bar.widget(WidgetId::Previous).unwrap().enabled);
    assert!(bar.widget(WidgetId::Next).unwrap().enabled);
    assert_eq!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::Icon {
            icon: Icon::Pause,
            size: theme::BAR_ICON_SIZE
        }
    );
    v.paused = true;
    v.show_remaining = true;
    assert!(bar.apply_view(&v));
    assert_eq!(
        bar.widget(WidgetId::PlayPause).unwrap().kind,
        Kind::Icon {
            icon: Icon::PlayArrow,
            size: theme::BAR_ICON_SIZE
        }
    );
    match &bar.widget(WidgetId::Total).unwrap().kind {
        Kind::Label { text, .. } => assert_eq!(text, "\u{2212}1:30"),
        k => panic!("unexpected {k:?}"),
    }
    v.muted = true;
    bar.apply_view(&v);
    assert_eq!(
        bar.widget(WidgetId::Mute).unwrap().kind,
        Kind::Icon {
            icon: Icon::VolumeOff,
            size: theme::PANEL_ICON_SIZE
        }
    );
    assert_eq!(
        bar.widget(WidgetId::Volume)
            .unwrap()
            .slider()
            .unwrap()
            .value,
        0.0
    );
}

#[test]
fn hit_testing_picks_enabled_interactive_widgets_only() {
    let mut bar = Bar::new();
    bar.apply_view(&BarView {
        has_media: true,
        duration: 100.0,
        has_next: true,
        ..BarView::default()
    });
    let play = bar.widget(WidgetId::PlayPause).unwrap().rect;
    let (px, py) = play.center();
    assert_eq!(bar.hit(px, py), Some(WidgetId::PlayPause));
    let prev = bar.widget(WidgetId::Previous).unwrap().rect;
    assert_eq!(
        bar.hit(prev.center().0, prev.center().1),
        None,
        "previous is disabled"
    );
    let elapsed = bar.widget(WidgetId::Elapsed).unwrap().rect;
    assert_eq!(
        bar.hit(elapsed.center().0, elapsed.center().1),
        Some(WidgetId::Elapsed),
        "the elapsed time toggles the remaining time too"
    );
    let total = bar.widget(WidgetId::Total).unwrap().rect;
    assert_eq!(
        bar.hit(total.center().0, total.center().1),
        Some(WidgetId::Total)
    );
}

#[test]
fn audio_bar_shows_the_player_controls_only() {
    let mut bar = Bar::new();
    bar.set_bar(BarSet::Compact);
    bar.set_width(layout::audio_bar_width(
        theme::AUDIO_WINDOW_DEFAULT_W as f32,
        theme::AUDIO_CLIENT_H as f32,
    ));
    for id in [
        WidgetId::Previous,
        WidgetId::PlayPause,
        WidgetId::Next,
        WidgetId::Elapsed,
        WidgetId::Seek,
        WidgetId::Total,
        WidgetId::Mute,
    ] {
        assert!(bar.widget(id).unwrap().visible, "{id:?}");
    }
    // The volume slider opens on hover, with the shorter audio width.
    assert!(!bar.widget(WidgetId::Volume).unwrap().visible);
    bar.set_volume_expand(1.0);
    assert_eq!(bar.widget(WidgetId::Volume).unwrap().rect.w, 48.0);
    for id in [
        WidgetId::Subtitles,
        WidgetId::Settings,
        WidgetId::Pip,
        WidgetId::Fullscreen,
        WidgetId::Restore,
        WidgetId::Close,
    ] {
        assert!(!bar.widget(id).unwrap().visible, "{id:?}");
    }
    bar.set_bar(BarSet::Timeline);
    bar.set_width(900.0);
    assert!(bar.widget(WidgetId::Fullscreen).unwrap().visible);
}

#[test]
fn a_focused_control_that_becomes_disabled_cannot_be_focused() {
    let mut bar = Bar::new();
    let mut v = BarView {
        has_media: true,
        has_next: true,
        ..BarView::default()
    };
    bar.apply_view(&v);
    assert!(bar.can_focus(WidgetId::Next));
    v.has_next = false;
    bar.apply_view(&v);
    assert!(!bar.can_focus(WidgetId::Next));
}

#[test]
fn the_information_button_is_for_pictures_and_lit_while_its_panel_is_open() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    bar.set_bar(BarSet::Picture);
    let mut v = BarView {
        has_media: true,
        profile: MediaProfile::for_kind(MediaKind::Image),
        ..BarView::default()
    };
    bar.apply_view(&v);
    let info = bar.widget(WidgetId::Info).unwrap();
    assert!(info.visible && info.enabled && !info.active);
    assert!(matches!(
        info.kind,
        Kind::Icon {
            icon: Icon::Info,
            ..
        }
    ));
    v.image_info_open = true;
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Info).unwrap().active);
    // A video has no information button, and it would be off there anyway.
    bar.set_bar(BarSet::Timeline);
    v.profile = MediaProfile::for_kind(MediaKind::Video);
    bar.apply_view(&v);
    let info = bar.widget(WidgetId::Info).unwrap();
    assert!(!info.visible && !info.enabled);
}

#[test]
fn the_motion_button_shows_only_with_a_clip_before_the_slideshow_and_is_lit_while_it_plays() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    bar.set_bar(BarSet::Picture);
    let mut v = BarView {
        has_media: true,
        profile: MediaProfile::for_kind(MediaKind::Image),
        ..BarView::default()
    };
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Motion).unwrap().visible);
    let without = bar.width;

    v.can_motion = true;
    bar.apply_view(&v);
    let motion = bar.widget(WidgetId::Motion).unwrap();
    assert!(motion.visible && motion.enabled && !motion.active);
    assert!(matches!(
        motion.kind,
        Kind::Icon {
            icon: Icon::MotionPhotosOn,
            ..
        }
    ));
    let x = |id| bar.widget(id).unwrap().rect.x;
    assert!(x(WidgetId::Rotate) < x(WidgetId::Motion));
    assert!(x(WidgetId::Motion) < x(WidgetId::Slideshow));
    // A still picture has no timeline, so the bar is as wide as its content.
    assert!(bar.width > without);

    v.motion = true;
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Motion).unwrap().active);

    // Offered no more (another picture, a sphere): the button and its room go.
    v.can_motion = false;
    v.motion = false;
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Motion).unwrap().visible);
    assert_eq!(bar.width, without);
    assert!(!bar.can_focus(WidgetId::Motion));
}

#[test]
fn the_bar_takes_the_set_of_the_file_and_picture_in_picture_goes_over_it() {
    let mut bar = Bar::new();
    assert_eq!(bar.mode(), BarMode::Timeline);
    assert!(bar.set_bar(BarSet::Compact));
    assert!(!bar.set_bar(BarSet::Compact));
    assert_eq!(bar.mode(), BarMode::Compact);
    bar.set_pip(true);
    assert_eq!(bar.mode(), BarMode::Pip);
    bar.set_pip(false);
    assert!(bar.set_bar(BarSet::Picture));
    assert_eq!(bar.mode(), BarMode::Picture);
    assert!(bar.set_bar(BarSet::Model));
    assert_eq!(bar.mode(), BarMode::Model);
}

#[test]
fn the_model_buttons_show_the_switches_of_the_open_model() {
    let mut bar = Bar::new();
    bar.set_bar(BarSet::Model);
    bar.set_width(900.0);
    let mut v = BarView {
        has_media: true,
        profile: lanterna_core::MediaProfile::for_kind(lanterna_core::MediaKind::Model),
        model: Some(lanterna_core::ModelViewState {
            wireframe: false,
            auto_rotate: true,
        }),
        ..BarView::default()
    };
    bar.apply_view(&v);
    for id in [
        WidgetId::ResetView,
        WidgetId::Turntable,
        WidgetId::Wireframe,
    ] {
        let w = bar.widget(id).unwrap();
        assert!(w.visible && w.enabled, "{id:?}");
        assert!(bar.focus_order().contains(&id), "{id:?}");
    }
    assert!(bar.widget(WidgetId::Turntable).unwrap().active);
    assert!(!bar.widget(WidgetId::Wireframe).unwrap().active);
    // The switches are the model's: the buttons follow them.
    v.model = Some(lanterna_core::ModelViewState {
        wireframe: true,
        auto_rotate: false,
    });
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Turntable).unwrap().active);
    assert!(bar.widget(WidgetId::Wireframe).unwrap().active);
    // Without a model open the buttons are off.
    v.model = None;
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Wireframe).unwrap().enabled);
    // The information button is the model's too: lit while its panel is open.
    let info = bar.widget(WidgetId::Info).unwrap();
    assert!(info.visible && info.enabled && !info.active);
    assert!(bar.focus_order().contains(&WidgetId::Info));
    v.model = Some(lanterna_core::ModelViewState {
        wireframe: true,
        auto_rotate: false,
    });
    v.image_info_open = true;
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Info).unwrap().active);
    v.image_info_open = false;
    // No other bar has them.
    v.model = None;
    bar.apply_view(&v);
    bar.set_bar(BarSet::Picture);
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Wireframe).unwrap().visible);
}
