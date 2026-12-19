//! What the app needs from the system: logging, timing, sleep inhibition, portals, file associations and small helpers.

pub(crate) mod inhibit;
pub(crate) mod logging;
#[cfg(test)]
pub(crate) mod mime;
pub(crate) mod portal;
pub(crate) mod timing;
pub(crate) mod util;
