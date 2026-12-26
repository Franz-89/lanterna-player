//! The photo editor's calls on [`Player`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::super::*;
use super::session::{EditStart, EditState, Reduced};
use super::work::Job;
use super::{EditResult, refused};
use crate::image::edit::preview::uniforms;
use crate::image::edit::{
    Adjustments, EditPass, Histogram, History, auto_enhance, auto_white, white_from_point,
};
use crate::image::save::{self, CopyProposal, Dropped, EditError, Refusal};

/// Where [`Player::edit_save`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditSave {
    /// A new file beside the original.
    Copy,
    /// The place of the original.
    Overwrite,
}

impl Player {
    /// Opens the photo editor on the picture on screen and returns at once with what is known. A
    /// worker then reads the picture for the histogram and the automatic values and calls
    /// `on_edit_ready`; every adjustment works before that. A turn of the viewer that is not in the
    /// file yet is written first (JPEG, HEIC, TIFF) or becomes the first turn of the session (other
    /// formats).
    /// Opening it again while it is open gives the same answer.
    pub fn edit_begin(&self) -> EditResult<EditStart> {
        self.alive()?;
        self.shared.begin_edit()
    }

    /// The open session, `None` when there is none.
    pub fn edit_state(&self) -> Option<EditState> {
        let slot = lock(&self.shared.edit);
        let saving = slot.saving.is_some();
        slot.session.as_ref().map(|s| s.state(saving))
    }

    /// Shows these adjustments (values out of range are limited). Cheap: many calls while a slider
    /// is dragged become one picture. Everything from the first call on is one step of the history
    /// until [`Player::edit_commit`]. Like every call below it does nothing without a session.
    pub fn edit_set(&self, adjustments: Adjustments) -> Result<()> {
        self.alive()?.edit_history(|h| h.set(adjustments));
        Ok(())
    }

    /// A gesture starts: what follows until [`Player::edit_commit`] is one step to undo.
    pub fn edit_begin_gesture(&self) -> Result<()> {
        self.alive()?.edit_history(History::begin);
        Ok(())
    }

    /// The gesture ended. A step is kept only when something changed.
    pub fn edit_commit(&self) -> Result<()> {
        self.alive()?.edit_history(History::commit);
        Ok(())
    }

    /// Back one step (an open gesture is dropped instead). Returns the adjustments now.
    pub fn edit_undo(&self) -> Result<Option<Adjustments>> {
        Ok(self.alive()?.edit_history(|h| {
            h.undo();
        }))
    }

    /// The step undone last again. Returns the adjustments now.
    pub fn edit_redo(&self) -> Result<Option<Adjustments>> {
        Ok(self.alive()?.edit_history(|h| {
            h.redo();
        }))
    }

    /// Every adjustment back to neutral, as one step. Returns the adjustments now.
    pub fn edit_reset(&self) -> Result<Option<Adjustments>> {
        Ok(self.alive()?.edit_history(History::reset))
    }

    /// Shows the colours of the original while `on`; turn, mirror, straightening and crop stay, so the
    /// two pictures lie on each other.
    pub fn edit_compare(&self, on: bool) -> Result<()> {
        let s = self.alive()?;
        let changed = lock(&s.edit)
            .session
            .as_mut()
            .is_some_and(|session| session.set_comparing(on));
        if changed {
            s.edit_changed(false);
        }
        Ok(())
    }

    /// The crop tool opened or closed: while it is open the whole picture is shown, turned and
    /// straightened but not cut, and the host draws the frame ([`Player::edit_picture_rect`]).
    pub fn edit_crop_tool(&self, open: bool) -> Result<()> {
        let s = self.alive()?;
        let changed = lock(&s.edit)
            .session
            .as_mut()
            .is_some_and(|session| session.set_crop_tool(open));
        if changed {
            s.edit_changed(true);
        }
        Ok(())
    }

    /// Where the edited picture lies on the surface: left, top, width and height in physical pixels
    /// from the top left corner (parts of it may be outside). `None` without a session.
    pub fn edit_picture_rect(&self) -> Option<[f64; 4]> {
        let iv = lock(&self.shared.image_view);
        iv.edit.as_ref()?;
        iv.on_surface().map(|view| view.picture)
    }

    /// The histogram of the edited picture, cropped as it is; `None` until the picture was read. It is
    /// worked out on the calling thread (some milliseconds) and kept until something changes.
    pub fn edit_histogram(&self) -> Option<Arc<Histogram>> {
        let (reduced, adjustments, revision) = {
            let slot = lock(&self.shared.edit);
            let session = slot.session.as_ref()?;
            if let Some(kept) = session.histogram() {
                return Some(kept);
            }
            (
                session.reduced()?,
                session.adjustments().clone(),
                session.revision(),
            )
        };
        let histogram = Arc::new(reduced.histogram(&adjustments)?);
        if let Some(session) = lock(&self.shared.edit).session.as_mut() {
            session.keep_histogram(revision, Arc::clone(&histogram));
        }
        Some(histogram)
    }

    fn edit_from_picture(
        &self,
        act: impl FnOnce(&Reduced, &mut Adjustments),
    ) -> Result<Option<Adjustments>> {
        let s = self.alive()?;
        let Some((reduced, mut adjustments)) = s.edit_basis() else {
            return Ok(None);
        };
        act(&reduced, &mut adjustments);
        Ok(s.edit_history(|h| h.change(adjustments)))
    }

    /// Sets temperature and tint from the whole picture, as one step. Returns the adjustments now;
    /// `None` (and no change) until the picture was read.
    pub fn edit_auto_white(&self) -> Result<Option<Adjustments>> {
        self.edit_from_picture(|picture, a| {
            let white = auto_white(&picture.pixels, &picture.space);
            (a.temperature, a.tint) = (white.temperature, white.tint);
        })
    }

    /// Sets temperature and tint so that the picture at (`x`, `y`) is grey, as one step: 0 to 1 across
    /// and down the picture as it is shown (see [`Player::edit_picture_rect`]). Returns as
    /// [`Player::edit_auto_white`].
    pub fn edit_white_at(&self, x: f64, y: f64) -> Result<Option<Adjustments>> {
        check_finite(x)?;
        check_finite(y)?;
        let shown = match lock(&self.alive()?.edit).session.as_ref() {
            Some(session) => session.shown(),
            None => return Ok(None),
        };
        self.edit_from_picture(|picture, a| {
            let (px, py) = picture.pixel_at(&shown, x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
            let white = white_from_point(&picture.pixels, &picture.space, px, py);
            (a.temperature, a.tint) = (white.temperature, white.tint);
        })
    }

    /// Sets levels, exposure and the rest of the automatic enhancement, as one step. Returns as
    /// [`Player::edit_auto_white`].
    pub fn edit_enhance(&self) -> Result<Option<Adjustments>> {
        self.edit_from_picture(|picture, a| {
            auto_enhance(&picture.pixels, &picture.space).apply_to(a);
        })
    }

    /// Saves the picture with the adjustments of now on a worker; `on_edit_saved` tells the end. The
    /// session stays open and can go on meanwhile. After an overwrite later saves still start from
    /// the original pixels, and closing the editor shows the new file. One save at a time. A save
    /// goes on when another file is opened.
    pub fn edit_save(&self, to: EditSave) -> EditResult<()> {
        self.save_session(to, None)
    }

    /// [`Player::edit_save`] as a copy in the file the user chose, for a picture whose folder cannot
    /// be written. An existing file is replaced; the original never is, and the name has to say the
    /// format ([`Player::edit_copy_proposal`]).
    pub fn edit_save_to(&self, target: &Path) -> EditResult<()> {
        self.save_session(EditSave::Copy, Some(target.to_path_buf()))
    }

    /// What to offer in a save dialog when no copy can be written beside the picture; `None` when it
    /// can, or without a session. `stays_beside` answers, for the path of the picture, whether a new
    /// file in its folder reaches the user (it does not beside a file lent by a document portal).
    pub fn edit_copy_proposal(&self, stays_beside: &dyn Fn(&Path) -> bool) -> Option<CopyProposal> {
        let path = lock(&self.shared.edit)
            .session
            .as_ref()?
            .opened
            .path
            .clone();
        save::copy_proposal(&path, stays_beside(&path))
    }

    fn save_session(&self, to: EditSave, chosen: Option<PathBuf>) -> EditResult<()> {
        self.alive()?;
        let job = {
            let slot = lock(&self.shared.edit);
            let session = slot
                .session
                .as_ref()
                .ok_or_else(|| refused(Refusal::NotAPicture))?;
            let opened = &session.opened;
            if to == EditSave::Overwrite {
                opened
                    .start
                    .can_overwrite
                    .map_err(EditError::NotOverwritable)?;
            }
            Job {
                generation: opened.generation,
                path: opened.path.clone(),
                adjustments: session.adjustments().clone(),
                expected: (to == EditSave::Overwrite).then_some(opened.identity),
                chosen,
                backup: session.backup.clone(),
                folder: Arc::clone(&opened.folder),
            }
        };
        self.shared.spawn_edit_save(job)
    }

    /// What the saved picture would lack of the original (HDR, face regions, texts...), so that the
    /// app can warn before an overwrite. Reads the file on the calling thread. Empty without a session.
    pub fn edit_will_lack(&self) -> EditResult<Vec<Dropped>> {
        self.alive()?;
        let (original, adjustments) = match lock(&self.shared.edit).session.as_ref() {
            Some(s) => (s.original().to_path_buf(), s.adjustments().clone()),
            None => return Ok(Vec::new()),
        };
        save::will_lack(&original, &adjustments)
    }

    /// Stops a save that runs: nothing is written and `on_edit_saved` says it was cancelled.
    pub fn edit_cancel_save(&self) {
        if let Some(saving) = lock(&self.shared.edit).saving.as_ref() {
            saving.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Closes the editor. What was not saved is gone; the picture, its turn, zoom and pan and mpv's
    /// options are as they were before, or the new file is shown when it was overwritten.
    pub fn edit_end(&self) -> Result<()> {
        self.alive()?.end_edit(None);
        Ok(())
    }

    /// For a host that draws mpv's picture itself (`render_api`): what its editing pass needs to draw
    /// the session on a surface of `width` x `height` pixels. `None` without a session (the host draws
    /// as always) and for a player that draws by itself. Ask before each frame: a change asks for one
    /// through [`RenderHost::on_frame_ready`]. While there is a pass the size given here is the
    /// surface's, not the one of [`Player::render_frame`], which draws into the pass's texture.
    pub fn edit_pass(&self, width: u32, height: u32) -> Option<EditPass> {
        let s = self.alive().ok()?;
        if !s.render_api || width == 0 || height == 0 || !s.editing() {
            return None;
        }
        let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        *lock(&s.surface) = Some((side(width), side(height)));
        s.set_viewport(f64::from(width), f64::from(height));
        let view = lock(&s.image_view).on_surface()?;
        let mut slot = lock(&s.edit);
        let session = slot.session.as_mut()?;
        let curves = session.pass_curves();
        let space = session.space();
        let frame = session.frame(&space);
        Some(EditPass {
            picture: frame.pass_picture(),
            uniforms: uniforms(frame.pass_numbers(&view)),
            curves,
            revision: session.revision(),
        })
    }
}
