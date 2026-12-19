use super::*;

#[test]
fn only_the_first_trigger_does_the_work() {
    let guard = Guard::new();
    assert!(!guard.is_ending());
    assert!(guard.begin());
    assert!(guard.is_ending());
    assert!(!guard.begin());
    assert!(!guard.begin());
}

#[test]
fn the_deadline_is_armed_once_and_finishes_or_expires_never_both() {
    let d = Deadline::new();
    assert!(!d.finish(), "not armed yet");
    assert!(!d.expire());
    assert!(d.arm());
    assert!(!d.arm());
    assert!(d.finish());
    assert!(!d.expire(), "finished in time: the process is not ended");

    let late = Deadline::new();
    assert!(late.arm());
    assert!(late.expire());
    assert!(!late.finish());
}
