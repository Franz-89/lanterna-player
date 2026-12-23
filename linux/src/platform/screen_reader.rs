//! Whether a screen reader (Orca) runs, as the desktop reports it: the property `ScreenReaderEnabled` of
//! `org.a11y.Status` on the session bus. In the Flatpak sandbox the name is out of reach, and so is the answer.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gio, glib};

const NAME: &str = "org.a11y.Bus";
const PATH: &str = "/org/a11y/bus";
const INTERFACE: &str = "org.a11y.Status";
const PROPERTY: &str = "ScreenReaderEnabled";

/// How long to wait before looking for the bus again.
const RETRY: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct ScreenReader {
    /// Follows the property by itself: its change signal, and the service when it starts or starts again.
    status: Rc<RefCell<Option<gio::DBusProxy>>>,
}

impl ScreenReader {
    /// Asks without waiting: until the answer comes no screen reader is assumed. Asks again while the bus cannot
    /// be reached.
    pub fn start() -> ScreenReader {
        let reader = ScreenReader::default();
        let status = Rc::downgrade(&reader.status);
        glib::spawn_future_local(async move {
            loop {
                let found = match gio::bus_get_future(gio::BusType::Session).await {
                    Ok(bus) => follow(&bus).await,
                    Err(e) => Err(e),
                };
                let Some(status) = status.upgrade() else {
                    return;
                };
                match found {
                    Ok(proxy) => {
                        *status.borrow_mut() = Some(proxy);
                        return;
                    }
                    Err(e) => log::info!("screen reader state unavailable: {e}"),
                }
                drop(status);
                glib::timeout_future(RETRY).await;
            }
        });
        reader
    }

    pub fn runs(&self) -> bool {
        self.status
            .borrow()
            .as_ref()
            .and_then(|status| status.cached_property(PROPERTY))
            .and_then(|on| on.get::<bool>())
            .unwrap_or(false)
    }
}

/// The status on `bus`. The service may be missing: it is not started for this, and is followed once it appears.
async fn follow(bus: &gio::DBusConnection) -> Result<gio::DBusProxy, glib::Error> {
    gio::DBusProxy::new_future(
        bus,
        gio::DBusProxyFlags::DO_NOT_AUTO_START,
        None,
        Some(NAME),
        PATH,
        INTERFACE,
    )
    .await
}

#[cfg(test)]
mod tests;
