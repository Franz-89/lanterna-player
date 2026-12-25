//! The panel that converts files. Its model and the session behind it are the core's; this keeps the
//! session while the panel is open or closed, draws, passes input on and does what the system must.

mod draw;
pub(crate) mod drop_target;
#[cfg(test)]
mod tests;
mod ui;

pub use draw::draw;

pub use lanterna_core::panels::convert::*;

use std::path::PathBuf;
use std::time::Instant;

use lanterna_core::convert::{Session, Start};

use crate::platform::sleep_guard::SleepGuard;

/// What the application keeps of the conversion. Everything is made when the panel is first opened.
#[derive(Default)]
pub(crate) struct ConvertState {
    session: Option<Session>,
    /// Held while a batch runs.
    awake: Option<SleepGuard>,
    /// When the session was last taken in.
    drawn: Option<Instant>,
    /// The question about closing during a batch is on screen.
    asking: bool,
    /// The user agreed to stop the batch and close.
    agreed: bool,
    /// The panel was opened on the start screen, whose button takes the focus back.
    pub(crate) from_start: bool,
}

/// What `Player::heard_audio` says: the files of what is open and the stream of its sound being
/// heard.
type Heard = Option<(Vec<PathBuf>, Option<i64>)>;

/// Tells the session which sound track of the open file is heard: the one that is converted.
fn hear(session: &mut Session, heard: Heard) {
    session.set_open_file(
        heard
            .as_ref()
            .map(|(paths, stream)| (paths.as_slice(), *stream)),
    );
}

/// What "Convert" does: the person may have changed the track since the file was listed.
fn start(session: &mut Session, heard: Heard) -> Start {
    hear(session, heard);
    session.start()
}
