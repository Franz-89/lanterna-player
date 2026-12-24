use super::*;

const MODES: [BarMode; 5] = [
    BarMode::Timeline,
    BarMode::Compact,
    BarMode::Picture,
    BarMode::Model,
    BarMode::Pip,
];

/// The narrowest bar that holds the controls that never leave.
fn least(mode: BarMode) -> f32 {
    match mode {
        BarMode::Timeline => BAR_FULL_MIN_W,
        BarMode::Compact => 254.0,
        BarMode::Picture => 312.0,
        BarMode::Model => 60.0,
        BarMode::Pip => 128.0,
    }
}

/// Every combination of what a file and the window allow.
fn variants(mode: BarMode) -> impl Iterator<Item = LayoutParams> {
    (0..64u32).map(move |bits| {
        let on = |i: u32| bits >> i & 1 == 1;
        LayoutParams {
            mode,
            pip_allowed: on(0),
            cast: on(1),
            motion: on(2),
            play_pause: on(3),
            timeline: on(4),
            transcript: on(5),
            ..LayoutParams::default()
        }
    })
}

fn ids(layout: &BarLayout) -> Vec<WidgetId> {
    layout.controls.iter().map(|(id, _)| *id).collect()
}

fn at(p: LayoutParams, width: f32) -> BarLayout {
    bar_layout(&LayoutParams { width, ..p })
}

/// The controls that leave as the bar narrows from `from`, with the last whole width that still held them.
fn leaving(p: LayoutParams, from: u32) -> Vec<(u32, Vec<WidgetId>)> {
    let mut left = Vec::new();
    let mut before = ids(&at(p, from as f32));
    for width in (least(p.mode) as u32..from).rev() {
        let now = ids(&at(p, width as f32));
        assert!(now.iter().all(|id| before.contains(id)), "{width}");
        if now != before {
            before.retain(|id| !now.contains(id));
            left.push((width + 1, before));
        }
        before = now;
    }
    left
}

#[test]
fn the_full_bar_is_one_row_with_the_seek_bar_in_the_room_that_is_left() {
    let layout = bar_layout(&LayoutParams {
        cast: true,
        volume_open: 1.0,
        ..LayoutParams::default()
    });
    let x: Vec<(WidgetId, f32, f32)> = layout
        .controls
        .iter()
        .map(|(id, r)| (*id, r.x, r.w))
        .collect();
    assert_eq!(
        x,
        [
            (Previous, 12.0, 36.0),
            (PlayPause, 50.0, 40.0),
            (Next, 92.0, 36.0),
            (Mute, 136.0, 36.0),
            (Volume, 176.0, 64.0),
            (Elapsed, 248.0, 48.0),
            (Seek, 316.0, 360.0),
            (Total, 696.0, 56.0),
            (Subtitles, 760.0, 36.0),
            (Settings, 798.0, 36.0),
            (Pip, 836.0, 36.0),
            (Cast, 874.0, 36.0),
            (Fullscreen, 912.0, 36.0),
        ]
    );
    for (id, r) in &layout.controls {
        assert_eq!(r.center().1, 30.0, "{id:?}");
    }
}

#[test]
fn a_narrow_bar_lets_its_controls_go_in_order() {
    let full = LayoutParams {
        cast: true,
        ..LayoutParams::default()
    };
    assert_eq!(
        leaving(full, 960),
        [
            (696, vec![Pip]),
            (658, vec![Cast]),
            (620, vec![Total]),
            (556, vec![Previous, Next]),
            (480, vec![Elapsed]),
        ]
    );
    assert_eq!(
        leaving(
            LayoutParams {
                mode: BarMode::Compact,
                ..full
            },
            960
        ),
        [
            (472, vec![Cast]),
            (436, vec![Total]),
            (374, vec![Previous, Next]),
            (306, vec![Elapsed]),
        ]
    );
    assert_eq!(
        leaving(
            LayoutParams {
                mode: BarMode::Picture,
                motion: true,
                ..full
            },
            960
        ),
        [
            (698, vec![Total]),
            (634, vec![Elapsed]),
            (578, vec![Info]),
            (540, vec![Motion]),
            (502, vec![Edit]),
            (464, vec![Rotate]),
            (426, vec![Zoom]),
            (388, vec![Previous, Next]),
        ]
    );
}

#[test]
fn at_every_width_the_controls_stay_inside_and_apart() {
    for mode in MODES {
        for p in variants(mode) {
            for times in [(30.0, 31.0), (48.0, 56.0), (75.2, 88.2)] {
                for half in (least(mode) * 2.0) as u32..=1920 {
                    for volume_open in [0.0, 0.05, 0.5, 1.0] {
                        let p = LayoutParams {
                            width: half as f32 / 2.0,
                            elapsed_w: times.0,
                            total_w: times.1,
                            volume_open,
                            ..p
                        };
                        let layout = bar_layout(&p);
                        let mut x = 0.0;
                        for (id, r) in &layout.controls {
                            assert!(r.x >= x + 1.9, "{id:?} {p:?}");
                            assert!(r.y >= 0.0 && r.bottom() <= mode.height(), "{id:?}");
                            x = r.right();
                        }
                        assert!(x + 5.9 <= layout.width && layout.width <= p.width, "{p:?}");
                        if let Some(seek) = layout.rect(Seek) {
                            assert!(seek.w >= SEEK_MIN_W - 0.1, "{p:?}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_knob_at_either_end_of_the_seek_bar_touches_nothing() {
    for mode in [BarMode::Timeline, BarMode::Compact, BarMode::Picture] {
        for p in variants(mode).filter(|p| p.timeline || mode != BarMode::Picture) {
            for width in least(mode) as u32..=960 {
                let layout = at(p, width as f32);
                let i = layout
                    .controls
                    .iter()
                    .position(|(id, _)| *id == Seek)
                    .unwrap();
                let seek = layout.controls[i].1.inflate(BAR_KNOB_HOVER_R, 0.0);
                let before = i
                    .checked_sub(1)
                    .map_or(0.0, |before| layout.controls[before].1.right());
                assert!(before + 4.0 <= seek.x);
                let next = layout.controls.get(i + 1).map_or(layout.width, |c| c.1.x);
                assert!(seek.right() + 4.0 <= next);
            }
        }
    }
}

#[test]
fn opening_the_volume_takes_nothing_away_and_moves_only_the_time_and_the_seek_bar() {
    for mode in [BarMode::Timeline, BarMode::Compact] {
        for p in variants(mode) {
            for width in least(mode) as u32..=960 {
                let closed = at(p, width as f32);
                let open = at(
                    LayoutParams {
                        volume_open: 1.0,
                        ..p
                    },
                    width as f32,
                );
                // Where mute has made room for the transcript button there is no slider.
                if closed.rect(Mute).is_none() {
                    assert!(p.transcript && open.rect(Volume).is_none());
                    continue;
                }
                let slider = open.rect(Volume).expect("the open slider");
                assert_eq!(slider.w, Metrics::of(mode).volume);
                assert_eq!(closed.reading_order(), ids(&open));
                for (id, r) in &closed.controls {
                    let moved = open.rect(*id).unwrap();
                    match id {
                        Elapsed => assert_eq!(moved.x, r.x + 4.0 + slider.w),
                        Seek => assert!((moved.right() - r.right()).abs() < 1e-3),
                        _ => assert_eq!(moved, *r, "{id:?}"),
                    }
                }
            }
        }
    }
}

#[test]
fn a_picture_without_a_timeline_gets_a_bar_as_wide_as_its_buttons() {
    let still = LayoutParams {
        mode: BarMode::Picture,
        play_pause: false,
        timeline: false,
        ..LayoutParams::default()
    };
    let layout = bar_layout(&still);
    let buttons = [
        Previous, Next, Zoom, Rotate, Edit, Slideshow, Info, Settings, Fullscreen,
    ];
    assert_eq!(ids(&layout), buttons);
    // Nine buttons, seven gaps of 2, the gap between the groups and the two ends.
    assert_eq!(layout.width, 9.0 * 36.0 + 7.0 * 2.0 + 8.0 + 24.0);
    let motion = bar_layout(&LayoutParams {
        motion: true,
        play_pause: true,
        ..still
    });
    assert_eq!(motion.width, layout.width + 38.0 + 42.0);
    // What stays however narrow it gets.
    assert_eq!(ids(&at(still, 100.0)), [Slideshow, Settings, Fullscreen]);
}

#[test]
fn a_model_has_its_files_its_view_and_full_screen_in_a_bar_of_their_width() {
    let model = LayoutParams {
        mode: BarMode::Model,
        ..LayoutParams::default()
    };
    let wide = at(model, 900.0);
    assert_eq!(wide.width, 332.0);
    let lefts: Vec<_> = wide.controls.iter().map(|(id, r)| (*id, r.x)).collect();
    assert_eq!(
        lefts,
        [
            (Previous, 12.0),
            (Next, 50.0),
            (ResetView, 94.0),
            (Turntable, 132.0),
            (Wireframe, 170.0),
            (Info, 208.0),
            (Settings, 246.0),
            (Fullscreen, 284.0),
        ]
    );
    assert_eq!(
        leaving(model, 900),
        [
            (332, vec![Info]),
            (294, vec![Wireframe]),
            (256, vec![Turntable]),
            (218, vec![ResetView]),
            (180, vec![Settings]),
            (142, vec![Previous, Next]),
        ]
    );
}

#[test]
fn picture_in_picture_has_three_buttons_at_the_ends_and_in_the_middle() {
    let layout = at(
        LayoutParams {
            mode: BarMode::Pip,
            ..LayoutParams::default()
        },
        224.0,
    );
    assert_eq!(
        layout.controls,
        [
            (Restore, Rect::new(6.0, 6.0, 36.0, 36.0)),
            (PlayPause, Rect::new(92.0, 4.0, 40.0, 40.0)),
            (Close, Rect::new(182.0, 6.0, 36.0, 36.0)),
        ]
    );
}

#[test]
fn a_click_on_a_control_finds_it() {
    for mode in MODES {
        for p in variants(mode) {
            for width in [least(mode), 500.0, 960.0] {
                for volume_open in [0.0, 1.0] {
                    let layout = at(LayoutParams { volume_open, ..p }, width);
                    for (id, r) in &layout.controls {
                        for (x, y) in [
                            r.center(),
                            (r.x, r.y),
                            (r.right() - 0.01, r.bottom() - 0.01),
                        ] {
                            assert_eq!(layout.hit(x, y, |_| true), Some(*id));
                            assert_eq!(layout.hit(x, y, |other| other != *id), None);
                            assert_eq!(layout.hit_disabled(x, y, |other| other == *id), Some(*id));
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_slider_takes_the_pointer_around_its_track_but_not_on_a_neighbour() {
    let layout = at(
        LayoutParams {
            volume_open: 1.0,
            ..LayoutParams::default()
        },
        960.0,
    );
    let volume = layout.rect(Volume).unwrap();
    let (_, y) = volume.center();
    let speaker = layout.rect(Mute).unwrap();
    // The larger area of the slider reaches over the speaker, which wins.
    assert!(slider_hit_rect(volume).x < speaker.right());
    assert_eq!(layout.hit(speaker.right() - 1.0, y, |_| true), Some(Mute));
    assert_eq!(layout.hit(speaker.right() - 1.0, y, |id| id != Mute), None);
    assert_eq!(layout.hit(volume.right() + 5.0, y, |_| true), Some(Volume));
    assert_eq!(layout.hit(volume.x, y - 13.0, |_| true), Some(Volume));
    assert_eq!(layout.hit(volume.x, y - 15.0, |_| true), None);
    // Nothing at the edge of the bar.
    assert_eq!(layout.hit(2.0, y, |_| true), None);
}

#[test]
fn the_volume_stays_open_on_the_speaker_the_slider_and_between_them() {
    let p = LayoutParams::default();
    let closed = at(p, 960.0);
    let open = at(
        LayoutParams {
            volume_open: 1.0,
            ..p
        },
        960.0,
    );
    let speaker = open.rect(Mute).unwrap();
    let slider = open.rect(Volume).unwrap();
    let y = speaker.center().1;
    for x in [speaker.x, speaker.right() + 2.0, slider.right() + 5.0] {
        assert!(open.on_volume(x, y), "{x}");
    }
    assert!(!open.on_volume(slider.right() + 7.0, y));
    assert!(!open.on_volume(speaker.x - 1.0, y));
    assert!(closed.on_volume(speaker.x, y));
    assert!(!closed.on_volume(speaker.right() + 2.0, y));
    let picture = at(
        LayoutParams {
            mode: BarMode::Picture,
            ..p
        },
        960.0,
    );
    assert!(!picture.on_volume(speaker.x, y));
}

#[test]
fn tab_and_the_screen_reader_go_left_to_right() {
    let layout = at(LayoutParams::default(), 960.0);
    let usable = |id| !matches!(id, Previous | Elapsed);
    assert_eq!(
        layout.focus_order(usable),
        [
            PlayPause, Next, Mute, Seek, Total, Subtitles, Settings, Pip, Fullscreen
        ]
    );
    assert_eq!(layout.reading_order()[3..6], [Mute, Volume, Elapsed]);
    let pip = at(
        LayoutParams {
            mode: BarMode::Pip,
            ..LayoutParams::default()
        },
        240.0,
    );
    assert_eq!(pip.reading_order(), [Restore, PlayPause, Close]);
}

#[test]
fn the_focus_of_a_control_that_leaves_goes_to_the_nearest_one() {
    let order = WidgetId::BAR;
    let near =
        |id, usable: &[WidgetId]| nearest_usable(&order, id, |other| usable.contains(&other));
    assert_eq!(near(Next, &[Next, Mute]), Some(Next));
    assert_eq!(near(Next, &[PlayPause, Mute]), Some(PlayPause));
    assert_eq!(near(Next, &[Mute, Fullscreen]), Some(Mute));
    assert_eq!(near(Next, &[]), None);
    assert_eq!(near(Skip, &[Mute]), None);
}

#[test]
fn the_transcript_button_is_last_to_leave_the_compact_bar() {
    let p = LayoutParams {
        mode: BarMode::Compact,
        cast: true,
        transcript: true,
        ..LayoutParams::default()
    };
    let wide = ids(&at(p, 960.0));
    assert_eq!(wide[wide.len() - 3..], [Total, Transcript, Cast]);
    let order: Vec<Vec<WidgetId>> = leaving(p, 960).into_iter().map(|(_, gone)| gone).collect();
    assert_eq!(
        order,
        [
            vec![Cast],
            vec![Total],
            vec![Previous, Next],
            vec![Elapsed],
            vec![Mute],
        ]
    );
    // A file of two hours at the narrowest window.
    for cast in [false, true] {
        let long = LayoutParams {
            cast,
            elapsed_w: 64.0,
            total_w: 64.0,
            ..p
        };
        let shown = ids(&at(long, 432.0));
        for id in [PlayPause, Seek, Transcript] {
            assert!(shown.contains(&id), "{id:?} with cast {cast}: {shown:?}");
        }
    }
    for mode in MODES {
        if mode != BarMode::Compact {
            let other = LayoutParams { mode, ..p };
            assert!(!ids(&at(other, 960.0)).contains(&Transcript), "{mode:?}");
        }
    }
}

#[test]
fn the_compact_bar_button_does_not_move_the_focus_of_a_video_bar() {
    let video = [
        Previous, PlayPause, Next, Mute, Volume, Elapsed, Seek, Total, Subtitles, Settings, Pip,
        Cast, Fullscreen,
    ];
    let heir = |gone: WidgetId| {
        nearest_usable(&WidgetId::BAR, gone, |id| id != gone && video.contains(&id))
    };
    // On a tie, and on the way out, the one before it.
    let before = [
        (Previous, PlayPause),
        (PlayPause, Previous),
        (Next, PlayPause),
        (Mute, Next),
        (Volume, Mute),
        (Elapsed, Volume),
        (Seek, Elapsed),
        (Total, Seek),
        (Subtitles, Total),
        (Settings, Pip),
        (Pip, Settings),
        (Cast, Pip),
        (Fullscreen, Cast),
    ];
    for (gone, to) in before {
        assert_eq!(heir(gone), Some(to), "{gone:?}");
    }
}
