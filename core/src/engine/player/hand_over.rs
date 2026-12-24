//! The next file of a cast: the player opens it, without playing, for the TV on which the file before it
//! ended. One rule for every app: the hand-over is for the file the next step forward opens, past files
//! that cannot be opened. It ends when that step opens nothing, when the file fails, and as soon as
//! anything else is asked to open a file, so the player is never held back for a TV that gets nothing.
//!
//! Reading a file before it opens can take long (a slow share), and other files can be opened meanwhile.
//! So a step that nobody waits for (this one, or the one past a broken file) is a [`Step`]: it opens its
//! file only while nothing else was opened since it began.

use super::*;
use crate::media::split;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum HandOver {
    #[default]
    No,
    /// The next step forward opens the file, or is reading it.
    Asked,
    /// The step has read the file and opens it now. Only while it holds the `file` lock, so no other
    /// load can take its place.
    Opening,
    /// The file is the one of this load.
    File(u64),
}

/// A step that must not open its file over one that was opened after it began.
#[derive(Debug, Clone, Copy)]
pub(super) struct Step {
    opens: u64,
    for_tv: bool,
}

/// What came of a [`Step`].
pub(super) enum Stepped {
    Opened,
    /// Another file was opened, or asked for, meanwhile: that one counts and nothing more is to be done.
    Overtaken,
}

impl Shared {
    /// Nothing plays here: a TV does, or gets the file that is being opened.
    pub(super) fn is_waiting(&self) -> bool {
        self.waiting.load(Ordering::SeqCst) || *lock(&self.hand_over) != HandOver::No
    }

    /// A step of the playlist begins: `Some` when it is the one of the hand-over, which only a step
    /// forward can be.
    pub(super) fn hand_over_step(&self, forward: bool) -> Option<Step> {
        if !forward {
            self.hand_over_ends();
        }
        let step = self.step_begins();
        step.for_tv.then_some(step)
    }

    pub(super) fn step_begins(&self) -> Step {
        let f = lock(&self.file);
        Step {
            opens: f.opens,
            for_tv: *lock(&self.hand_over) == HandOver::Asked,
        }
    }

    /// Nothing else was opened, or asked for in place of the file for the TV, since `step` began.
    pub(super) fn step_stands(&self, f: &FileCtx, step: Step) -> bool {
        f.opens == step.opens && (!step.for_tv || *lock(&self.hand_over) == HandOver::Asked)
    }

    /// Opens the file `path` for `step`, unless it was overtaken while the file was read.
    pub(super) fn load_step(&self, path: &Path, step: Step) -> Result<Stepped> {
        let plan = self.load_plan(path, split::for_file(path));
        let loaded = {
            let mut f = lock(&self.file);
            if !self.step_stands(&f, step) {
                log::info!("another file was opened before {}", path.display());
                return Ok(Stepped::Overtaken);
            }
            let plan = plan?;
            if step.for_tv {
                *lock(&self.hand_over) = HandOver::Opening;
            }
            let loaded = self.load_file(&mut f, path, None, plan, false);
            if step.for_tv && loaded.is_err() {
                // The entry after it may still open.
                *lock(&self.hand_over) = HandOver::Asked;
            }
            loaded
        };
        self.flush_resume();
        loaded.map(|()| Stepped::Opened)
    }

    /// The file of the hand-over cannot be opened and the one after it takes its place.
    pub(super) fn hand_over_skips(&self) {
        let mut state = lock(&self.hand_over);
        if let HandOver::File(_) = *state {
            *state = HandOver::Asked;
        }
    }

    /// mpv has the file of the load `generation`. `same_recording`: it stands in for the one that was
    /// open. Under the `file` lock, before the file may play.
    pub(super) fn hand_over_loads(&self, generation: u64, same_recording: bool) {
        let mut state = lock(&self.hand_over);
        *state = match *state {
            HandOver::Opening => HandOver::File(generation),
            HandOver::File(_) if same_recording => HandOver::File(generation),
            HandOver::Asked if same_recording => HandOver::Asked,
            _ => HandOver::No,
        };
    }

    /// The user opens a file: it is not for the TV, and no step that is still reading comes after it.
    pub(super) fn another_file_wanted(&self) {
        self.cancel_blend_for_open();
        self.hand_over_ends();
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
