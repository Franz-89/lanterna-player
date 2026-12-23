use super::*;
use crate::theme;
use lanterna_core::{MediaKind, MediaProfile};

#[test]
fn the_cast_button_shows_only_with_a_tv_and_lights_up_while_casting() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    assert!(!bar.widget(WidgetId::Cast).unwrap().visible, "no TV known");
    let mut v = BarView {
        facts: BarFacts {
            has_media: true,
            cast_available: true,
            has_duration: true,
            ..BarFacts::default()
        },
        duration: 60.0,
        ..BarView::default()
    };
    assert!(bar.apply_view(&v));
    assert!(bar.widget(WidgetId::Cast).unwrap().visible);
    assert!(!bar.widget(WidgetId::Cast).unwrap().active);
    assert!(bar.focus_order().contains(&WidgetId::Cast));
    v.facts.casting = true;
    assert!(bar.apply_view(&v));
    assert!(bar.widget(WidgetId::Cast).unwrap().active);
    bar.set_width(840.0);
    assert!(
        bar.widget(WidgetId::Cast).unwrap().visible,
        "a resize keeps it"
    );
    v.facts.cast_available = false;
    v.facts.casting = false;
    assert!(bar.apply_view(&v));
    assert!(!bar.widget(WidgetId::Cast).unwrap().visible);
    assert!(!bar.focus_order().contains(&WidgetId::Cast));
}

#[test]
fn volume_slider_collapses_until_expanded_and_a11y_keeps_it() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    bar.apply_view(&BarView {
        facts: BarFacts {
            has_media: true,
            has_duration: true,
            ..BarFacts::default()
        },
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
fn subtitles_button_reflects_track_presence_and_active_state() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    let mut v = BarView {
        facts: BarFacts {
            has_media: true,
            has_duration: true,
            ..BarFacts::default()
        },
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
    v.facts.has_subtitles = true;
    v.facts.subtitles_on = true;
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
        facts: BarFacts {
            has_media: true,
            gear_open: true,
            has_duration: true,
            ..BarFacts::default()
        },
        duration: 60.0,
        ..BarView::default()
    };
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Settings).unwrap().active);
    assert!(bar.widget(WidgetId::Pip).unwrap().enabled);
    // An audio file has no Picture-in-Picture.
    v.facts.profile = MediaProfile::for_kind(MediaKind::Audio);
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Pip).unwrap().visible);
}

#[test]
fn nearest_interactive_reconciles_a_hidden_focused_control() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    bar.apply_view(&BarView {
        facts: BarFacts {
            has_media: true,
            has_previous: true,
            has_next: true,
            cast_available: true,
            has_duration: true,
            ..BarFacts::default()
        },
        duration: 120.0,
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
        facts: BarFacts {
            has_media: true,
            ..BarFacts::default()
        },
        duration: 0.0,
        ..BarView::default()
    });
    assert!(!bar.widget(WidgetId::Seek).unwrap().enabled);
    assert!(!bar.widget(WidgetId::Elapsed).unwrap().clickable);
    assert!(!bar.widget(WidgetId::Total).unwrap().clickable);
    bar.apply_view(&BarView {
        facts: BarFacts {
            has_media: true,
            has_duration: true,
            ..BarFacts::default()
        },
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
        facts: BarFacts {
            has_media: true,
            has_duration: true,
            ..BarFacts::default()
        },
        position: 7.0,
        duration: 50.0,
        ..BarView::default()
    };
    bar.apply_view(&v);
    assert_eq!(text(&bar, WidgetId::Elapsed), "0:07");
    assert_eq!(text(&bar, WidgetId::Total), "0:50");
    v.position = 3725.0;
    v.duration = 7325.0;
    v.facts.show_remaining = true;
    bar.apply_view(&v);
    assert_eq!(text(&bar, WidgetId::Elapsed), "1:02:05");
    assert_eq!(text(&bar, WidgetId::Total), "\u{2212}1:00:00");
}

#[test]
fn the_play_button_offers_replay_at_the_end() {
    let mut bar = Bar::new();
    bar.apply_view(&BarView {
        facts: BarFacts {
            has_media: true,
            paused: true,
            ended: true,
            has_duration: true,
            ..BarFacts::default()
        },
        duration: 60.0,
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
        facts: BarFacts {
            has_media: true,
            has_duration: true,
            ..BarFacts::default()
        },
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
    v.facts.casting = true;
    v.volume = 50.0;
    bar.apply_view(&v);
    let slider = bar.widget(WidgetId::Volume).unwrap().slider().unwrap();
    assert_eq!(slider.value, 0.5);
    assert!(slider.ticks.is_empty());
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
fn seek_track_shows_the_pending_marker_and_the_completed_range() {
    let mut bar = Bar::new();
    let mut view = BarView {
        facts: BarFacts {
            has_media: true,
            has_duration: true,
            ..BarFacts::default()
        },
        duration: 100.0,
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
        facts: BarFacts {
            has_media: true,
            paused: false,
            has_next: true,
            has_duration: true,
            ..BarFacts::default()
        },
        position: 30.0,
        duration: 120.0,
        buffered: 60.0,
        volume: 100.0,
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
    v.facts.paused = true;
    v.facts.show_remaining = true;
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
    v.facts.muted = true;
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
        facts: BarFacts {
            has_media: true,
            has_next: true,
            has_duration: true,
            ..BarFacts::default()
        },
        duration: 100.0,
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
    bar.set_width(484.0);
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
        facts: BarFacts {
            has_media: true,
            has_next: true,
            ..BarFacts::default()
        },

        ..BarView::default()
    };
    bar.apply_view(&v);
    assert!(bar.can_focus(WidgetId::Next));
    v.facts.has_next = false;
    bar.apply_view(&v);
    assert!(!bar.can_focus(WidgetId::Next));
}

#[test]
fn the_information_button_is_for_pictures_and_lit_while_its_panel_is_open() {
    let mut bar = Bar::new();
    bar.set_width(900.0);
    bar.set_bar(BarSet::Picture);
    let mut v = BarView {
        facts: BarFacts {
            has_media: true,
            profile: MediaProfile::for_kind(MediaKind::Image),
            ..BarFacts::default()
        },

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
    v.facts.image_info_open = true;
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Info).unwrap().active);
    // A video has no information button, and it would be off there anyway.
    bar.set_bar(BarSet::Timeline);
    v.facts.profile = MediaProfile::for_kind(MediaKind::Video);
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
        facts: BarFacts {
            has_media: true,
            profile: MediaProfile::for_kind(MediaKind::Image),
            ..BarFacts::default()
        },

        ..BarView::default()
    };
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Motion).unwrap().visible);
    let without = bar.width();

    v.facts.can_motion = true;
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
    assert!(bar.width() > without);

    v.facts.motion = true;
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Motion).unwrap().active);

    // Offered no more (another picture, a sphere): the button and its room go.
    v.facts.can_motion = false;
    v.facts.motion = false;
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Motion).unwrap().visible);
    assert_eq!(bar.width(), without);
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
        facts: BarFacts {
            has_media: true,
            profile: lanterna_core::MediaProfile::for_kind(lanterna_core::MediaKind::Model),
            model: Some(lanterna_core::ModelViewState {
                triangles: true,
                wireframe: false,
                auto_rotate: true,
                layers: lanterna_core::model3d::ModelLayers::NONE,
                available: lanterna_core::model3d::ModelLayers::NONE,
            }),
            ..BarFacts::default()
        },
        ..BarView::default()
    };
    bar.apply_view(&v);
    // A model with no layer has nothing for the gear to list.
    let gear = bar.widget(WidgetId::Settings).unwrap();
    assert!(gear.visible && !gear.enabled && !gear.active);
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
    v.facts.model = Some(lanterna_core::ModelViewState {
        triangles: true,
        wireframe: true,
        auto_rotate: false,
        layers: lanterna_core::model3d::ModelLayers::NONE,
        available: lanterna_core::model3d::ModelLayers::NONE,
    });
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Turntable).unwrap().active);
    assert!(bar.widget(WidgetId::Wireframe).unwrap().active);
    // With layers the gear opens, and it is lit while its panel is open.
    v.facts.model = Some(lanterna_core::ModelViewState {
        triangles: true,
        wireframe: true,
        auto_rotate: false,
        layers: lanterna_core::model3d::ModelLayers::ALL,
        available: lanterna_core::model3d::ModelLayers::ALL,
    });
    bar.apply_view(&v);
    let gear = bar.widget(WidgetId::Settings).unwrap();
    assert!(gear.enabled && !gear.active);
    assert!(bar.focus_order().contains(&WidgetId::Settings));
    v.facts.gear_open = true;
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Settings).unwrap().active);
    v.facts.gear_open = false;
    // Without a model open the buttons are off.
    v.facts.model = None;
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Wireframe).unwrap().enabled);
    // The information button is the model's too: lit while its panel is open.
    let info = bar.widget(WidgetId::Info).unwrap();
    assert!(info.visible && info.enabled && !info.active);
    assert!(bar.focus_order().contains(&WidgetId::Info));
    v.facts.model = Some(lanterna_core::ModelViewState {
        triangles: true,
        wireframe: true,
        auto_rotate: false,
        layers: lanterna_core::model3d::ModelLayers::NONE,
        available: lanterna_core::model3d::ModelLayers::NONE,
    });
    v.facts.image_info_open = true;
    bar.apply_view(&v);
    assert!(bar.widget(WidgetId::Info).unwrap().active);
    v.facts.image_info_open = false;
    // No other bar has them.
    v.facts.model = None;
    bar.apply_view(&v);
    bar.set_bar(BarSet::Picture);
    bar.apply_view(&v);
    assert!(!bar.widget(WidgetId::Wireframe).unwrap().visible);
}
