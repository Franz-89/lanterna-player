//! Keeps the PC awake (not the display) while a guard lives, for example while casting.

use std::marker::PhantomData;
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

/// Keeps the PC awake (not the display) while it lives. The execution state belongs to the thread
/// that sets it, so create and drop it on the UI thread.
pub struct SleepGuard(PhantomData<*const ()>);

impl SleepGuard {
    pub fn new() -> SleepGuard {
        // SAFETY: plain call; the state is restored in `drop` on the same thread.
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        SleepGuard(PhantomData)
    }
}

impl Drop for SleepGuard {
    fn drop(&mut self) {
        // SAFETY: plain call.
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}
