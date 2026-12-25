use super::sleep::{power_choice, run_power};
use crate::platform::power::fake::RecordingPower;
use lanterna_core::media::sleep::{PowerChoice, SleepAction};

#[test]
fn the_buttons_of_the_countdown_dialog_map_to_the_choices() {
    assert_eq!(power_choice(Some(1)), PowerChoice::Now);
    assert_eq!(power_choice(Some(0)), PowerChoice::Cancel);
    assert_eq!(power_choice(None), PowerChoice::Closed, "Esc");
}

#[test]
fn only_suspend_and_shutdown_call_the_system() {
    let power = RecordingPower::default();
    for action in SleepAction::ALL {
        run_power(&power, action).unwrap();
    }
    assert_eq!(*power.0.borrow(), ["suspend", "shutdown"]);
}
