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
        n.update(104.0, false, 5_000),
        NextView::Counting {
            remaining_ms: 6_000
        }
    );
    assert_eq!(n.update(110.0, false, 11_000), NextView::PlayNow);
    assert_eq!(n.update(111.0, false, 12_000), NextView::Hidden);
}

#[test]
fn pausing_holds_the_countdown() {
    let mut n = armed(100.0);
    n.update(100.0, false, 0);
    n.update(101.0, false, 1_000);
    assert_eq!(
        n.update(101.0, true, 31_000),
        NextView::Counting {
            remaining_ms: 9_000
        }
    );
    assert_eq!(
        n.update(101.0, false, 32_000),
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
