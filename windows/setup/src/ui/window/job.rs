//! The install or uninstall job that runs on a worker thread and reports back to the window.

use super::super::model::{Mode, Operation};
use super::WORK_EVENT;
use crate::{CancelHandle, Engine, Progress, is_cancelled, rolled_back};
use std::io;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) enum Event {
    Progress(Progress),
    Complete {
        result: io::Result<Option<String>>,
        unchanged: bool,
        cancelled: bool,
    },
}

pub(crate) struct Job {
    pub(crate) receiver: Receiver<Event>,
    cancel: CancelHandle,

    pub(crate) worker: JoinHandle<()>,
}

impl Job {
    pub(crate) fn start(
        hwnd: HWND,
        engine: Engine,
        mode: Mode,
        operation: Operation,
    ) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let cancel = engine.cancel_handle();
        let worker_cancel = cancel.clone();
        let handle = hwnd.0 as usize;
        let worker = thread::Builder::new()
            .name("lanterna-setup-worker".into())
            .spawn(move || {
                let send = |event| {
                    if sender.send(event).is_ok() {
                        // This is the UI window's handle. Posting never waits for the UI thread.
                        let _ = unsafe {
                            PostMessageW(
                                Some(HWND(handle as *mut _)),
                                WORK_EVENT,
                                WPARAM(0),
                                LPARAM(0),
                            )
                        };
                    }
                };
                let mut progress = |event| send(Event::Progress(event));
                let result = match (mode, operation) {
                    (Mode::Install { data, .. }, Operation::Install(options)) => {
                        log::info!("Installer language: {}.", options.language);
                        engine
                            .install_interactive(data, &options, &mut progress)
                            .map(|manifest| Some(manifest.version))
                    }
                    (Mode::Uninstall, Operation::Uninstall(options)) => engine
                        .uninstall_with_progress(options, &mut progress)
                        .map(|()| None),
                    _ => Err(io::Error::other(
                        "The setup operation did not match the selected page",
                    )),
                };
                // The engine decides, with one atomic state, whether it committed to the swap or
                // accepted the cancellation, and says so in the error.
                let committed = worker_cancel.is_committed();
                let cancelled = result.as_ref().is_err_and(is_cancelled);
                let unchanged = !committed || result.as_ref().is_err_and(rolled_back);
                if cancelled {
                    log::info!("The setup operation was cancelled before the file swap");
                } else if let Err(error) = &result {
                    log::error!("{error}");
                }
                send(Event::Complete {
                    result,
                    unchanged,
                    cancelled,
                });
            })?;
        Ok(Self {
            receiver,
            cancel,
            worker,
        })
    }

    /// True when the engine accepted the cancellation, false when it is too late.
    pub(crate) fn request_cancel(&self) -> bool {
        self.cancel.request()
    }
}
