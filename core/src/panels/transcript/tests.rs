use std::time::{Duration, Instant};

use super::*;
use crate::speech::install::Part as Download;
use crate::speech::run::{Fail, Phase, TFail, TPhase};
use crate::transcript::controller::Unavailable;

mod controller;
mod estimates;
mod notices;
mod random;
mod rows;
mod states;

/// A character is 7 wide and a line of text 18 tall.
fn wrapped(text: &str, width: f32) -> f32 {
    let per_line = (width / 7.0).floor().max(1.0) as usize;
    18.0 * text.chars().count().div_ceil(per_line).max(1) as f32
}

fn line(i: usize) -> Line {
    Line {
        start: i as f64 * 2.0,
        end: i as f64 * 2.0 + 1.5,
        text: format!("Phrase {i}"),
        translation: None,
    }
}

fn lines(n: usize) -> Vec<Line> {
    (0..n).map(line).collect()
}

fn view(lines: &[Line], current: Option<usize>) -> View<'_> {
    View {
        status: Status::Ready,
        translation: Translation::None,
        lines,
        current,
        translations: true,
        can_save: true,
        can_translate: true,
        can_recognise: true,
    }
}

fn panel(lines: &[Line], current: Option<usize>, now: Instant) -> TranscriptPanel {
    let mut panel = TranscriptPanel::new(432.0, 320.0);
    panel.update(view(lines, current), now, &mut wrapped);
    panel
}

fn update(panel: &mut TranscriptPanel, lines: &[Line], current: Option<usize>, now: Instant) {
    panel.update(view(lines, current), now, &mut wrapped);
}

fn shown(panel: &TranscriptPanel, index: usize) -> bool {
    let list = panel.list_rect();
    let row = panel.line_rect(index);
    row.y >= list.y - 0.01 && row.bottom() <= list.bottom() + 0.01
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

#[test]
fn rows_have_the_height_of_their_text() {
    let mut all = lines(3);
    all[1].text = "word ".repeat(40);
    let panel = panel(&all, None, Instant::now());
    let (first, long, last) = (panel.line_rect(0), panel.line_rect(1), panel.line_rect(2));
    assert_eq!(first.h, 30.0, "one line of text and the space around it");
    assert_eq!(
        panel.text_rect(1).h,
        wrapped(&all[1].text, panel.text_rect(1).w)
    );
    assert_eq!(long.h, panel.text_rect(1).h + 12.0);
    assert_eq!(long.y, first.bottom());
    assert_eq!(last.y, long.bottom());
    assert_eq!(panel.translation_rect(1), None);
}

#[test]
fn a_translation_makes_its_row_taller() {
    let now = Instant::now();
    let mut all = lines(2);
    all[0].translation = Some("Frase".into());
    let mut panel = panel(&all, None, now);
    assert_eq!(panel.line_rect(0).h, panel.line_rect(1).h + 20.0);
    let text = panel.text_rect(0);
    let translation = panel.translation_rect(0).unwrap();
    assert_eq!(translation.y, text.bottom() + 2.0);
    assert!(translation.bottom() <= panel.line_rect(0).bottom());

    let hidden = View {
        translations: false,
        ..view(&all, None)
    };
    panel.update(hidden, now, &mut wrapped);
    assert_eq!(panel.line_rect(0).h, panel.line_rect(1).h);
    assert_eq!(panel.translation_rect(0), None);
    assert!(!panel.translations_shown());
}

#[test]
fn the_footer_fits_at_the_minimum_width() {
    let mut all = lines(4);
    all[0].translation = Some("Frase".into());
    for height in [160.0, 320.0] {
        // The most buttons there can be, then the ones of an empty panel.
        for (status, translation, shown) in [
            (
                Status::Stopped { percent: 40 },
                Translation::Partial,
                &all[..],
            ),
            (Status::Empty, Translation::None, &all[..0]),
            (
                Status::Working {
                    phase: Phase::Generating,
                    percent: 34,
                },
                Translation::Working {
                    phase: TPhase::Translating,
                    percent: 100,
                },
                &all[..],
            ),
            (
                Status::Stopped { percent: 40 },
                Translation::Failed(TFail::Engine),
                &all[..],
            ),
        ] {
            let mut panel = TranscriptPanel::new(432.0, height);
            let v = View {
                status,
                translation,
                ..view(shown, None)
            };
            panel.update(v, Instant::now(), &mut wrapped);
            let rects: Vec<Rect> = panel
                .buttons()
                .map(|part| panel.part_rect(part).unwrap())
                .collect();
            assert!(!rects.is_empty());
            let message = panel.message().unwrap().1;
            for (i, r) in rects.iter().enumerate() {
                assert!(r.x >= 16.0 && r.right() <= 416.0, "{r:?}");
                assert!(r.w >= 90.0 && r.h == 32.0, "{r:?}");
                assert!(r.y >= panel.list_rect().bottom() && r.bottom() <= height);
                for other in rects[i + 1..].iter().chain([&message]) {
                    let apart = r.right() <= other.x
                        || other.right() <= r.x
                        || r.bottom() <= other.y
                        || other.bottom() <= r.y;
                    assert!(apart, "{r:?} {other:?}");
                }
            }
            assert!(message.w >= 100.0, "{message:?}");
            // A failure with a row of its own leaves one line of list.
            let least = if matches!(translation, Translation::Failed(_)) {
                32.0
            } else {
                70.0
            };
            assert!(panel.list_rect().h >= least);
        }
    }
}

#[test]
fn a_very_long_word_stays_inside() {
    let mut all = lines(1);
    all[0].text = "a".repeat(5000);
    let mut widths = Vec::new();
    let mut panel = TranscriptPanel::new(432.0, 160.0);
    panel.update(view(&all, Some(0)), Instant::now(), &mut |text, width| {
        widths.push(width);
        wrapped(text, width)
    });
    let text = panel.text_rect(0);
    assert_eq!(widths, [text.w]);
    assert!(text.x >= 16.0 && text.right() <= 416.0, "{text:?}");
    assert_eq!(panel.visible_lines(), 0..1);
    assert_eq!(
        panel.scroll(),
        0.0,
        "a row taller than the list shows its top"
    );
    assert_eq!(panel.part_rect(Part::Line(0)), Some(panel.list_rect()));
    assert!(panel.max_scroll() > 0.0);
}

#[test]
fn the_press_of_a_screen_reader_leaves_the_keys_where_they_are() {
    let mut panel = panel(&lines(5), Some(0), Instant::now());
    for ring in [true, false] {
        panel.focus_visible = ring;
        assert_eq!(panel.invoke(Part::Line(2)), Outcome::Seek(4.0));
        assert_eq!(panel.focus_visible, ring);
    }
}

#[test]
fn a_click_seeks_to_the_start_of_the_line() {
    let mut panel = panel(&lines(5), Some(0), Instant::now());
    let row = panel.line_rect(2);
    let (x, y) = row.center();
    assert_eq!(panel.hit(x, y), Some(Part::Line(2)));
    assert_eq!(panel.click(Part::Line(2)), Outcome::Seek(4.0));
    assert!(!panel.focus_visible);
    assert_eq!(panel.click(Part::Line(9)), Outcome::None);
    assert_eq!(panel.click(Part::Copy), Outcome::Do(Part::Copy));
    assert_eq!(panel.click(Part::Stop), Outcome::None, "not there");
    let (x, y) = panel.part_rect(Part::Save).unwrap().center();
    assert_eq!(panel.hit(x, y), Some(Part::Save));
    assert_eq!(panel.hit(8.0, 8.0), None, "beside the list");
    assert_eq!(panel.hit(f32::NAN, 8.0), None);
}

#[test]
fn a_click_on_a_line_resumes_following_without_jumping_back() {
    let now = Instant::now();
    let all = lines(60);
    let mut panel = panel(&all, Some(0), now);
    panel.scroll_by(600.0, now, &mut wrapped);
    assert_eq!(panel.click(Part::Line(25)), Outcome::Seek(50.0));
    assert!(!panel.paused());
    update(&mut panel, &all, Some(0), now);
    assert_eq!(panel.scroll(), 600.0, "the seek has not happened yet");
    update(&mut panel, &all, Some(50), now);
    assert!(shown(&panel, 50));
}

#[test]
fn the_current_line_is_kept_in_view() {
    let now = Instant::now();
    let all = lines(100);
    let mut panel = panel(&all, Some(0), now);
    for current in [1, 2, 7, 8, 9, 40, 99, 3] {
        update(&mut panel, &all, Some(current), now);
        assert!(shown(&panel, current), "line {current}");
        assert!(panel.visible_lines().contains(&current));
    }
    update(&mut panel, &all, Some(50), now);
    let above = panel.line_rect(50).y;
    assert!(above > 0.0 && above < panel.list_rect().h / 2.0, "{above}");
    // A line that already shows does not move the list.
    let scroll = panel.scroll();
    update(&mut panel, &all, Some(51), now);
    assert_eq!(panel.scroll(), scroll);
    // A smaller panel still shows it.
    panel.set_size(432.0, 160.0, &mut wrapped);
    assert!(shown(&panel, 51));
    update(&mut panel, &all, Some(1000), now);
    assert_eq!(panel.current(), None);
}

#[test]
fn scrolling_pauses_following_for_five_seconds() {
    let now = Instant::now();
    let all = lines(100);
    let mut panel = panel(&all, Some(0), now);
    panel.scroll_by(900.0, now, &mut wrapped);
    assert_eq!(panel.scroll(), 900.0);
    assert_eq!(panel.next_tick(), Some(now + secs(5)));
    panel.scroll_by(30.0, now + secs(2), &mut wrapped);
    update(&mut panel, &all, Some(1), now + secs(6));
    assert_eq!(panel.scroll(), 930.0);
    assert!(!panel.tick(now + secs(6), &mut wrapped));
    assert!(panel.tick(now + secs(7), &mut wrapped));
    assert!(shown(&panel, 1));
    assert!(!panel.paused() && !panel.tick(now + secs(8), &mut wrapped));

    // An update that comes after the pause follows by itself.
    panel.scroll_by(900.0, now, &mut wrapped);
    update(&mut panel, &all, Some(1), now + secs(5));
    assert!(shown(&panel, 1));

    panel.scroll_by(f32::NAN, now, &mut wrapped);
    assert!(!panel.paused());
}

#[test]
fn redone_lines_do_not_move_what_is_read() {
    let now = Instant::now();
    let mut all = lines(100);
    let mut panel = panel(&all, Some(0), now);
    panel.scroll_by(40.0 * 30.0 + 7.0, now, &mut wrapped);
    let y = panel.line_rect(40).y;
    assert_eq!(panel.visible_lines().start, 40);

    // The first lines are redone, cut in another way and longer.
    let redone: Vec<Line> = (0..25)
        .map(|i| Line {
            start: i as f64 * 0.8,
            end: i as f64 * 0.8 + 0.7,
            text: "again ".repeat(20),
            translation: None,
        })
        .chain(all.drain(10..))
        .collect();
    update(&mut panel, &redone, Some(0), now);
    let now_at = redone.iter().position(|l| l.start == 80.0).unwrap();
    assert_eq!(panel.visible_lines().start, now_at);
    assert_eq!(panel.line_rect(now_at).y, y);

    // Translations arrive above, then the line being read is redone a little later.
    let mut translated = redone.clone();
    for l in &mut translated[..now_at] {
        l.translation = Some("Ancora".into());
    }
    translated[now_at].start += 0.3;
    update(&mut panel, &translated, Some(0), now);
    assert_eq!(panel.visible_lines().start, now_at);
    assert_eq!(panel.line_rect(now_at).y, y);

    // Fewer lines than before.
    update(&mut panel, &translated[..3], None, now);
    assert_eq!(panel.visible_lines(), 0..3);
    update(&mut panel, &[], None, now);
    assert_eq!(panel.scroll(), 0.0);
    assert_eq!(panel.visible_lines(), 0..0);
}

#[test]
fn lines_added_before_what_plays_leave_it_in_place() {
    let now = Instant::now();
    let all = lines(100);
    let mut panel = panel(&all[50..], Some(2), now);
    let y = panel.line_rect(2).y;
    update(&mut panel, &all, Some(52), now);
    assert_eq!(panel.line_rect(52).y, y);
}

#[test]
fn keys_reach_every_button_and_line() {
    let now = Instant::now();
    let mut all = lines(30);
    all[0].translation = Some("Frase".into());
    let mut panel = TranscriptPanel::new(432.0, 160.0);
    let v = View {
        status: Status::Stopped { percent: 40 },
        translation: Translation::Partial,
        ..view(&all, Some(2))
    };
    panel.update(v, now, &mut wrapped);
    let tab = PanelKey::Tab { backwards: false };
    let back = PanelKey::Tab { backwards: true };

    assert_eq!(
        panel.key(PanelKey::Activate, &mut wrapped),
        Outcome::None,
        "no ring yet"
    );
    let mut seen = Vec::new();
    for _ in 0..7 {
        panel.key(tab, &mut wrapped);
        assert!(panel.focus_visible);
        seen.push(panel.focus);
    }
    use Part::{Copy, Language, Save, ShowTranslations, Start, Translate};
    assert_eq!(
        seen,
        [
            Part::Line(2),
            Language,
            Start,
            Translate,
            ShowTranslations,
            Copy,
            Save
        ]
    );
    for part in seen.iter().skip(1) {
        panel.focus_part(*part, &mut wrapped);
        assert_eq!(
            panel.key(PanelKey::Activate, &mut wrapped),
            Outcome::Do(*part)
        );
    }
    panel.focus_part(Part::Line(2), &mut wrapped);
    panel.key(back, &mut wrapped);
    assert_eq!(panel.focus, Save);

    panel.key(PanelKey::Home, &mut wrapped);
    assert_eq!(panel.focus, Part::Line(0));
    for i in 1..30 {
        panel.key(PanelKey::Line(1), &mut wrapped);
        assert_eq!(panel.focus, Part::Line(i));
        assert!(shown(&panel, i));
    }
    panel.key(PanelKey::Line(1), &mut wrapped);
    assert_eq!(panel.focus, Part::Line(29), "the end holds");
    assert_eq!(
        panel.key(PanelKey::Activate, &mut wrapped),
        Outcome::Seek(58.0)
    );
    panel.key(PanelKey::Page(-1), &mut wrapped);
    let Part::Line(paged) = panel.focus else {
        panic!("{:?}", panel.focus)
    };
    assert!(paged < 29 && paged > 20, "{paged}");
    panel.key(PanelKey::End, &mut wrapped);
    assert_eq!(panel.focus, Part::Line(29));
    assert_eq!(panel.key(PanelKey::Escape, &mut wrapped), Outcome::Close);

    // The list does not leave the line being read for the playing one until the pause ends.
    assert!(panel.paused());
    panel.update(view(&all, Some(2)), now, &mut wrapped);
    assert!(shown(&panel, 29));
    assert!(panel.tick(now + secs(5), &mut wrapped));
    assert!(shown(&panel, 2));
}

#[test]
fn tab_leaves_the_panel_after_its_last_stop_and_before_its_first() {
    let now = Instant::now();
    let all = lines(3);
    let mut panel = TranscriptPanel::new(432.0, 320.0);
    let v = View {
        status: Status::Ready,
        can_save: true,
        ..view(&all, Some(0))
    };
    panel.update(v, now, &mut wrapped);
    let tab = PanelKey::Tab { backwards: false };
    assert!(!panel.tab_leaves(false), "Tab enters first");
    assert!(!panel.tab_leaves(true));
    panel.key(tab, &mut wrapped);
    assert_eq!(panel.focus, Part::Line(0));
    assert!(panel.tab_leaves(true));
    assert!(!panel.tab_leaves(false));
    while panel.focus != Part::Save {
        panel.key(tab, &mut wrapped);
    }
    assert!(panel.tab_leaves(false));
    assert!(!panel.tab_leaves(true));
}

#[test]
fn keys_reach_the_language_and_both_stops() {
    let now = Instant::now();
    use Part::{Copy, Language, ShowTranslations, Start, Stop, StopTranslation};
    let mut all = lines(3);
    all[0].translation = Some("Frase".into());
    let mut panel = TranscriptPanel::new(432.0, 160.0);
    let tour = |panel: &mut TranscriptPanel, steps: usize| -> Vec<Part> {
        (0..steps)
            .map(|_| {
                panel.key(PanelKey::Tab { backwards: false }, &mut wrapped);
                if let Part::Line(_) = panel.focus {
                    return panel.focus;
                }
                assert_eq!(
                    panel.key(PanelKey::Activate, &mut wrapped),
                    Outcome::Do(panel.focus),
                    "{:?}",
                    panel.focus
                );
                panel.focus
            })
            .collect()
    };
    let empty = View {
        status: Status::Empty,
        ..view(&[], None)
    };
    panel.update(empty, now, &mut wrapped);
    assert_eq!(tour(&mut panel, 3), [Language, Start, Language]);

    let working = View {
        status: Status::Working {
            phase: Phase::Generating,
            percent: 34,
        },
        translation: Translation::Working {
            phase: TPhase::Translating,
            percent: 7,
        },
        can_save: false,
        ..view(&all, Some(0))
    };
    panel.new_file();
    panel.update(working, now, &mut wrapped);
    assert_eq!(
        tour(&mut panel, 6),
        [
            Part::Line(0),
            Stop,
            StopTranslation,
            ShowTranslations,
            Copy,
            Part::Line(0)
        ]
    );
}

#[test]
fn lines_inserted_before_keep_the_focus_and_drop_a_press() {
    let now = Instant::now();
    let all = lines(30);
    let mut panel = panel(&all[3..], None, now);
    assert!(panel.focus_part(Part::Line(10), &mut wrapped));
    panel.pressed = Some(Part::Line(10));
    panel.hot = Some(Part::Line(10));
    update(&mut panel, &all, None, now);
    assert_eq!(panel.focus, Part::Line(13), "the same phrase");
    assert_eq!(panel.pressed, None, "a release must not seek elsewhere");
    assert_eq!(panel.hot, None);
    assert_eq!(
        panel.key(PanelKey::Activate, &mut wrapped),
        Outcome::Seek(26.0)
    );

    // Lines added after it change nothing.
    let mut more = all.clone();
    more.push(line(30));
    panel.pressed = Some(Part::Line(13));
    update(&mut panel, &more, None, now);
    assert_eq!(panel.pressed, Some(Part::Line(13)));
}

#[test]
fn a_row_that_shrinks_stays_the_first() {
    let now = Instant::now();
    let mut all = lines(30);
    for l in &mut all {
        l.translation = Some("word ".repeat(40));
    }
    let mut panel = panel(&all, None, now);
    let row = panel.line_rect(0).h;
    panel.scroll_by(4.0 * row - 3.0, now, &mut wrapped);
    assert_eq!(panel.visible_lines().start, 3);
    let hidden = View {
        translations: false,
        ..view(&all, None)
    };
    panel.update(hidden, now, &mut wrapped);
    assert_eq!(panel.visible_lines().start, 3);
}

#[test]
fn only_the_lines_that_change_are_touched() {
    let now = Instant::now();
    let mut all = lines(10_000);
    let mut panel = TranscriptPanel::new(432.0, 320.0);
    panel.update(view(&all, Some(0)), now, &mut wrapped);
    assert_eq!(panel.touched(), 10_000);
    for current in 0..100 {
        panel.update(view(&all, Some(current * 100)), now, &mut wrapped);
    }
    assert_eq!(panel.touched(), 10_000, "no line changed");
    all[20].translation = Some("Frase".into());
    all[5000].text = "word ".repeat(40);
    panel.update(view(&all, Some(5)), now, &mut wrapped);
    assert_eq!(panel.touched(), 10_002);
    all.extend((10_000..10_010).map(line));
    panel.update(view(&all, Some(5)), now, &mut wrapped);
    assert_eq!(panel.touched(), 10_012);
    all.truncate(9_000);
    panel.update(view(&all, Some(5)), now, &mut wrapped);
    assert_eq!(panel.touched(), 10_012);
    // The tops still add up.
    let total: f32 = (0..9_000).map(|i| panel.line_rect(i).h).sum();
    assert_eq!(panel.max_scroll(), total - panel.list_rect().h);
}

#[test]
fn the_focus_takes_the_button_that_replaces_its_own() {
    let now = Instant::now();
    let mut panel = TranscriptPanel::new(432.0, 160.0);
    let empty = |status| View {
        status,
        ..view(&[], None)
    };
    panel.update(empty(Status::Empty), now, &mut wrapped);
    assert!(panel.focus_part(Part::Start, &mut wrapped));
    panel.pressed = Some(Part::Start);
    let working = Status::Working {
        phase: Phase::Preparing,
        percent: 0,
    };
    panel.update(empty(working), now, &mut wrapped);
    assert_eq!(panel.focus, Part::Stop);
    assert_eq!(
        panel.pressed, None,
        "a release must not stop what it started"
    );
    panel.key(PanelKey::Line(1), &mut wrapped);
    panel.key(PanelKey::End, &mut wrapped);
    assert_eq!(panel.focus, Part::Stop, "no lines to go to");
}

#[test]
fn ten_thousand_lines_are_measured_once() {
    let now = Instant::now();
    let mut all = lines(10_000);
    let mut measured = std::collections::HashMap::new();
    let mut count = |text: &str, width: f32| {
        *measured.entry(text.to_owned()).or_insert(0) += 1;
        wrapped(text, width)
    };
    let mut panel = TranscriptPanel::new(432.0, 320.0);
    for current in 0..100 {
        panel.update(view(&all, Some(current * 100)), now, &mut count);
        assert!(shown(&panel, current * 100));
    }
    panel.set_size(432.0, 500.0, &mut count);
    all.extend((10_000..10_010).map(line));
    panel.update(view(&all, Some(5)), now, &mut count);
    // A line that changes in the middle costs only its own text.
    all[20].text = "Changed".into();
    panel.update(view(&all, Some(5)), now, &mut count);
    assert!(measured.len() < 5_000, "only what was near the view");
    assert!(measured.values().all(|times| *times == 1));
}

#[test]
fn another_width_or_font_measures_again() {
    let now = Instant::now();
    let all = lines(3);
    let mut asked = 0;
    let mut count = |text: &str, width: f32| {
        asked += 1;
        wrapped(text, width)
    };
    let mut panel = TranscriptPanel::new(432.0, 320.0);
    panel.update(view(&all, None), now, &mut count);
    panel.set_size(660.0, 320.0, &mut count);
    panel.forget_heights(&mut count);
    panel.update(view(&all, None), now, &mut count);
    panel.forget_heights(&mut count);
    panel.set_size(660.0, 320.0, &mut count);
    assert_eq!(asked, 12);
}

#[test]
fn odd_sizes_and_indices_are_harmless() {
    let now = Instant::now();
    let mut all = lines(40);
    for (i, l) in all.iter_mut().enumerate() {
        l.translation = Some(format!("Frase {i}"));
    }
    for (w, h) in [
        (f32::NAN, f32::INFINITY),
        (-5.0, -5.0),
        (0.0, 0.0),
        (1e30, 1e30),
    ] {
        for height in [f32::NAN, f32::INFINITY, -1.0, 1e30] {
            let mut panel = TranscriptPanel::new(w, h);
            panel.update(view(&all, Some(usize::MAX)), now, &mut |_, _| height);
            panel.update(view(&all, Some(39)), now, &mut |_, _| height);
            panel.scroll_by(f32::INFINITY, now, &mut wrapped);
            panel.scroll_by(1e30, now, &mut wrapped);
            panel.set_size(w, h, &mut |_, _| height);
            assert!(panel.scroll().is_finite() && panel.max_scroll().is_finite());
            assert!(panel.line_rect(39).y.is_finite());
            panel.key(PanelKey::Page(isize::MAX / 2), &mut wrapped);
            panel.key(PanelKey::Line(isize::MIN), &mut wrapped);
            panel.hit(1.0, 1.0);
        }
    }
    let mut panel = TranscriptPanel::new(432.0, 160.0);
    assert_eq!(panel.line_rect(0).h, 0.0);
    assert_eq!(panel.click(Part::Line(0)), Outcome::None);
    assert_eq!(panel.key(PanelKey::Page(1), &mut wrapped), Outcome::None);
    assert!(!panel.focus_part(Part::Line(3), &mut wrapped));
    assert_eq!(panel.part_rect(Part::Line(3)), None);
    assert_eq!(panel.thumb(), None);
}

#[test]
fn the_thumb_and_the_described_lines_follow_the_scroll() {
    let now = Instant::now();
    let all = lines(1000);
    let mut panel = panel(&all, Some(0), now);
    let top = panel.thumb().unwrap();
    assert_eq!((top.y, top.h), (0.0, 12.0));
    panel.scroll_by(panel.max_scroll(), now, &mut wrapped);
    let end = panel.thumb().unwrap();
    assert!((end.bottom() - panel.list_rect().bottom()).abs() < 0.01);
    let described = panel.described_lines(2);
    assert!(described.len() < 20 && described.contains(&0) && described.contains(&999));
}
