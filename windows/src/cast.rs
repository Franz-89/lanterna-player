//! TV casting on the Windows side: which network adapters to search from, the list of TVs found, the
//! start-up flow (firewall, encoders, controller) that runs on a worker thread, and the pure
//! decision logic of the cast mode (what a stream of TV events means for the window).
//!
//! Nothing here touches the UI: results travel to the UI thread as [`CastEvent`]s through the
//! application's event queue, and `cast/cast_ui.rs` applies them.

pub(crate) mod adapters;
mod cast_ui;
mod children;
mod discovery;
pub mod firewall;
mod firewall_step;
mod job;
mod machine;
mod state;

pub(crate) use children::install as install_ffmpeg_job;
pub use discovery::*;
pub use job::*;
pub use machine::*;
pub use state::*;

#[cfg(test)]
mod tests;
