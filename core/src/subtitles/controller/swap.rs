//! One subtitle track the controller keeps in the player: the generated one or the translated one. The
//! player's own reload drops the selection and the title of a track, so a track that grew is removed
//! and added again; only one such swap is on its way at a time.

use std::path::{Path, PathBuf};

/// What the player is asked to do: the tracks of the files `remove` go, `add` comes in their place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SwapFiles {
    pub remove: Vec<PathBuf>,
    pub add: PathBuf,
    /// The track gets selected (else it stays selected only if it was).
    pub select: bool,
}

/// Whether a text that goes into the player is selected for the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(super) enum Select {
    #[default]
    No,
    /// Only when the player has no such track yet: when it grows later, the choice made meanwhile
    /// (another track, or none) stays.
    New,
    /// In any case: the viewer asked for it.
    Yes,
}

/// The track, where `E` tells what its text is (the language and the audio stream it was generated
/// from, or the language it was translated into and the source).
#[derive(Debug, Clone)]
pub(super) struct Swap<E> {
    /// The SRT the track should show, and what it is.
    wanted: Option<(PathBuf, E)>,
    /// The one the player has, once it said so.
    shown: Option<(PathBuf, E)>,
    /// The one on its way into the player.
    in_flight: Option<(PathBuf, E)>,
    /// The one on its way selects the track.
    selecting: bool,
    /// Files of swaps nobody will hear of (see [`Swap::interrupt`]): the player may have them.
    unheard: Vec<PathBuf>,
    /// The number the player gave the track.
    id: Option<i64>,
    /// The text changed while a swap was on its way, or while no swap could be made.
    again: bool,
    /// What the next swap is to select, while it cannot be made.
    select: Select,
}

impl<E> Default for Swap<E> {
    fn default() -> Self {
        Swap {
            wanted: None,
            shown: None,
            in_flight: None,
            selecting: false,
            unheard: Vec::new(),
            id: None,
            again: false,
            select: Select::No,
        }
    }
}

impl<E: Clone> Swap<E> {
    /// The track should show `srt`. `held`: no swap can be made now (a file is being opened), it is
    /// made by [`Swap::resume`].
    pub fn show(
        &mut self,
        srt: PathBuf,
        entry: E,
        select: Select,
        held: bool,
    ) -> Option<SwapFiles> {
        self.wanted = Some((srt, entry));
        self.select = self.select.max(select);
        if held || self.in_flight.is_some() {
            self.again = true;
            return None;
        }
        self.start()
    }

    fn start(&mut self) -> Option<SwapFiles> {
        let (add, entry) = self.wanted.clone()?;
        self.in_flight = Some((add.clone(), entry));
        self.again = false;
        self.selecting = match std::mem::take(&mut self.select) {
            Select::No => false,
            Select::New => self.shown.is_none(),
            Select::Yes => true,
        };
        let shown = self.shown.iter().map(|(srt, _)| srt);
        let unheard = self.unheard.iter().filter(|srt| **srt != add);
        Some(SwapFiles {
            remove: shown.chain(unheard).cloned().collect(),
            add,
            select: self.selecting,
        })
    }

    /// The player answered: the track has the number `id`, or could not be added (the one before is
    /// still what it shows). The text may have changed meanwhile: then another swap follows.
    pub fn answered(&mut self, id: Option<i64>) -> Option<SwapFiles> {
        let added = self.in_flight.take()?;
        self.id = id;
        if id.is_none() {
            // The next text of the run makes another try, or the one that came meanwhile.
            self.keep_selecting();
        } else {
            self.shown = Some(added);
            self.unheard.clear();
        }
        self.again.then(|| self.start()).flatten()
    }

    /// A file is being opened: the answer of the swap on its way will not count, whether the player
    /// makes it or not. [`Swap::resume`] asks for the same again.
    pub fn interrupt(&mut self) {
        if let Some((srt, _)) = self.in_flight.take() {
            self.again = true;
            self.keep_selecting();
            let shown = self.shown.as_ref().is_some_and(|(shown, _)| *shown == srt);
            if !shown && !self.unheard.contains(&srt) {
                self.unheard.push(srt);
            }
        }
    }

    /// The swap under way did not do it: the next one selects the track, if this one was to.
    fn keep_selecting(&mut self) {
        if std::mem::take(&mut self.selecting) {
            self.select = Select::Yes;
        }
    }

    /// The user chose a subtitle: what is made later does not select the track.
    pub fn leave_unselected(&mut self) {
        self.select = Select::No;
        self.selecting = false;
    }

    /// The file that was to be opened was refused and the one before plays on: what could not be shown
    /// meanwhile is shown now.
    pub fn resume(&mut self) -> Option<SwapFiles> {
        self.again.then(|| self.start()).flatten()
    }

    pub fn adding(&self) -> bool {
        self.in_flight.is_some()
    }

    /// The track is in the player or on its way there.
    pub fn present(&self) -> bool {
        self.adding() || self.id.is_some()
    }

    pub fn id(&self) -> Option<i64> {
        self.id
    }

    /// The track is the selected one.
    pub fn is(&self, selected: Option<i64>) -> bool {
        self.id.is_some() && self.id == selected
    }

    /// What the player shows.
    pub fn entry(&self) -> Option<&E> {
        self.shown.as_ref().map(|(_, entry)| entry)
    }

    /// What the track is to show, on its way or not.
    pub fn latest(&self) -> Option<&E> {
        self.wanted.as_ref().map(|(_, entry)| entry)
    }

    /// The file of the text the player shows, else of the one it is to show.
    pub fn file(&self) -> Option<&Path> {
        self.shown
            .as_ref()
            .or(self.wanted.as_ref())
            .map(|(srt, _)| srt.as_path())
    }
}
