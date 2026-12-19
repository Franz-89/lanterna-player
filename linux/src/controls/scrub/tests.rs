use super::*;

#[test]
fn accepts_one_call_per_interval() {
    let mut t = Throttle::new(Duration::from_millis(50));
    let t0 = Instant::now();
    assert!(t.allow(t0));
    assert!(!t.allow(t0 + Duration::from_millis(10)));
    assert_eq!(
        t.remaining(t0 + Duration::from_millis(10)),
        Duration::from_millis(40)
    );
    assert!(t.allow(t0 + Duration::from_millis(50)));
    t.reset();
    assert!(t.allow(t0 + Duration::from_millis(51)));
}
