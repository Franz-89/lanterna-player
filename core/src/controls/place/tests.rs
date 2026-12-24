use super::*;

#[test]
fn the_bar_takes_the_window_less_its_margins_up_to_its_most() {
    let width = |w: f32, mode| BarSpace::whole(w, 160.0).bar_width(mode);
    assert_eq!(width(800.0, BarMode::Timeline), 768.0);
    assert_eq!(width(3840.0, BarMode::Timeline), 960.0);
    assert_eq!(width(3840.0, BarMode::Picture), 960.0);
    assert_eq!(width(10.0, BarMode::Timeline), 0.0);
    assert_eq!(width(240.0, BarMode::Pip), 224.0);
    assert_eq!(width(400.0, BarMode::Pip), 240.0);
    // Beside a cover of 128 with the three paddings.
    assert_eq!(width(660.0, BarMode::Compact), 484.0);
    assert_eq!(width(3000.0, BarMode::Compact), 2824.0);
}

#[test]
fn beside_a_panel_the_full_bar_keeps_the_controls_that_never_leave() {
    let width = |window_w: f32, mode| {
        BarSpace {
            window_w,
            window_h: 600.0,
            free_w: window_w - 372.0,
        }
        .bar_width(mode)
    };
    assert_eq!(width(1280.0, BarMode::Timeline), 876.0);
    assert_eq!(width(700.0, BarMode::Timeline), BAR_FULL_MIN_W);
    // The window itself is too narrow for them.
    assert_eq!(width(400.0, BarMode::Timeline), 368.0);
    // The controls of a picture need less: its bar stays beside the panel.
    assert_eq!(width(700.0, BarMode::Picture), 296.0);
}

#[test]
fn the_bar_sits_on_whole_pixels_in_the_middle_of_the_free_room() {
    let space = BarSpace {
        window_w: 1281.0,
        window_h: 720.0,
        free_w: 909.0,
    };
    let bar = space.place(876.0, BarMode::Timeline, 1.0);
    assert_eq!(bar, Rect::new(17.0, 644.0, 876.0, 60.0));
    // At 150 % in device pixels.
    let space = BarSpace::whole(1921.0, 1081.0);
    let bar = space.place(960.0, BarMode::Timeline, 1.5);
    assert_eq!(bar, Rect::new(241.0, 967.0, 1440.0, 90.0));
    // The compact bar is against the right edge, a wide one never past the left edge.
    let bar = BarSpace::whole(660.0, 160.0).place(484.0, BarMode::Compact, 1.0);
    assert_eq!(bar, Rect::new(160.0, 78.0, 484.0, 66.0));
    let bar = BarSpace::whole(300.0, 200.0).place(424.0, BarMode::Timeline, 1.0);
    assert_eq!(bar.x, 0.0);
}
