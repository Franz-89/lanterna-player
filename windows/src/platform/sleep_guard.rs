//! Keeps the PC awake while a guard lives: the system only (casting, music) or the system and the
//! display (video playing). Same rule as the Linux inhibitor.

use std::cell::Cell;
use std::marker::PhantomData;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, EXECUTION_STATE,
    SetThreadExecutionState,
};

/// What a guard holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// The PC does not sleep; the screen may still turn off.
    System,
    /// Neither the PC sleeps nor the screen turns off.
    Display,
}

/// What to hold while a file plays: video holds the display, audio only the system, nothing when
/// paused, stopped or at the end.
pub fn hold_for(playing: bool, has_video: bool) -> Option<Hold> {
    match (playing, has_video) {
        (false, _) => None,
        (true, true) => Some(Hold::Display),
        (true, false) => Some(Hold::System),
    }
}

thread_local! {
    /// Live guards of this thread: (system, display). The execution state belongs to the thread, so
    /// the sum of all guards is what is applied, whichever one is created or dropped last.
    static HELD: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

/// The execution state for `system` guards and `display` guards alive.
fn state_for(system: u32, display: u32) -> EXECUTION_STATE {
    if display > 0 {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else if system > 0 {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED
    } else {
        ES_CONTINUOUS
    }
}

fn change(hold: Hold, add: bool) {
    let (mut system, mut display) = HELD.get();
    let slot = match hold {
        Hold::System => &mut system,
        Hold::Display => &mut display,
    };
    *slot = if add {
        *slot + 1
    } else {
        slot.saturating_sub(1)
    };
    HELD.set((system, display));
    // SAFETY: plain call on this thread.
    unsafe {
        SetThreadExecutionState(state_for(system, display));
    }
}

/// Keeps the PC awake while it lives. The execution state belongs to the thread that sets it, so
/// create and drop it on the UI thread.
pub struct SleepGuard {
    hold: Hold,
    _thread: PhantomData<*const ()>,
}

impl SleepGuard {
    pub fn new(hold: Hold) -> SleepGuard {
        change(hold, true);
        SleepGuard {
            hold,
            _thread: PhantomData,
        }
    }

    pub fn hold(&self) -> Hold {
        self.hold
    }
}

impl Drop for SleepGuard {
    fn drop(&mut self) {
        change(self.hold, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_holds_the_display_audio_only_the_system_pause_nothing() {
        assert_eq!(hold_for(true, true), Some(Hold::Display));
        assert_eq!(hold_for(true, false), Some(Hold::System));
        assert_eq!(hold_for(false, true), None);
        assert_eq!(hold_for(false, false), None);
    }

    #[test]
    fn the_state_is_the_union_of_the_live_guards() {
        assert_eq!(state_for(0, 0), ES_CONTINUOUS);
        assert_eq!(state_for(1, 0), ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        assert_eq!(
            state_for(1, 1),
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
        );
        assert_eq!(
            state_for(0, 2),
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
        );
    }
}
