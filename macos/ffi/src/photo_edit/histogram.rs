//! The histogram of the edited picture, worked out on a thread of its own: one at a time, always of the latest state.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use super::requests::{Link, News};

/// The thread. It ends when this is dropped, after the histogram it is working on.
pub(super) struct Worker(Sender<()>);

impl Worker {
    pub(super) fn start(link: Arc<Link>) -> std::io::Result<Self> {
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("lanterna-histogram".into())
            .spawn(move || {
                while wait(&rx) {
                    link.say(News::Histogram(link.player.edit_histogram()));
                }
            })?;
        Ok(Self(tx))
    }

    pub(super) fn ask(&self) {
        // The thread is there as long as this is.
        let _ = self.0.send(());
    }
}

/// Waits for a question; the ones that piled up count as one. `false` when nobody asks any more.
pub(super) fn wait(questions: &Receiver<()>) -> bool {
    let asked = questions.recv().is_ok();
    while questions.try_recv().is_ok() {}
    asked
}
