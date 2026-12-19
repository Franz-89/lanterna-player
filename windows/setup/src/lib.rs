//! Per-user Lanterna setup engine for Windows.
pub mod cli;
pub mod payload;
#[path = "../payload_format.rs"]
mod payload_format;
pub mod registry;
pub mod ui;

mod cancel;
mod engine;
mod firewall;
mod fs_ops;
mod options;
mod ownership;
mod paths;
mod pathutil;
mod restart;
mod self_delete;
mod shortcut;
mod win;

pub use cancel::*;
pub use engine::*;
pub use options::*;
pub use paths::*;
use pathutil::*;

#[cfg(test)]
mod tests;

use std::io;

use crate::payload::Manifest;
pub use crate::registry::Registry;
pub use crate::win::random_id;

/// The silent install exactly as the setup program runs it: the engine for the requested
/// environment, with the user's previous choices kept.
pub fn run_silent_install(args: &cli::Args, payload: &[u8]) -> io::Result<Manifest> {
    Engine::for_environment(args.test_root.as_deref(), args.dir.clone())?
        .with_allow_downgrade(args.allow_downgrade)
        .install_silent(payload, args.language.as_deref())
}
