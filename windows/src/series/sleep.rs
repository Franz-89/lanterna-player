//! The question before suspend or shutdown: its dialog thread, the answer, and the system calls.

use crate::app::App;
use crate::dialogs::{self, Buttons};
use crate::input::text_of;
use crate::platform::power::Power;
use crate::video::engine::CoreEvent;
use lanterna_core::media::series_session::power_question;
use lanterna_core::media::sleep::{PowerAnswer, PowerChoice, SleepAction, read_power_answer};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::HWND;

/// The dialog on screen.
pub(super) struct PowerDialog {
    /// Tells the answer of this dialog from a late one of an earlier dialog.
    id: u64,
    /// Closes the dialog.
    stop: Arc<AtomicBool>,
}

/// Which button of the countdown dialog was pressed (0 Cancel, 1 Do it now); `None` for Esc or a
/// dialog closed without one.
pub(crate) fn power_choice(chosen: Option<usize>) -> PowerChoice {
    match chosen {
        Some(1) => PowerChoice::Now,
        Some(_) => PowerChoice::Cancel,
        None => PowerChoice::Closed,
    }
}

/// Carries out an action that stops the PC.
pub(crate) fn run_power(power: &dyn Power, action: SleepAction) -> io::Result<()> {
    match action {
        SleepAction::Suspend => power.suspend(),
        SleepAction::Shutdown => power.shutdown(),
        SleepAction::Pause | SleepAction::Close => Ok(()),
    }
}

impl App {
    /// Shows the question on its own thread. Its answer, read the moment it closes, comes back as an event.
    pub(super) fn ask_power(&mut self, id: u64, action: SleepAction, seconds: u32) {
        let stop = Arc::new(AtomicBool::new(false));
        let owner = self.hwnd.0 as isize;
        let events = Arc::clone(&self.events);
        let flag = Arc::clone(&stop);
        let text = power_question(&text_of, action, seconds);
        let spawned = std::thread::Builder::new()
            .name("lanterna-sleep-countdown".into())
            .spawn(move || {
                let chosen = dialogs::confirm::show_choice(
                    HWND(owner as *mut _),
                    &text,
                    Buttons::SleepCountdown,
                    Some(Arc::clone(&flag)),
                )
                .unwrap_or_else(|e| {
                    log::warn!("cannot show the sleep countdown dialog: {e}");
                    Some(0)
                });
                let answer = read_power_answer(power_choice(chosen), flag.load(Ordering::SeqCst));
                events.push(CoreEvent::PowerAnswer(id, answer));
            });
        match spawned {
            Ok(_) => self.series.dialog = Some(PowerDialog { id, stop }),
            Err(e) => {
                // Without a way to cancel, the PC is left alone.
                log::warn!("cannot start the sleep countdown dialog: {e}");
                self.events
                    .push(CoreEvent::PowerAnswer(id, PowerAnswer::Cancelled));
            }
        }
    }

    /// Closes the question from here; a late answer finds no countdown with its id and is ignored.
    pub(super) fn close_power_dialog(&mut self, id: u64) {
        if let Some(dialog) = self.series.dialog.as_ref().filter(|d| d.id == id) {
            dialog.stop.store(true, Ordering::SeqCst);
        }
    }

    /// The countdown dialog closed.
    pub(crate) fn on_power_answer(&mut self, id: u64, answer: PowerAnswer) {
        if self.series.dialog.as_ref().is_some_and(|d| d.id == id) {
            self.series.dialog = None;
        }
        self.series_call(|s, f| s.power_answered(id, answer, f));
    }
}
