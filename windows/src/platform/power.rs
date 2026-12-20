//! Suspending and shutting the PC down: the one place those OS calls live, behind a trait so the
//! code that decides when to call them can be tested without ever running them.

use std::io;
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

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
        // The call returns only after the PC wakes: it runs on its own thread so the window keeps
        // answering. `BOOLEAN` is a byte, nonzero on success.
        std::thread::Builder::new()
            .name("lanterna-suspend".into())
            .spawn(|| {
                // SAFETY: plain call; sleep rather than hibernate, no forcing of other programs.
                if unsafe { SetSuspendState(0, 0, 0) } == 0 {
                    log::warn!("cannot suspend: {}", io::Error::last_os_error());
                }
            })
            .map(|_| ())
    }

    fn shutdown(&self) -> io::Result<()> {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        Command::new(
            std::path::Path::new(&root)
                .join("System32")
                .join("shutdown.exe"),
        )
        .args(["/s", "/t", "0"])
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        // The program returns at once; waiting reaps it.
        .and_then(|mut child| child.wait())
        .and_then(|status| {
            if status.success() {
                Ok(())
            } else {
                Err(io::Error::other(format!(
                    "shutdown.exe exited with {status}"
                )))
            }
        })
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
