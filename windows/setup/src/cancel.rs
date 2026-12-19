//! Cancelling an install or uninstall, and the progress events.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

pub(crate) const IDLE: u8 = 0;

pub(crate) const CANCEL_REQUESTED: u8 = 1;

pub(crate) const COMMITTED: u8 = 2;

/// Lets another thread cancel an install or uninstall. One atomic state decides whether the
/// cancellation or the commit to the file swap came first, so they can never both succeed.
#[derive(Clone, Debug, Default)]
pub struct CancelHandle(Arc<AtomicU8>);

impl CancelHandle {
    /// Asks the operation to stop. False when it has already committed to the file swap.
    pub fn request(&self) -> bool {
        match self
            .0
            .compare_exchange(IDLE, CANCEL_REQUESTED, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) | Err(CANCEL_REQUESTED) => true,
            Err(_) => false,
        }
    }

    /// Whether the operation went past the point where it can still be cancelled.
    pub fn is_committed(&self) -> bool {
        self.0.load(Ordering::SeqCst) == COMMITTED
    }

    /// Makes an engine that already went through a swap cancellable again.
    pub(crate) fn begin(&self) {
        let _ = self
            .0
            .compare_exchange(COMMITTED, IDLE, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// The error for an accepted cancellation, which is used up so that the engine can run again.
    pub(crate) fn consume(&self) -> io::Error {
        self.0.store(IDLE, Ordering::SeqCst);
        cancelled()
    }

    pub(crate) fn is_requested(&self) -> bool {
        self.0.load(Ordering::SeqCst) == CANCEL_REQUESTED
    }

    pub(crate) fn commit(&self) -> bool {
        matches!(
            self.0
                .compare_exchange(IDLE, COMMITTED, Ordering::SeqCst, Ordering::SeqCst),
            Ok(_) | Err(COMMITTED)
        )
    }
}

/// The error of an operation that stopped because it was cancelled.
#[derive(Debug)]
pub(crate) struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The setup operation was cancelled")
    }
}

impl std::error::Error for Cancelled {}

pub(crate) fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, Cancelled)
}

/// Whether `error` says the operation was cancelled by the user.
pub fn is_cancelled(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<Cancelled>())
}

/// What an install or uninstall is doing, for a progress display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Bytes of file contents written so far, out of all of them.
    Extract { done: u64, total: u64 },
    /// A running Lanterna is being asked to close.
    ClosingApp,
    /// The file swap and publication are about to start.
    Finishing,
}

/// How long a running Lanterna gets to close before the update gives up.
pub(crate) const CLOSE_TIMEOUT: Duration = Duration::from_secs(15);

/// Extract progress is reported at most this often (about 60 times a second).
pub(crate) const PROGRESS_INTERVAL: Duration = Duration::from_millis(16);
