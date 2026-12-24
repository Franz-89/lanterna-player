//! The graph of the curves.

use super::*;
use crate::image::edit::MAX_POINTS;

fn curves() -> Bench {
    let mut b = Bench::new();
    b.press(PartId::TabCurves);
    b
}

#[test]
fn a_click_adds_a_point_and_the_same_press_drags_it() {
    let mut b = curves();
    let (x, y) = b.in_graph(0.5, 0.5);
    b.down(x, y);
    let (x, y) = b.in_graph(0.4, 0.7);
    b.to(x, y);
    b.up(x, y);
    assert_eq!(b.steps(), 1);
    let graph = b.graph();
    assert_eq!(graph.points.len(), 3);
    let (px, py) = graph.points[1];
    assert!((px - 0.4).abs() < 1e-3 && (py - 0.7).abs() < 1e-3);
    assert_eq!(graph.selected, Some(1));
    assert_eq!(graph.curves.len(), 1);
    assert!(graph.curves[0].line.len() > 50);
}

#[test]
fn the_ends_move_and_are_never_removed() {
    let mut b = curves();
    let (x, y) = b.in_graph(0.0, 0.0);
    b.down(x, y);
    let (x, y) = b.in_graph(-0.9, 0.3);
    b.to(x, y);
    b.up(x, y);
    assert_eq!(b.a().master.points.len(), 2);
    assert!((b.a().master.points[0].1 - 0.3).abs() < 1e-3);
    assert_eq!(b.graph().selected, Some(0));
    assert!(!b.part(PartId::RemovePoint).enabled);
    b.panel.focus_part(PartId::Graph);
    assert!(b.key(EditKey::Delete).is_empty());
}

#[test]
fn a_point_dragged_out_goes_and_comes_back() {
    let mut b = curves();
    let (x, y) = b.in_graph(0.5, 0.8);
    b.down(x, y);
    b.up(x, y);
    b.down(x, y);
    b.to(x, y - 200.0);
    assert_eq!(b.a().master.points.len(), 2);
    b.to(x, y);
    assert_eq!(b.a().master.points.len(), 3, "back in the graph");
    b.to(x, y - 200.0);
    b.up(x, y - 200.0);
    assert_eq!(b.a().master.points.len(), 2);
    assert_eq!(b.graph().selected, None);
    assert_eq!(b.steps(), 2);
}

#[test]
fn a_double_click_removes_a_point_but_not_the_one_it_made() {
    let mut b = curves();
    let (x, y) = b.in_graph(0.5, 0.8);
    for points in [3, 2] {
        b.down(x, y);
        b.up(x, y);
        let out = b.panel.double_click(x, y);
        b.run(out);
        b.up(x, y);
        assert_eq!(b.a().master.points.len(), points);
    }
    assert_eq!(b.steps(), 2);
}

#[test]
fn a_curve_takes_no_more_points_than_it_can() {
    let mut b = curves();
    b.panel.focus_part(PartId::Graph);
    for _ in 0..20 {
        b.key(EditKey::Enter);
    }
    assert_eq!(b.a().master.points.len(), MAX_POINTS);
    assert!(b.a().master.points.windows(2).all(|p| p[0].0 < p[1].0));
    let (x, y) = b.in_graph(0.5, 0.05);
    b.down(x, y);
    b.up(x, y);
    assert_eq!(b.a().master.points.len(), MAX_POINTS);
    // The points lie on the straight line, so they change nothing.
    b.press(PartId::ChannelRed);
    assert!(!b.part(PartId::ResetCurve).enabled);
    b.press(PartId::ChannelAll);
    b.key(EditKey::Home);
    b.key(EditKey::PageUp);
    b.press(PartId::ResetCurve);
    assert_eq!(b.a().master, Curve::default());
    assert!(!b.part(PartId::ResetCurve).enabled);
}

#[test]
fn the_keyboard_selects_moves_and_removes() {
    set_language("en");
    let mut b = curves();
    b.panel.focus_part(PartId::Graph);
    assert!(b.part(PartId::Graph).value.starts_with("2 "));
    b.key(EditKey::Enter);
    assert_eq!(b.graph().selected, Some(1));
    for _ in 0..5 {
        b.key(EditKey::Up);
    }
    b.key(EditKey::PageUp);
    b.settle();
    assert!((b.a().master.points[1].1 - 0.65).abs() < 1e-3);
    assert_eq!(b.steps(), 2, "the point, then the run");
    let value = b.part(PartId::Graph).value;
    assert!(value.contains("128") && value.contains("166"), "{value}");
    b.key(EditKey::Space);
    assert_eq!(b.graph().selected, Some(2));
    b.key(EditKey::Space);
    assert_eq!(b.graph().selected, Some(0));
    b.key(EditKey::Space);
    b.key(EditKey::Delete);
    assert!(b.a().master.is_identity());
}

#[test]
fn each_channel_has_its_curve_and_the_changed_ones_stay_in_sight() {
    let mut b = curves();
    b.press(PartId::ChannelRed);
    b.panel.focus_part(PartId::Graph);
    b.key(EditKey::Enter);
    b.key(EditKey::PageUp);
    b.settle();
    assert!(b.a().master.is_identity() && !b.a().red.is_identity());
    b.press(PartId::ChannelBlue);
    let graph = b.graph();
    let channels: Vec<Channel> = graph.curves.iter().map(|c| c.channel).collect();
    assert_eq!(
        channels,
        [Channel::Red, Channel::Blue],
        "the edited one last"
    );
    assert_eq!(graph.selected, None);
}

#[test]
fn the_histogram_is_drawn_without_the_clipped_ends() {
    let mut b = curves();
    assert!(b.graph().histogram.is_empty());
    let mut bins = [[0; 256]; 4];
    bins[3][0] = 1_000_000;
    bins[3][100] = 50;
    bins[3][200] = 100;
    b.panel.set_histogram(Some(Arc::new(Histogram { bins })));
    let bars = b.graph().histogram;
    assert_eq!(bars.len(), 128);
    assert_eq!((bars[0], bars[50], bars[100]), (1.0, 0.5, 1.0));
    b.press(PartId::ChannelGreen);
    assert!(b.graph().histogram.iter().all(|bar| *bar == 0.0));
}
