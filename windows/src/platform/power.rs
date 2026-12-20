//! Suspending and shutting the PC down: the one place those OS calls live, behind a trait so the
//! code that decides when to call them can be tested without ever running them.

use std::io;
use std::process::Command;
use windows::Win32::System::Power::SetSuspendState;

/// What the sleep timer may do to the machine.
pub trait Power {
    /// Puts the PC to sleep.
    fn suspend(&self) -> io::Result<()>;
    /// Shuts the PC down; programs are closed normally, so unsaved work still gets asked about.
    fn shutdown(&self) -> io::Result<()>;
}

/// The real thing. Never constructed by tests.
pub struct SystemPower;

impl Power for SystemPower {
    fn suspend(&self) -> io::Result<()> {
        // SAFETY: plain call; sleep rather than hibernate, and no forcing of other programs.
        if unsafe { SetSuspendState(0, 0, 0) } != 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn shutdown(&self) -> io::Result<()> {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        Command::new(
            std::path::Path::new(&root)
                .join("System32")
                .join("shutdown.exe"),
        )
        .args(["/s", "/t", "0"])
        .spawn()
        .map(|_| ())
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use super::Power;
    use std::cell::RefCell;
    use std::io;
    use std::rc::Rc;

    /// Records the calls instead of making them.
    #[derive(Clone, Default)]
    pub(crate) struct RecordingPower(pub(crate) Rc<RefCell<Vec<&'static str>>>);

    impl Power for RecordingPower {
        fn suspend(&self) -> io::Result<()> {
            self.0.borrow_mut().push("suspend");
            Ok(())
        }

        fn shutdown(&self) -> io::Result<()> {
            self.0.borrow_mut().push("shutdown");
            Ok(())
        }
    }
}
