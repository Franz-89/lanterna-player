//! The next file of a cast: the player opens it, without playing, for the TV on which the file before it
//! ended. One rule for every app: the hand-over is for the file the next step forward opens, past files
//! that cannot be opened. It ends when that step opens nothing, when the file fails, and as soon as
//! anything else opens a file, so the player is never held back for a TV that gets nothing.

use super::*;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum HandOver {
    #[default]
    No,
    /// The next step forward opens the file.
    Asked,
    /// That step is running.
    Stepping,
    /// The file is the one of this load.
    File(u64),
}

impl Shared {
    /// Nothing plays here: a TV does, or gets the file that is being opened.
    pub(super) fn is_waiting(&self) -> bool {
        self.waiting.load(Ordering::SeqCst) || *lock(&self.hand_over) != HandOver::No
    }

    /// A step begins; only one forward can be the one of the hand-over.
    pub(super) fn hand_over_step(&self, forward: bool) {
        let mut state = lock(&self.hand_over);
        *state = match *state {
            HandOver::Asked if forward => HandOver::Stepping,
            _ => HandOver::No,
        };
    }

    /// The file of the hand-over cannot be opened and the one after it takes its place.
    pub(super) fn hand_over_skips(&self) {
        let mut state = lock(&self.hand_over);
        if let HandOver::File(_) = *state {
            *state = HandOver::Stepping;
        }
    }

    /// mpv has the file of the load `generation`. `same_recording`: it stands in for the one that was
    /// open. Under the `file` lock, before the file may play.
    pub(super) fn hand_over_loads(&self, generation: u64, same_recording: bool) {
        let mut state = lock(&self.hand_over);
        *state = match *state {
            HandOver::Stepping => HandOver::File(generation),
            HandOver::File(_) if same_recording => HandOver::File(generation),
            HandOver::Asked if same_recording => HandOver::Asked,
            _ => HandOver::No,
        };
    }

    pub(super) fn hand_over_ends(&self) {
        *lock(&self.hand_over) = HandOver::No;
    }
}

impl Player {
    /// The next step forward opens a file for a TV: it does not play here, and nothing else does until
    /// [`Player::end_hand_over`], unless the step comes to nothing or another file is opened.
    pub fn hand_over_next(&self) {
        *lock(&self.shared.hand_over) = HandOver::Asked;
    }

    /// Whether the open file has loaded, was opened for a TV (see [`Player::hand_over_next`]) and is one
    /// a TV can get: not a picture or a 3D model.
    pub fn is_handed_over(&self) -> bool {
        let f = lock(&self.shared.file);
        let castable = f.kind.is_some_and(|k| MediaProfile::for_kind(k).cast);
        castable && f.loaded && *lock(&self.shared.hand_over) == HandOver::File(f.generation)
    }

    /// The TV has the file, or does not get it: the player is free again.
    pub fn end_hand_over(&self) {
        self.shared.hand_over_ends();
    }
}
