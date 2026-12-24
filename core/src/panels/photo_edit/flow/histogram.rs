//! The histogram of the edited picture, worked out on a thread of its own: one at a time, always of the latest state.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use super::EditAnswer;
use crate::engine::player::Player;

/// The thread. It starts with the first question and ends when this is dropped, after the histogram it is working on.
#[derive(Debug, Default)]
pub struct HistogramThread(Option<Sender<()>>);

impl HistogramThread {
    /// Asks for the histogram as the picture is now. `say` gets it on that thread; the one of the first question
    /// stays.
    pub fn ask(&mut self, player: &Arc<Player>, say: impl Fn(EditAnswer) + Send + 'static) {
        if self.0.is_none() {
            match start(Arc::clone(player), say) {
                Ok(questions) => self.0 = Some(questions),
                Err(e) => log::warn!("cannot start the histogram thread: {e}"),
            }
        }
        if let Some(questions) = &self.0 {
            // The thread is there as long as this is.
            let _ = questions.send(());
        }
    }
}

fn start(
    player: Arc<Player>,
    say: impl Fn(EditAnswer) + Send + 'static,
) -> std::io::Result<Sender<()>> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("lanterna-histogram".into())
        .spawn(move || {
            while wait(&rx) {
                say(EditAnswer::Histogram(player.edit_histogram()));
            }
        })?;
    Ok(tx)
}

/// Waits for a question; the ones that piled up count as one. `false` when nobody asks any more.
fn wait(questions: &Receiver<()>) -> bool {
    let asked = questions.recv().is_ok();
    while questions.try_recv().is_ok() {}
    asked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_that_piled_up_count_as_one() {
        let (tx, rx) = channel();
        for _ in 0..3 {
            tx.send(()).unwrap();
        }
        assert!(wait(&rx));
        assert!(rx.try_recv().is_err());
        drop(tx);
        assert!(!wait(&rx), "the thread ends");
    }
}
