//! An entry of a selection that cannot be opened gives way to the next one, so files chosen together
//! play one after another past a damaged or missing one. Only going on skips: an entry the user went
//! back to or picked stays the current one, with its error.

use super::hand_over::{Step, Stepped};
use super::*;

impl Shared {
    /// Opens the entry after the current one, which could not be opened. `false`, with nothing
    /// loaded, when the current entry does not give way or no later one can be loaded: the failure is
    /// then told as any other. Every entry is tried once at most, also when the folder repeats. A file
    /// that is opened in another way meanwhile wins; that counts as opened.
    pub(super) fn open_after_failed(&self) -> bool {
        self.hand_over_skips();
        let opened = self.open_a_later_one(self.step_begins());
        if !opened {
            self.hand_over_ends();
        }
        opened
    }

    fn open_a_later_one(&self, step: Step) -> bool {
        loop {
            {
                let mut f = lock(&self.file);
                if !self.step_stands(&f, step) {
                    return true;
                }
                let skipped = f.skipped + 1;
                let another = f
                    .playlist
                    .as_ref()
                    .is_some_and(|p| p.gives_way() && skipped < p.items().len());
                if !another {
                    return false;
                }
                f.skipped = skipped;
            }
            let Some(path) = self.step_playlist(true, Some(step)) else {
                return !self.step_stands(&lock(&self.file), step);
            };
            match self.load_step(&path, step) {
                Ok(Stepped::Opened | Stepped::Overtaken) => return true,
                Err(e) => log::warn!("skipping {}: {e}", path.display()),
            }
        }
    }
}
