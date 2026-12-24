use super::*;

fn armed(trigger: f64) -> NextEpisode {
    let mut n = NextEpisode::new(Some(trigger));
    n.set_candidate(true);
    n
}

#[test]
fn the_trigger_is_the_credits_chapter_or_the_last_fifteen_seconds() {
    let credits = SkipSegment {
        kind: ChapterKind::Credits,
        start: 1300.0,
        end: 1400.0,
    };
    let intro = SkipSegment {
        kind: ChapterKind::Intro,
        start: 60.0,
        end: 150.0,
    };
    assert_eq!(trigger_position(&[intro, credits], 1400.0), Some(1300.0));
    assert_eq!(trigger_position(&[intro], 1400.0), Some(1385.0));
    assert_eq!(trigger_position(&[], 20.0), None);
    assert_eq!(trigger_position(&[], 0.0), None);
}

/// Calls `update` every 250 ms from `from_ms` up to and including `to_ms`; the last view.
fn run(n: &mut NextEpisode, position: f64, paused: bool, from_ms: u64, to_ms: u64) -> NextView {
    let mut view = NextView::Hidden;
    let mut t = from_ms;
    while t <= to_ms {
        view = n.update(position, paused, t);
        t += 250;
    }
    view
}

#[test]
fn the_card_counts_ten_seconds_then_plays() {
    let mut n = armed(100.0);
    assert_eq!(n.update(50.0, false, 0), NextView::Hidden);
    assert_eq!(
        n.update(100.0, false, 1_000),
        NextView::Counting {
            remaining_ms: COUNTDOWN_MS
        }
    );
    assert_eq!(
        run(&mut n, 104.0, false, 1_250, 5_000),
        NextView::Counting {
            remaining_ms: 6_000
        }
    );
    assert_eq!(run(&mut n, 110.0, false, 5_250, 11_000), NextView::PlayNow);
    assert_eq!(n.update(111.0, false, 11_250), NextView::Hidden);
}

#[test]
fn pausing_holds_the_countdown() {
    let mut n = armed(100.0);
    n.update(100.0, false, 0);
    run(&mut n, 101.0, false, 250, 1_000);
    assert_eq!(
        run(&mut n, 101.0, true, 1_250, 31_000),
        NextView::Counting {
            remaining_ms: 9_000
        }
    );
    assert_eq!(
        run(&mut n, 101.0, false, 31_250, 32_000),
        NextView::Counting {
            remaining_ms: 8_000
        }
    );
}

#[test]
fn cancel_hides_the_card_for_the_rest_of_the_file() {
    let mut n = armed(100.0);
    n.update(100.0, false, 0);
    n.cancel();
    assert!(n.is_cancelled());
    assert_eq!(n.update(105.0, false, 5_000), NextView::Hidden);
    assert!(!n.file_ended());
    // Seeking back gives it another chance.
    n.update(10.0, false, 6_000);
    assert!(matches!(
        n.update(100.0, false, 7_000),
        NextView::Counting { .. }
    ));
}

#[test]
fn play_now_ends_the_card() {
    let mut n = armed(100.0);
    assert!(!n.play_now());
    n.update(100.0, false, 0);
    assert!(n.play_now());
    assert_eq!(n.update(101.0, false, 1_000), NextView::Hidden);
}

#[test]
fn nothing_shows_without_a_following_episode_or_when_off() {
    let mut n = NextEpisode::new(Some(100.0));
    assert_eq!(n.update(120.0, false, 0), NextView::Hidden);
    n.set_candidate(true);
    n.set_enabled(false);
    assert_eq!(n.update(120.0, false, 1_000), NextView::Hidden);
    n.set_enabled(true);
    assert!(matches!(
        n.update(120.0, false, 2_000),
        NextView::Counting { .. }
    ));
    n.set_enabled(false);
    assert_eq!(n.update(121.0, false, 3_000), NextView::Hidden);
    assert!(!n.file_ended());
}

#[test]
fn the_end_of_the_file_cuts_the_countdown_short() {
    let mut n = armed(100.0);
    n.update(100.0, false, 0);
    assert!(n.file_ended());
    assert!(!n.file_ended());
}

#[test]
fn a_file_without_a_trigger_never_shows_the_card() {
    let mut n = NextEpisode::new(None);
    n.set_candidate(true);
    assert_eq!(n.update(1000.0, false, 0), NextView::Hidden);
}

#[test]
fn an_early_credits_chapter_is_not_the_trigger() {
    let song = SkipSegment {
        kind: ChapterKind::Credits,
        start: 100.0,
        end: 200.0,
    };
    assert_eq!(trigger_position(&[song], 1400.0), Some(1385.0));
}

#[test]
fn a_gap_in_the_clock_counts_at_most_half_a_second() {
    let mut n = armed(100.0);
    n.update(100.0, false, 0);
    assert_eq!(
        n.update(101.0, false, 60_000),
        NextView::Counting {
            remaining_ms: COUNTDOWN_MS - 500
        }
    );
}

#[test]
fn a_hold_stops_the_countdown_clock() {
    let mut n = armed(100.0);
    n.update(100.0, false, 0);
    n.hold(30_000);
    assert_eq!(
        n.update(101.0, false, 30_250),
        NextView::Counting {
            remaining_ms: COUNTDOWN_MS - 250
        }
    );
}
