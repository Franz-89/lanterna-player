//! Suspending and shutting down the PC for the sleep timer, through logind's D-Bus interface
//! (`org.freedesktop.login1.Manager`): `CanSuspend` / `Suspend` and `CanPowerOff` / `PowerOff`.
//! The answers of the `Can...` calls decide whether the menu offers an action at all; they are asked
//! once, asynchronously (`Power::query`), and an action is not available until the answer says so.
//! Inside the
//! Flatpak sandbox the calls need `--system-talk-name=org.freedesktop.login1`; without it they
//! fail and both actions stay hidden.

use std::cell::Cell;
use std::io;
use std::rc::Rc;

use gtk::prelude::ToVariant;
use gtk::{gio, glib};
use lanterna_core::media::sleep::SleepAction;

const DESTINATION: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const INTERFACE: &str = "org.freedesktop.login1.Manager";
/// How long a call to logind may take before it counts as failed.
const TIMEOUT_MS: i32 = 3000;

/// What the sleep timer asks of the system.
pub trait Power {
    /// Asks the system what it can do, without blocking, and calls `done` once the answers come
    /// in later. Until then `can_*` say no. When the answers are known already, or being asked
    /// for, it does nothing and never calls `done`.
    fn query(&self, _done: Box<dyn FnOnce()>) {}
    /// The system lets this session suspend (false until known).
    fn can_suspend(&self) -> bool;
    /// The system lets this session power off.
    fn can_shutdown(&self) -> bool;
    fn suspend(&self) -> io::Result<()>;
    fn shutdown(&self) -> io::Result<()>;
}

impl dyn Power {
    /// Whether the system can carry out `action` (pause and close always can).
    pub fn can(&self, action: SleepAction) -> bool {
        match action {
            SleepAction::Pause | SleepAction::Close => true,
            SleepAction::Suspend => self.can_suspend(),
            SleepAction::Shutdown => self.can_shutdown(),
        }
    }
}

/// logind, asked once and the answers kept for the session.
#[derive(Default)]
pub struct SystemPower {
    suspend: Rc<Cell<Option<bool>>>,
    shutdown: Rc<Cell<Option<bool>>>,
    asking: Cell<bool>,
}

/// One `Can...` call on the system bus, without blocking the main loop.
async fn can_async(method: &str) -> bool {
    let reply = async {
        let bus = gio::bus_get_future(gio::BusType::System).await?;
        bus.call_future(
            Some(DESTINATION),
            PATH,
            INTERFACE,
            method,
            None,
            None,
            gio::DBusCallFlags::NONE,
            TIMEOUT_MS,
        )
        .await
    }
    .await;
    match reply {
        Ok(reply) => reply
            .try_child_get::<String>(0)
            .ok()
            .flatten()
            .is_some_and(|answer| allows(&answer)),
        Err(e) => {
            log::info!("logind {method}: {e}");
            false
        }
    }
}

/// A call of the logind manager on the system bus (for the actions, which run on their own).
fn call(method: &str, args: Option<&glib::Variant>) -> Result<glib::Variant, glib::Error> {
    let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE)?;
    bus.call_sync(
        Some(DESTINATION),
        PATH,
        INTERFACE,
        method,
        args,
        None,
        gio::DBusCallFlags::NONE,
        TIMEOUT_MS,
        gio::Cancellable::NONE,
    )
}

/// What a `Can...` answer means: "yes" and "challenge" (the system asks the user to confirm) allow
/// the action; "no" and "na" do not.
pub fn allows(answer: &str) -> bool {
    matches!(answer, "yes" | "challenge")
}

fn act(method: &str) -> io::Result<()> {
    // `true`: logind may ask the user to confirm through the session's authentication agent.
    call(method, Some(&(true,).to_variant()))
        .map(|_| ())
        .map_err(|e| io::Error::other(e.to_string()))
}

impl Power for SystemPower {
    fn query(&self, done: Box<dyn FnOnce()>) {
        if self.asking.replace(true) {
            return;
        }
        let (suspend, shutdown) = (Rc::clone(&self.suspend), Rc::clone(&self.shutdown));
        glib::spawn_future_local(async move {
            suspend.set(Some(can_async("CanSuspend").await));
            shutdown.set(Some(can_async("CanPowerOff").await));
            done();
        });
    }

    fn can_suspend(&self) -> bool {
        self.suspend.get().unwrap_or(false)
    }

    fn can_shutdown(&self) -> bool {
        self.shutdown.get().unwrap_or(false)
    }

    fn suspend(&self) -> io::Result<()> {
        act("Suspend")
    }

    fn shutdown(&self) -> io::Result<()> {
        act("PowerOff")
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::cell::RefCell;

    /// Records what was asked instead of touching the system.
    #[derive(Default)]
    pub struct RecordingPower {
        pub calls: RefCell<Vec<&'static str>>,
        pub suspend_ok: bool,
        pub shutdown_ok: bool,
    }

    impl Power for RecordingPower {
        fn can_suspend(&self) -> bool {
            self.suspend_ok
        }
        fn can_shutdown(&self) -> bool {
            self.shutdown_ok
        }
        fn suspend(&self) -> io::Result<()> {
            self.calls.borrow_mut().push("suspend");
            Ok(())
        }
        fn shutdown(&self) -> io::Result<()> {
            self.calls.borrow_mut().push("shutdown");
            Ok(())
        }
    }
}
