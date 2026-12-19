use super::*;

#[test]
fn video_holds_idle_and_suspend() {
    assert_eq!(wanted_flags(true, true), Some(Flags::IDLE | Flags::SUSPEND));
}

#[test]
fn audio_only_holds_suspend_only() {
    assert_eq!(wanted_flags(true, false), Some(Flags::SUSPEND));
}

#[test]
fn paused_or_empty_holds_nothing() {
    assert_eq!(wanted_flags(false, true), None);
    assert_eq!(wanted_flags(false, false), None);
}
