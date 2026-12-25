use super::*;
use crate::platform::test_support::media_info;
use lanterna_core::library::playlist::OpenNotice;

fn info(path: &str, preview: bool) -> MediaInfo {
    MediaInfo {
        insta360_preview: preview,
        ..media_info(path)
    }
}

#[test]
fn only_the_preview_of_the_open_file_keeps_the_session() {
    let original = info("/clips/VID_1_00_001.insv", false);
    let preview = info("/clips/VID_1_00_001.insv", true);
    assert!(is_preview_switch(Some(&original), &preview));
    // Another file, nothing open, or the original itself: a new file.
    assert!(!is_preview_switch(
        Some(&info("/clips/other.mp4", false)),
        &preview
    ));
    assert!(!is_preview_switch(None, &preview));
    assert!(!is_preview_switch(Some(&original), &original));
}

#[test]
fn a_speed_chosen_just_before_a_new_file_does_not_hide_the_speed_that_file_starts_with() {
    let bridge = Bridge::new();
    let controller = Controller::new(
        bridge.clone(),
        Some,
        Settings::default(),
        std::env::temp_dir(),
        false,
        false,
    );
    let at = |speed: f64| PlaybackState {
        speed,
        ..PlaybackState::default()
    };
    controller.set_speed(2.0);
    // Within the override window the interface keeps the user's choice over a stale report.
    bridge.push(Raw::State(at(1.0)));
    controller.drain();
    assert_eq!(controller.state().speed, 2.0);
    // A new file loads and starts at 1x: that is what is shown.
    bridge.push(Raw::Loaded(Box::new(info("/clips/next.mp4", false))));
    bridge.push(Raw::State(at(1.0)));
    controller.drain();
    assert_eq!(controller.state().speed, 1.0);
}

#[test]
fn every_request_for_a_file_voids_the_answers_still_on_their_way() {
    let controller = Controller::new(
        Bridge::new(),
        |_| None,
        Settings::default(),
        std::env::temp_dir(),
        false,
        false,
    );
    let asked = controller.bump_open_serial();
    assert_eq!(controller.open_serial(), asked);
    // An open (a drop, a recent row, the picker, another paste) moves the count.
    controller.open(PathBuf::from("/clips/a.mp4"));
    assert_ne!(controller.open_serial(), asked);
    let again = controller.bump_open_serial();
    assert_ne!(again, asked);
}

#[test]
fn a_left_out_part_of_a_request_only_informs() {
    let report = commands::open_notice(OpenNotice::AddressWithFiles);
    assert!(
        matches!(&report, Raw::OpenNotice(text) if text == "cannot open an address together with files"),
        "a notice must not be an error: that would drop the file that plays"
    );
}

/// Collects what `drain` tells the interface about a failed open or play.
fn failures_after(raw: Vec<Raw>) -> Vec<String> {
    let bridge = Bridge::new();
    let controller = Controller::new(
        bridge.clone(),
        Some,
        Settings::default(),
        std::env::temp_dir(),
        false,
        false,
    );
    let seen = Rc::new(RefCell::new(Vec::new()));
    controller.subscribe({
        let seen = seen.clone();
        move |_, update| match update {
            Update::OpenFailed {
                failure,
                address,
                message,
            } => seen
                .borrow_mut()
                .push(format!("open {failure:?} {address} {message}")),
            Update::PlayFailed { address, .. } => seen.borrow_mut().push(format!("play {address}")),
            _ => {}
        }
    });
    for r in raw {
        bridge.push(r);
    }
    controller.drain();
    let out = seen.borrow().clone();
    out
}

#[test]
fn a_relative_path_that_starts_with_address_is_a_file_failure() {
    let seen = failures_after(vec![Raw::OpenFailed {
        failure: OpenFailure::Refused,
        address: false,
        message: "cannot open address.mp4: not a file".into(),
    }]);
    assert_eq!(
        seen,
        ["open Refused false cannot open address.mp4: not a file"]
    );
}

#[test]
fn a_refused_address_is_told_apart_by_the_request_not_by_its_text() {
    let seen = failures_after(vec![Raw::OpenFailed {
        failure: OpenFailure::Refused,
        address: true,
        message: "x".into(),
    }]);
    assert_eq!(seen, ["open Refused true x"]);
}

#[test]
fn an_open_that_failed_for_another_reason_reaches_the_interface_as_a_failure() {
    let seen = failures_after(vec![Raw::OpenFailed {
        failure: lanterna_core::CoreError::Io("disk".into()).open_failure(),
        address: false,
        message: "x".into(),
    }]);
    assert_eq!(seen, ["open Failed false x"]);
}

#[test]
fn a_failure_to_play_keeps_the_address_flag() {
    let seen = failures_after(vec![
        Raw::PlayFailed {
            address: true,
            message: "x".into(),
        },
        Raw::PlayFailed {
            address: false,
            message: "y".into(),
        },
    ]);
    assert_eq!(seen, ["play true", "play false"]);
}

#[test]
fn a_model_refused_while_stepping_names_its_kind() {
    let refused = lanterna_core::CoreError::UnsupportedModel {
        feature: "Draco".into(),
    };
    assert!(matches!(
        refusal_of(&refused),
        Some(Raw::OpenFailed {
            failure: OpenFailure::UnsupportedModel { .. },
            ..
        })
    ));
    assert!(refusal_of(&lanterna_core::CoreError::Io("x".into())).is_none());
}
