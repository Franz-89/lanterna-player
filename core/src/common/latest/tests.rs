use super::*;

#[test]
fn newest_request_wins() {
    let mut l = Latest::default();
    l.put(1);
    l.put(2);
    assert_eq!(l.take(), Some((0, 2)));
    assert_eq!(l.take(), None);
}

#[test]
fn cancel_drops_pending_and_obsoletes_running() {
    let mut l = Latest::default();
    l.put("a");
    let (gen_a, _) = l.take().unwrap();
    l.put("b");
    l.cancel();
    assert!(l.take().is_none());
    assert!(!l.is_current(gen_a));
    l.put("c");
    let (gen_c, _) = l.take().unwrap();
    assert!(l.is_current(gen_c));
    assert_eq!(l.generation(), gen_c);
    assert!(l.is_idle());
}
