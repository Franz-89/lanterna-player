//! Whether a screen reader (Orca) runs, as the desktop reports it: the property `ScreenReaderEnabled` of
//! `org.a11y.Status` on the session bus. In the Flatpak sandbox the name is out of reach, and so is the answer.

use std::cell::OnceCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

const NAME: &str = "org.a11y.Bus";
const PATH: &str = "/org/a11y/bus";
const INTERFACE: &str = "org.a11y.Status";
const PROPERTY: &str = "ScreenReaderEnabled";

#[derive(Default)]
pub struct ScreenReader {
    /// Keeps the property up to date by itself.
    status: Rc<OnceCell<gio::DBusProxy>>,
}

impl ScreenReader {
    /// Asks without waiting: until the answer comes no screen reader is assumed.
    pub fn start() -> ScreenReader {
        let reader = ScreenReader::default();
        let status = Rc::clone(&reader.status);
        glib::spawn_future_local(async move {
            let proxy = gio::DBusProxy::for_bus_future(
                gio::BusType::Session,
                gio::DBusProxyFlags::DO_NOT_AUTO_START,
                None,
                NAME,
                PATH,
                INTERFACE,
            )
            .await;
            match proxy {
                Ok(proxy) => {
                    let _ = status.set(proxy);
                }
                Err(e) => log::info!("screen reader state unavailable: {e}"),
            }
        });
        reader
    }

    pub fn runs(&self) -> bool {
        self.status
            .get()
            .and_then(|status| status.cached_property(PROPERTY))
            .and_then(|on| on.get::<bool>())
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_an_answer_no_screen_reader_is_assumed() {
        assert!(!ScreenReader::default().runs());
    }
}
