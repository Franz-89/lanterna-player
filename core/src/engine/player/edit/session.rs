//! The state of one editing session, without mpv: the adjustments and their history, what was saved,
//! the reduced picture for the analysis. [`EditSlot`] is behind [`Shared::edit`](super::super::Shared),
//! a leaf lock.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use super::WATCH_INTERVAL;
use super::folder::Folder;
use crate::image::edit::preview::{Decoded, Frame};
use crate::image::edit::{
    Adjustments, Chain, ColorSpace, Crop, Geometry, Histogram, History, PixelBuf, Samples,
    histogram,
};
use crate::image::rotate_file::FileIdentity;
use crate::image::save::{EditError, Refusal, Saved};

/// About how many pixels the reduced picture has.
const REDUCED_PIXELS: f64 = 1_000_000.0;

/// What is known when a session starts ([`Player::edit_begin`](crate::Player::edit_begin)).
#[derive(Clone, Debug, PartialEq)]
pub struct EditStart {
    /// Width and height of the picture, upright, before any adjustment.
    pub size: (u32, u32),
    /// Whether the file may be replaced by the edited picture, or why not.
    pub can_overwrite: Result<(), Refusal>,
    /// The adjustments the session starts with: neutral, except for a turn made in the viewer that
    /// is not in the file.
    pub adjustments: Adjustments,
}

/// The editing session now ([`Player::edit_state`](crate::Player::edit_state)).
#[derive(Clone, Debug, PartialEq)]
pub struct EditState {
    pub adjustments: Adjustments,
    pub can_undo: bool,
    pub can_redo: bool,
    /// The adjustments are not those of the start or of the last save.
    pub dirty: bool,
    /// The histogram and the automatic values can be asked for.
    pub analysis_ready: bool,
    /// The colours of the original are shown.
    pub comparing: bool,
    /// The whole picture is shown, for the frame of the crop.
    pub crop_tool: bool,
    /// A save runs.
    pub saving: bool,
    /// Width and height the saved picture would have.
    pub output_size: (u32, u32),
}

/// Why a session ended by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditEnd {
    /// Another file was opened.
    OtherFile,
    /// The file changed on disk (or is gone).
    FileChanged,
}

/// What the listener has not been told.
#[derive(Debug)]
pub(in super::super) enum Notice {
    Ready(Result<(), EditError>),
    Saved(Result<Saved, EditError>),
    Ended(EditEnd),
    /// The file was overwritten after its session ended: the viewer shows it again.
    Reload(u64, PathBuf),
}

/// The picture with about a megapixel, for everything that is measured on it.
#[derive(Debug)]
pub(in super::super) struct Reduced {
    pub(super) pixels: PixelBuf,
    pub(super) space: ColorSpace,
    /// The size of the whole picture.
    full: (u32, u32),
}

impl Reduced {
    /// Every n-th pixel of `picture`, so that no value appears that it does not have.
    pub(super) fn new(picture: &PixelBuf, space: ColorSpace) -> Option<Self> {
        let (w, h) = (picture.width() as usize, picture.height() as usize);
        let step = ((w as f64 * h as f64 / REDUCED_PIXELS).sqrt().ceil() as usize).max(1);
        let channels = picture.channels();
        let columns: Vec<usize> = (step / 2..w).step_by(step).collect();
        let rows: Vec<usize> = (step / 2..h).step_by(step).collect();
        fn pick<T: Copy>(data: &[T], w: usize, n: usize, rows: &[usize], cols: &[usize]) -> Vec<T> {
            rows.iter()
                .flat_map(|y| cols.iter().map(move |x| (y * w + x) * n))
                .flat_map(|at| data[at..at + n].iter().copied())
                .collect()
        }
        let samples = match picture.samples() {
            Samples::Eight(v) => Samples::Eight(pick(v, w, channels, &rows, &columns)),
            Samples::Sixteen(v) => Samples::Sixteen(pick(v, w, channels, &rows, &columns)),
        };
        let size = (columns.len() as u32, rows.len() as u32);
        Some(Self {
            pixels: PixelBuf::new(size.0, size.1, channels, samples).ok()?,
            space,
            full: (w as u32, h as u32),
        })
    }

    fn size(&self) -> (u32, u32) {
        (self.pixels.width(), self.pixels.height())
    }

    /// The histogram of the picture with `adjustments`.
    pub(super) fn histogram(&self, adjustments: &Adjustments) -> Option<Histogram> {
        let chain = Chain::new(adjustments, &self.space, self.size());
        let edited = chain.render(&self.pixels, &AtomicBool::new(false)).ok()?;
        Some(histogram(&edited))
    }

    /// The pixel of the reduced picture at (`x`, `y`), 0 to 1 across the picture `adjustments` give.
    pub(super) fn pixel_at(&self, adjustments: &Adjustments, x: f64, y: f64) -> (u32, u32) {
        let (w, h) = self.size();
        let [a, b, c, d, e, f] = Geometry::new(adjustments, w, h).normalised();
        let side = |v: f64, size: u32| (v * f64::from(size)).clamp(0.0, f64::from(size - 1)) as u32;
        (side(a * x + b * y + c, w), side(d * x + e * y + f, h))
    }
}

/// How far the worker that reads the picture has got.
#[derive(Debug)]
pub(super) enum Analysis {
    Reading,
    Ready(Arc<Reduced>),
    Failed,
}

/// What a session starts from.
#[derive(Debug)]
pub(super) struct Opened {
    pub(super) generation: u64,
    pub(super) path: PathBuf,
    pub(super) identity: FileIdentity,
    pub(super) start: EditStart,
    pub(super) decoded: Decoded,
    pub(super) base_turns: u32,
    pub(super) folder: Arc<Folder>,
}

#[derive(Debug)]
pub(in super::super) struct Session {
    pub(super) opened: Opened,
    history: History,
    /// The adjustments that are in a file.
    saved: Adjustments,
    comparing: bool,
    crop_tool: bool,
    pub(super) analysis: Analysis,
    /// The source size: the start's, then the one of the pixels read.
    source: (u32, u32),
    revision: u64,
    curves_revision: u64,
    histogram: Option<(u64, Arc<Histogram>)>,
    /// The curve table for a host's pass, with the revision of the curves.
    table: Option<(u64, Arc<Vec<u16>>)>,
    /// Stops the worker that reads the picture.
    pub(super) cancel: Arc<AtomicBool>,
    /// The picture as it was before the first overwrite, in the folder of the session.
    pub(super) backup: Option<PathBuf>,
}

/// What of the picture a change moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Nothing,
    /// Values, the angle or the frame: the zoom stays.
    Values,
    /// Another turn: another picture to look at.
    Turn,
}

fn curves(a: &Adjustments) -> [&crate::image::edit::Curve; 4] {
    [&a.master, &a.red, &a.green, &a.blue]
}

impl Session {
    pub(super) fn new(opened: Opened) -> Self {
        let first = opened.start.adjustments.clamped();
        Self {
            history: History::new(first.clone()),
            saved: first,
            comparing: false,
            crop_tool: false,
            analysis: Analysis::Reading,
            source: opened.start.size,
            revision: 1,
            curves_revision: 1,
            histogram: None,
            table: None,
            cancel: Arc::default(),
            backup: None,
            opened,
        }
    }

    pub(super) fn adjustments(&self) -> &Adjustments {
        self.history.current()
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn curves_revision(&self) -> u64 {
        self.curves_revision
    }

    pub(super) fn reduced(&self) -> Option<Arc<Reduced>> {
        match &self.analysis {
            Analysis::Ready(reduced) => Some(Arc::clone(reduced)),
            _ => None,
        }
    }

    /// Changes the adjustments through the history and says what moved.
    pub(super) fn change(&mut self, act: impl FnOnce(&mut History)) -> Change {
        let before = self.history.current().clone();
        act(&mut self.history);
        let now = self.history.current();
        if *now == before {
            return Change::Nothing;
        }
        self.revision += 1;
        if curves(now) != curves(&before) {
            self.curves_revision += 1;
        }
        if now.turns == before.turns {
            Change::Values
        } else {
            Change::Turn
        }
    }

    /// Whether that changed anything.
    pub(super) fn set_comparing(&mut self, on: bool) -> bool {
        let changed = std::mem::replace(&mut self.comparing, on) != on;
        self.revision += u64::from(changed);
        changed
    }

    /// Whether that changed anything.
    pub(super) fn set_crop_tool(&mut self, open: bool) -> bool {
        let changed = std::mem::replace(&mut self.crop_tool, open) != open;
        self.revision += u64::from(changed);
        changed
    }

    /// The picture was read (or cannot be). What the preview assumed becomes what the file says.
    pub(super) fn analysed(&mut self, read: Result<Arc<Reduced>, ()>) {
        self.revision += 1;
        self.analysis = match read {
            Ok(reduced) => {
                self.source = reduced.full;
                Analysis::Ready(reduced)
            }
            Err(()) => Analysis::Failed,
        };
    }

    /// The rendering on screen has other pixels now (a camera file was developed).
    pub(super) fn rendering_changed(&mut self, size: (u32, u32)) -> bool {
        let changed = self.opened.decoded.size != size;
        self.opened.decoded.size = size;
        self.revision += u64::from(changed);
        changed
    }

    /// What the preview draws. `space` keeps the colour space alive for the frame.
    pub(super) fn frame<'a>(&'a self, space: &'a ColorSpace) -> Frame<'a> {
        Frame {
            adjustments: self.adjustments(),
            space,
            source: self.source,
            decoded: self.opened.decoded,
            base_turns: self.opened.base_turns,
            whole: self.crop_tool,
            compare: self.comparing,
            alpha: self.reduced().is_some_and(|r| r.pixels.channels() == 4),
        }
    }

    /// The colours of the file; sRGB until it was read.
    pub(super) fn space(&self) -> ColorSpace {
        self.reduced()
            .map_or_else(ColorSpace::srgb, |r| r.space.clone())
    }

    /// The adjustments of what is on screen.
    pub(super) fn shown(&self) -> Adjustments {
        let mut a = self.adjustments().clone();
        if self.crop_tool {
            a.crop = Crop::FULL;
        }
        if self.comparing {
            a = Adjustments {
                turns: a.turns,
                mirror: a.mirror,
                straighten: a.straighten,
                crop: a.crop,
                ..Adjustments::default()
            };
        }
        a
    }

    pub(super) fn state(&self, saving: bool) -> EditState {
        let a = self.adjustments();
        EditState {
            adjustments: a.clone(),
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
            dirty: *a != self.saved,
            analysis_ready: matches!(self.analysis, Analysis::Ready(_)),
            comparing: self.comparing,
            crop_tool: self.crop_tool,
            saving,
            output_size: Geometry::new(a, self.source.0, self.source.1).size(),
        }
    }

    /// The size of the picture on screen, in pixels of the file.
    pub(super) fn shown_size(&self) -> (u32, u32) {
        self.frame(&ColorSpace::srgb()).size()
    }

    /// The curve table for a host's pass, made again only when the curves changed.
    pub(super) fn pass_curves(&mut self) -> Arc<Vec<u16>> {
        let revision = self.curves_revision;
        if let Some((made_for, table)) = &self.table
            && *made_for == revision
        {
            return Arc::clone(table);
        }
        let table = Arc::new(self.frame(&ColorSpace::srgb()).curve_table());
        self.table = Some((revision, Arc::clone(&table)));
        table
    }

    pub(super) fn histogram(&self) -> Option<Arc<Histogram>> {
        self.histogram
            .as_ref()
            .filter(|(revision, _)| *revision == self.revision)
            .map(|(_, h)| Arc::clone(h))
    }

    pub(super) fn keep_histogram(&mut self, revision: u64, histogram: Arc<Histogram>) {
        self.histogram = Some((revision, histogram));
    }

    /// `adjustments` are in the file `saved` now; `over`: it is the file being edited.
    pub(super) fn was_saved(&mut self, adjustments: Adjustments, saved: &Saved, over: bool) {
        self.saved = adjustments;
        if over {
            self.opened.identity = saved.identity;
        }
    }

    /// The file the picture is read from: its original after an overwrite.
    pub(super) fn original(&self) -> &Path {
        self.backup.as_deref().unwrap_or(&self.opened.path)
    }
}

/// A save on its way.
#[derive(Debug)]
pub(super) struct Saving {
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) thread: Option<JoinHandle<()>>,
}

/// The session, if one is open, and what goes on beside it.
#[derive(Debug, Default)]
pub(in super::super) struct EditSlot {
    pub(super) session: Option<Session>,
    /// One save at a time. It outlives the session: a file that is left is still saved.
    pub(super) saving: Option<Saving>,
    pub(super) notices: Vec<Notice>,
    /// When the file on disk was looked at last.
    looked: Option<Instant>,
}

impl EditSlot {
    pub(super) fn of(&mut self, generation: u64) -> Option<&mut Session> {
        self.session
            .as_mut()
            .filter(|s| s.opened.generation == generation)
    }

    /// The file to look at now, when it is time. A save in place changes the file itself.
    pub(super) fn due_look(&mut self, now: Instant) -> Option<PathBuf> {
        let session = self.session.as_ref().filter(|_| self.saving.is_none())?;
        if self
            .looked
            .is_some_and(|t| now.saturating_duration_since(t) < WATCH_INTERVAL)
        {
            return None;
        }
        self.looked = Some(now);
        Some(session.opened.path.clone())
    }

    /// Whether the file being edited, which is at `path`, is another one on disk: `now`.
    pub(super) fn file_changed(&self, path: &Path, now: Option<FileIdentity>) -> bool {
        self.saving.is_none()
            && self
                .session
                .as_ref()
                .is_some_and(|s| s.opened.path == path && now != Some(s.opened.identity))
    }

    /// The session ends; `reason` is told to the listener when nobody asked for it.
    pub(super) fn end(&mut self, reason: Option<EditEnd>) -> Option<Session> {
        let session = self.session.take()?;
        session.cancel.store(true, Ordering::Relaxed);
        self.notices.extend(reason.map(Notice::Ended));
        Some(session)
    }
}

#[cfg(test)]
mod tests;
