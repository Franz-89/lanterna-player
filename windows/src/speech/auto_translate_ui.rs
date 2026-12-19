//! Automatic subtitle translation. Cache and readiness replies are numbered so a late
//! answer cannot act on a different file, source or service.

mod check;
mod readiness;
mod run;
mod state;

pub(crate) use state::*;



use crate::app::App;








impl App {
}

#[cfg(test)]
mod tests;
