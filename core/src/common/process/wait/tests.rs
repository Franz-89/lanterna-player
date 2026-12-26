use super::*;

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn a_limit_starts_again_after_a_sleep() {
    let start = Instant::now();
    let mut countdown = Countdown::new(10 * SECOND, start);
    // Nine seconds of work, an hour with the lid closed, and nine seconds more.
    let mut now = start;
    for _ in 0..90 {
        now += SECOND / 10;
        assert!(!countdown.over(now));
    }
    now += 3600 * SECOND;
    assert!(!countdown.over(now));
    for _ in 0..90 {
        now += SECOND / 10;
        assert!(!countdown.over(now), "{:?}", now - start);
    }
    now += SECOND;
    assert!(countdown.over(now));
}

#[test]
fn slow_turns_do_not_stretch_a_limit() {
    let start = Instant::now();
    let mut countdown = Countdown::new(10 * SECOND, start);
    // As on a computer with too much to do.
    let over = (1..).find(|n| countdown.over(start + 4 * SECOND * *n));
    assert_eq!(over, Some(3));
}
