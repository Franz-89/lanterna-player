//! COM apartment of the calling thread, released when the guard goes out of scope.

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{COINIT, CoInitializeEx, CoUninitialize};

/// A COM apartment entered by the calling thread. Every initialisation that succeeded (including `S_FALSE`,
/// an apartment already entered with the same model) is balanced by `CoUninitialize` on drop. The guard is
/// bound to the thread that created it: do not send it to another one.
pub struct Apartment {
    initialized: bool,
}

impl Apartment {
    /// Enters the apartment. A thread that already uses the other model is accepted: its initialisation is
    /// not ours to undo, so the guard then does nothing on drop. Any other failure is returned.
    pub fn enter(model: COINIT) -> windows::core::Result<Self> {
        // SAFETY: plain initialisation of the calling thread.
        let result = unsafe { CoInitializeEx(None, model) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(Self { initialized: false });
        }
        result.ok()?;
        Ok(Self { initialized: true })
    }

    /// Enters the apartment and carries on when that fails: the guard then does nothing on drop.
    pub fn enter_best_effort(model: COINIT) -> Self {
        // SAFETY: plain initialisation of the calling thread.
        Self {
            initialized: unsafe { CoInitializeEx(None, model) }.is_ok(),
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: balances the successful initialisation made by this guard on this thread.
            unsafe { CoUninitialize() };
        }
    }
}
