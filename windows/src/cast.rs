//! TV casting on the Windows side. The cast mode itself is the core's (`lanterna_core::cast::session`); here are
//! which network adapters to search from, the firewall step before a start, the texts, and the window's side
//! (`cast/cast_ui.rs`). The worker threads report through the application's event queue.

pub(crate) mod adapters;
mod cast_ui;
mod children;
pub mod firewall;
mod firewall_access;
mod firewall_step;
mod machine;
mod state;

pub(crate) use children::install as install_ffmpeg_job;
pub(crate) use firewall_access::{LanUse, firewall_access};
pub use lanterna_core::cast::session::Failure;
pub(crate) use machine::{message_osd, phase_key};
pub use state::CastState;

#[cfg(test)]
mod tests;
