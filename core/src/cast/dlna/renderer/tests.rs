use super::*;

#[test]
fn transport_state_mapping() {
    assert_eq!(TransportState::parse("PLAYING"), TransportState::Playing);
    assert_eq!(TransportState::parse(" playing "), TransportState::Playing);
    assert_eq!(
        TransportState::parse("PAUSED_PLAYBACK"),
        TransportState::Paused
    );
    assert_eq!(TransportState::parse("STOPPED"), TransportState::Stopped);
    assert_eq!(
        TransportState::parse("TRANSITIONING"),
        TransportState::Transitioning
    );
    assert_eq!(
        TransportState::parse("LG_TRANSITIONING"),
        TransportState::Transitioning
    );
    assert_eq!(
        TransportState::parse("NO_MEDIA_PRESENT"),
        TransportState::NoMedia
    );
    assert_eq!(
        TransportState::parse("RECORDING"),
        TransportState::Other("RECORDING".into())
    );
}
