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
    /// A swap that is asked for selects the track (kept while no swap can be made).
    select: bool,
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
            select: false,
        }
    }
}

impl<E: Clone> Swap<E> {
    /// The track should show `srt`. `held`: no swap can be made now (a file is being opened), it is
    /// made by [`Swap::resume`]. Only the first time the track goes into the player is it selected for
    /// the viewer: when it grows later, the choice made meanwhile (another track, or none) stays.
    pub fn show(&mut self, srt: PathBuf, entry: E, select: bool, held: bool) -> Option<SwapFiles> {
        self.wanted = Some((srt, entry));
        if held || self.in_flight.is_some() {
            self.again = true;
            self.select |= select && held;
            return None;
        }
        self.start(select)
    }

    fn start(&mut self, select: bool) -> Option<SwapFiles> {
        let (add, entry) = self.wanted.clone()?;
        self.in_flight = Some((add.clone(), entry));
        self.again = false;
        self.select = false;
        self.selecting = select && self.shown.is_none();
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
            // The next text of the run makes another try.
            self.again = false;
            return None;
        }
        self.shown = Some(added);
        self.unheard.clear();
        self.again.then(|| self.start(false)).flatten()
    }

    /// A file is being opened: the answer of the swap on its way will not count, whether the player
    /// makes it or not. [`Swap::resume`] asks for the same again.
    pub fn interrupt(&mut self) {
        if let Some((srt, _)) = self.in_flight.take() {
            self.again = true;
            self.select |= self.selecting;
            let shown = self.shown.as_ref().is_some_and(|(shown, _)| *shown == srt);
            if !shown && !self.unheard.contains(&srt) {
                self.unheard.push(srt);
            }
        }
    }

    /// The user chose a subtitle: what is made later does not select the track.
    pub fn leave_unselected(&mut self) {
        self.select = false;
        self.selecting = false;
    }

    /// The file that was to be opened was refused and the one before plays on: what could not be shown
    /// meanwhile is shown now.
    pub fn resume(&mut self) -> Option<SwapFiles> {
        let select = self.select;
        self.again.then(|| self.start(select)).flatten()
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
