use super::*;

fn ip(s: &str) -> Ipv4Addr {
    s.parse().unwrap()
}

#[test]
fn the_first_usable_subnet_is_offered() {
    let subnets = [(ip("192.168.1.5"), 24), (ip("10.0.0.2"), 8)];
    assert_eq!(pick_subnet(&subnets), (ip("192.168.1.5"), 24));
}

#[test]
fn a_prefix_too_short_or_unknown_is_skipped() {
    // No netmask known (0) or a prefix below /8 cannot scope the phones: the next one is used.
    let subnets = [(ip("192.168.1.5"), 0), (ip("10.0.0.2"), 16)];
    assert_eq!(pick_subnet(&subnets), (ip("10.0.0.2"), 16));
}

#[test]
fn without_a_usable_subnet_only_this_computer_is_allowed() {
    assert_eq!(pick_subnet(&[]), (Ipv4Addr::LOCALHOST, 8));
    assert_eq!(
        pick_subnet(&[(ip("192.168.1.5"), 4)]),
        (Ipv4Addr::LOCALHOST, 8)
    );
}

#[test]
fn the_skip_button_is_offered_as_the_phone_knows_it() {
    assert_eq!(phone_skip_of(SkipShown::Hidden), None);
    assert_eq!(
        phone_skip_of(SkipShown::Offer(ChapterKind::Intro)),
        Some(RemoteSkip::Intro)
    );
    assert_eq!(
        phone_skip_of(SkipShown::Offer(ChapterKind::Preview)),
        Some(RemoteSkip::Preview)
    );
    assert_eq!(
        phone_skip_of(SkipShown::Undo(ChapterKind::Credits)),
        Some(RemoteSkip::Undo)
    );
}

#[test]
fn behind_a_dialog_only_the_transport_and_the_sound_run() {
    for command in [
        RemoteCommand::PlayPause,
        RemoteCommand::SeekTo(3.0),
        RemoteCommand::SeekRelative(-10.0),
        RemoteCommand::Volume(10.0),
        RemoteCommand::Mute,
    ] {
        assert!(works_behind_a_dialog(command), "{command:?}");
    }
    for other in [
        RemoteCommand::Next,
        RemoteCommand::Previous,
        RemoteCommand::Fullscreen,
        RemoteCommand::Skip,
        RemoteCommand::Audio(1),
        RemoteCommand::Subtitle(None),
        RemoteCommand::CycleAudio,
        RemoteCommand::Speed(1.5),
    ] {
        assert!(!works_behind_a_dialog(other), "{other:?}");
    }
}
