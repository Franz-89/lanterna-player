//! Says that a command is at work. On Windows it holds a named mutex, which the player looks for
//! before it starts its update; the other systems have nothing to say.

#[cfg(windows)]
use windows::Win32::Foundation::{CloseHandle, HANDLE};

/// Held for as long as the command works.
pub(crate) struct Running {
    #[cfg(windows)]
    mutex: Option<HANDLE>,
}

impl Running {
    /// Never fails: without the mutex the command works all the same.
    pub(crate) fn mark() -> Running {
        Running {
            #[cfg(windows)]
            mutex: {
                use windows::Win32::System::Threading::CreateMutexW;
                use windows::core::HSTRING;

                // SAFETY: the name lives until the call returns.
                unsafe {
                    CreateMutexW(
                        None,
                        false,
                        &HSTRING::from(lanterna_core::CLI_WORKING_MUTEX),
                    )
                }
                .ok()
            },
        }
    }
}

#[cfg(windows)]
impl Drop for Running {
    fn drop(&mut self) {
        if let Some(mutex) = self.mutex.take() {
            // SAFETY: the handle `mark` opened, closed once.
            let _ = unsafe { CloseHandle(mutex) };
        }
    }
}
