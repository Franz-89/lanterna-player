#![allow(unsafe_code)]

use windows::Win32::Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows::Win32::System::Console::{GetStdHandle, STD_OUTPUT_HANDLE};

use super::keep_standard_handles;

#[test]
fn the_player_is_not_handed_the_pipe_of_the_command() {
    // SAFETY: the calls take the handle of this process and write only into `flags`.
    unsafe {
        let Ok(output) = GetStdHandle(STD_OUTPUT_HANDLE) else {
            return;
        };
        if SetHandleInformation(output, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT).is_err() {
            return;
        }
        keep_standard_handles();
        let mut flags = 0;
        GetHandleInformation(output, &mut flags).unwrap();
        assert_eq!(flags & HANDLE_FLAG_INHERIT.0, 0);
    }
}
