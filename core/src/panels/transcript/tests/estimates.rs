//! Only what shows is measured: the other rows have estimated heights, and nothing on screen moves when an
//! estimate turns into a measure.

use super::*;

/// Wider characters than the model reckons with: every estimate is short.
fn roomy(text: &str, width: f32) -> f32 {
    let per_line = (width / 10.0).floor().max(1.0) as usize;
    18.0 * text.chars().count().div_ceil(per_line).max(1) as f32
}

/// Lines of very different lengths.
fn uneven(n: usize) -> Vec<Line> {
    let mut all = lines(n);
    for (i, l) in all.iter_mut().enumerate() {
        l.text = "word ".repeat(1 + (i * 7) % 40);
        l.translation = (i % 3 == 0).then(|| "parola ".repeat(1 + i % 23));
    }
    all
}

fn drawn(lines: &[Line], current: Option<usize>) -> TranscriptPanel {
    let mut panel = TranscriptPanel::new(432.0, 320.0);
    panel.update(view(lines, current), Instant::now(), &mut roomy);
    panel
}

/// The rows on screen have the height of their words and follow one another.
fn exact(panel: &TranscriptPanel, all: &[Line]) {
    for i in panel.visible_lines() {
        let width = panel.text_rect(i).w;
        let text = roomy(&all[i].text, width);
        let translation = all[i]
            .translation
            .as_deref()
            .filter(|_| panel.translations_shown())
            .map_or(0.0, |t| 2.0 + roomy(t, width));
        assert_eq!(panel.line_rect(i).h, 12.0 + text + translation, "line {i}");
    }
}

fn first_at(panel: &TranscriptPanel) -> (usize, f32) {
    let first = panel.visible_lines().start;
    (first, panel.line_rect(first).y)
}

#[test]
fn a_first_layout_and_a_new_width_measure_only_what_shows() {
    let all = uneven(10_000);
    let now = Instant::now();
    let mut asked = 0;
    let mut count = |text: &str, width: f32| {
        asked += 1;
        roomy(text, width)
    };
    let mut panel = TranscriptPanel::new(432.0, 320.0);
    panel.update(view(&all, Some(5_000)), now, &mut count);
    assert!(asked < 60, "first layout: {asked}");
    exact(&panel, &all);
    for width in [660.0, 500.0, 900.0, 432.0] {
        asked = 0;
        let mut count = |text: &str, width: f32| {
            asked += 1;
            roomy(text, width)
        };
        panel.set_size(width, 320.0, &mut count);
        assert!(asked < 60, "width {width}: {asked}");
        assert!(shown(&panel, 5_000));
        exact(&panel, &all);
    }
    asked = 0;
    let mut count = |text: &str, width: f32| {
        asked += 1;
        roomy(text, width)
    };
    panel.forget_heights();
    panel.set_size(432.0, 320.0, &mut count);
    assert!(asked > 0 && asked < 60, "another scale: {asked}");
}

#[test]
fn a_new_width_keeps_the_line_being_read_or_played() {
    let all = uneven(2_000);
    let now = Instant::now();
    // Following: the playing line stays.
    let mut panel = drawn(&all, Some(1_000));
    let y = panel.line_rect(1_000).y;
    panel.set_size(660.0, 320.0, &mut roomy);
    assert!((panel.line_rect(1_000).y - y).abs() < 0.1);
    // Reading elsewhere: the top line stays.
    panel.scroll_by(-150.0, now);
    panel.measure_shown(&mut roomy);
    let (first, y) = first_at(&panel);
    panel.set_size(432.0, 320.0, &mut roomy);
    assert_eq!(panel.visible_lines().start, first);
    let height = panel.line_rect(first).h;
    assert!((panel.line_rect(first).y - y.max(1.0 - height)).abs() < 0.1);
    exact(&panel, &all);
}

#[test]
fn scrolling_up_through_estimated_rows_moves_by_the_distance() {
    let all = uneven(400);
    let now = Instant::now();
    let mut panel = drawn(&all, Some(200));
    let mut thumb = panel.thumb().unwrap().y;
    for step in 0.. {
        let (first, y) = first_at(&panel);
        let before = panel.thumb().unwrap().y;
        panel.scroll_by(-96.0, now);
        panel.measure_shown(&mut roomy);
        exact(&panel, &all);
        let at_top = panel.visible_lines().start == 0 && panel.line_rect(0).y.abs() < 0.1;
        let moved = panel.line_rect(first).y - y;
        if at_top {
            assert!(moved > 0.0 && moved <= 96.1, "step {step}: {moved}");
        } else {
            assert!((moved - 96.0).abs() < 0.1, "step {step}: {moved}");
        }
        thumb = panel.thumb().unwrap().y;
        assert!(thumb <= before + 0.01, "step {step}: {before} {thumb}");
        if at_top {
            break;
        }
        assert!(step < 2_000);
    }
    assert!(thumb.abs() < 0.01);
}

#[test]
fn end_and_home_are_exact() {
    let all = uneven(3_000);
    let now = Instant::now();
    let mut panel = drawn(&all, Some(0));
    let bottom = panel.list_rect().bottom();
    let at_end = |panel: &TranscriptPanel| {
        let last = panel.line_rect(2_999);
        assert!((last.bottom() - bottom).abs() < 0.1, "{last:?}");
        assert!((panel.thumb().unwrap().bottom() - bottom).abs() < 0.1);
        exact(panel, &all);
    };
    panel.key(PanelKey::End);
    panel.measure_shown(&mut roomy);
    at_end(&panel);
    panel.key(PanelKey::Home);
    panel.measure_shown(&mut roomy);
    assert!(panel.line_rect(0).y.abs() < 0.1 && panel.thumb().unwrap().y.abs() < 0.01);
    panel.scroll_by(1e9, now);
    panel.measure_shown(&mut roomy);
    at_end(&panel);
    panel.scroll_by(-1e9, now);
    panel.measure_shown(&mut roomy);
    assert!(panel.line_rect(0).y.abs() < 0.1);
    exact(&panel, &all);
    // The playing line, far off, after a pause.
    panel.update(view(&all, Some(2_500)), now, &mut roomy);
    assert!(panel.tick(now + secs(60)));
    panel.measure_shown(&mut roomy);
    assert!(shown(&panel, 2_500));
    exact(&panel, &all);
}

#[test]
fn page_and_arrow_keys_are_right_among_estimated_rows() {
    let all = uneven(3_000);
    let mut panel = drawn(&all, Some(1_500));
    panel.focus_part(Part::Line(1_500));
    for key in [
        PanelKey::Page(-1),
        PanelKey::Page(-1),
        PanelKey::Line(-1),
        PanelKey::Page(1),
        PanelKey::Line(1),
    ] {
        panel.key(key);
        panel.measure_shown(&mut roomy);
        let Part::Line(focused) = panel.focus else {
            panic!("{:?}", panel.focus)
        };
        assert!(shown(&panel, focused), "{key:?} {focused}");
        exact(&panel, &all);
        let r = panel.part_rect(panel.focus).unwrap();
        assert_eq!(panel.hit(r.x + 1.0, r.y + 1.0), Some(panel.focus));
    }
}

#[test]
fn wide_scripts_are_reckoned_wider() {
    let room = |text: &str| {
        let mut all = lines(500);
        for l in &mut all {
            l.text = text.repeat(40);
        }
        drawn(&all, None).max_scroll()
    };
    assert!(room("あ") > 1.5 * room("a"));
}

#[test]
fn none_one_and_a_row_taller_than_the_view() {
    let now = Instant::now();
    let mut panel = drawn(&[], None);
    assert!(!panel.measure_shown(&mut roomy));
    let mut all = lines(1);
    panel.update(view(&all, Some(0)), now, &mut roomy);
    assert_eq!((panel.line_rect(0).y, panel.thumb()), (0.0, None));
    all[0].text = "word ".repeat(1_000);
    panel.update(view(&all, Some(0)), now, &mut roomy);
    assert_eq!(panel.line_rect(0).y, 0.0);
    panel.scroll_by(1e9, now);
    panel.measure_shown(&mut roomy);
    assert!((panel.line_rect(0).bottom() - panel.list_rect().bottom()).abs() < 0.1);
    exact(&panel, &all);
}
