use super::frame::{
    PanelDrag, audio_hit, audio_outer_size, compact_rect, dpi_rect, dragged_panel, panel_room,
    swallows_double_click, track_sizes,
};
use crate::theme;
use crate::window::MAIN_STYLE;
use lanterna_core::controls::Rect;
use lanterna_kit::window::outer_size_for_client;
use windows::Win32::UI::WindowsAndMessaging::{
    HTBORDER, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP,
    HTTOPLEFT, HTTOPRIGHT, WINDOW_EX_STYLE, WMSZ_BOTTOM, WMSZ_BOTTOMLEFT, WMSZ_BOTTOMRIGHT,
    WMSZ_LEFT, WMSZ_RIGHT,
};

const DPIS: [u32; 3] = [96, 144, 192];
const W: u32 = 660;

fn px(dip: u32, dpi: u32) -> i32 {
    (dip * dpi / 96) as i32
}

fn outer(dpi: u32, width: u32, height: u32) -> (i32, i32) {
    let client = (px(width, dpi), px(height, dpi));
    outer_size_for_client(client, MAIN_STYLE, WINDOW_EX_STYLE(0), dpi).unwrap()
}

/// A work area with room for `height` dip of content, and no more.
fn work_for(dpi: u32, height: u32) -> Rect {
    Rect::new(
        0.0,
        0.0,
        px(1920, dpi) as f32,
        outer(dpi, W, height).1 as f32,
    )
}

#[test]
fn the_closed_window_is_as_tall_as_before() {
    for dpi in DPIS {
        assert_eq!(audio_outer_size(dpi, W, None), outer(dpi, W, 160));
    }
}

#[test]
fn an_open_panel_adds_its_height() {
    for dpi in DPIS {
        let closed = audio_outer_size(dpi, W, None);
        let open = audio_outer_size(dpi, W, Some(320));
        assert_eq!(open, (closed.0, closed.1 + px(320, dpi)), "at {dpi} dpi");
    }
}

#[test]
fn the_window_moves_up_near_the_lower_edge() {
    for dpi in DPIS {
        let work = work_for(dpi, 1000);
        let (w, h) = audio_outer_size(dpi, W, None);
        let current = Rect::new(100.0, work.bottom() - h as f32, w as f32, h as f32);
        let open = compact_rect(dpi, current, work, Some(W), Some(320));
        assert_eq!(open.x, 100.0);
        assert_eq!(open.h, audio_outer_size(dpi, W, Some(320)).1 as f32);
        assert_eq!(open.bottom(), work.bottom());
        // Closing keeps the top left corner where the open window was.
        let closed = compact_rect(dpi, open, work, Some(W), None);
        assert_eq!((closed.x, closed.y, closed.h), (100.0, open.y, h as f32));
    }
}

#[test]
fn a_low_screen_shrinks_the_panel_and_keeps_the_window_inside() {
    for dpi in DPIS {
        // Lower than the player and the lowest panel together.
        let work = work_for(dpi, 260);
        let at = Rect::new(0.0, 50.0, 10.0, 10.0);
        let open = compact_rect(dpi, at, work, Some(W), Some(320));
        assert_eq!(open.h, audio_outer_size(dpi, W, Some(100)).1 as f32);
        assert_eq!((open.y, open.bottom()), (0.0, work.bottom()));
        // The same height comes back on a taller screen.
        let tall = compact_rect(dpi, open, work_for(dpi, 1000), Some(W), Some(320));
        assert_eq!(tall.h, audio_outer_size(dpi, W, Some(320)).1 as f32);
    }
}

#[test]
fn the_room_for_the_panel_is_the_work_area_less_the_frame_and_the_player() {
    for dpi in DPIS {
        assert_eq!(panel_room(dpi, work_for(dpi, 1000).h as i32), 840);
        assert_eq!(panel_room(dpi, work_for(dpi, 100).h as i32), 0);
    }
}

#[test]
fn only_an_open_panel_lets_the_height_change() {
    for dpi in DPIS {
        let work_h = work_for(dpi, 1000).h as i32;
        let min_w = theme::AUDIO_WINDOW_MIN_W;
        let closed = audio_outer_size(dpi, min_w, None);
        assert_eq!(track_sizes(dpi, work_h, false), (closed, closed.1));
        let (min, max_h) = track_sizes(dpi, work_h, true);
        assert_eq!(min, audio_outer_size(dpi, min_w, Some(160)));
        assert_eq!(max_h, work_h);
        // Too low for the lowest panel: one height only, the one the window is given.
        let low = work_for(dpi, 260).h as i32;
        let (min, max_h) = track_sizes(dpi, low, true);
        assert_eq!((min.1, max_h), (low, low));
    }
}

#[test]
fn the_lower_edge_resizes_only_with_the_panel_open() {
    let hit = |code, open| audio_hit(code, open);
    for (code, closed, open) in [
        (HTTOP, HTBORDER, HTBORDER),
        (HTTOPLEFT, HTLEFT, HTLEFT),
        (HTTOPRIGHT, HTRIGHT, HTRIGHT),
        (HTBOTTOM, HTBORDER, HTBOTTOM),
        (HTBOTTOMLEFT, HTLEFT, HTBOTTOMLEFT),
        (HTBOTTOMRIGHT, HTRIGHT, HTBOTTOMRIGHT),
        (HTLEFT, HTLEFT, HTLEFT),
        (HTRIGHT, HTRIGHT, HTRIGHT),
        (HTCAPTION, HTCAPTION, HTCAPTION),
        (HTCLIENT, HTCLIENT, HTCLIENT),
    ] {
        assert_eq!(
            (hit(code, false), hit(code, true)),
            (closed, open),
            "{code}"
        );
    }
}

#[test]
fn only_a_drag_of_the_lower_edge_gives_the_panel_a_new_height() {
    let drag = |edges: &[u32]| {
        let mut drag = PanelDrag::new(320);
        edges.iter().for_each(|edge| drag.sizing(*edge));
        drag
    };
    for edge in [WMSZ_BOTTOM, WMSZ_BOTTOMLEFT, WMSZ_BOTTOMRIGHT] {
        assert_eq!(dragged_panel(drag(&[edge]), 600), Some(440));
        // A drag that ends where it started.
        assert_eq!(dragged_panel(drag(&[edge]), 480), None);
    }
    // A monitor with less room, or a restored window, changes the height without a drag.
    assert_eq!(dragged_panel(drag(&[]), 300), None);
    assert_eq!(dragged_panel(drag(&[WMSZ_LEFT, WMSZ_RIGHT]), 300), None);
}

#[test]
fn a_double_click_on_the_lower_edge_of_the_open_window_is_swallowed() {
    for edge in [HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT] {
        assert!(swallows_double_click(edge, true));
        assert!(!swallows_double_click(edge, false));
    }
    for other in [HTCAPTION, HTLEFT, HTRIGHT, HTCLIENT] {
        assert!(!swallows_double_click(other, true));
    }
}

#[test]
fn a_dpi_change_puts_the_open_window_back_inside_the_work_area() {
    let work = Rect::new(0.0, 0.0, 1920.0, 1040.0);
    // Suggested by Windows with its lower part under the taskbar.
    let suggested = Rect::new(100.0, 800.0, 700.0, 250.0);
    let kept = Rect::new(100.0, 800.0, 700.0, 500.0);
    assert_eq!(
        dpi_rect(suggested, 500, work, true, false),
        Rect::new(100.0, 540.0, 700.0, 500.0)
    );
    // Not against a drag, and the closed window stays where Windows puts it.
    assert_eq!(dpi_rect(suggested, 500, work, true, true), kept);
    assert_eq!(dpi_rect(suggested, 500, work, false, false), kept);
}
