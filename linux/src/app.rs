//! The application: start-up, the controller, the end of the session and the central state of the window.

pub(crate) mod controller;
pub(crate) mod session_end;
pub(crate) mod startup;
pub(crate) mod state;
#[cfg(test)]
mod tests;
