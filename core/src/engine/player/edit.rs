//! The photo editor on the picture on screen: a session of adjustments shown live, with undo, and saved
//! on a worker. Nothing of it exists before [`Player::edit_begin`].
//!
//! - `session` is the state without mpv, `apply` what mpv gets of it, `work` the two workers, `folder`
//!   the session's files, `api` the calls of [`Player`]; the maths and the shaders are in `image::edit`.
//! - The picture stays loaded: the preview is two user hooks where mpv draws with them, and the numbers
//!   of one shader pass ([`Player::edit_pass`]) where the host draws mpv's picture itself (`render_api`,
//!   the same choice as for 360).
//! - A change only stores the new values and wakes the view thread, which brings mpv in line with the
//!   latest ones, so many changes in a row become one.
//! - The logical size of the view is that of the edited picture while the session is open; the view of
//!   the user (zoom and pan) works on it and the one from before comes back at the end.
//! - While it is open the turn, the projection, the clip, the slideshow, the HDR rendering and the
//!   sharper drawings of the viewer do nothing.
//!
//! Locks: `file`, then `v360_apply`, then one of the leaves `image_view`, `edit` or `shader_list`.
//! `edit_installed` belongs to `v360_apply` and is taken only while that is held (and at the end of
//! the player). `edit` is never held while another lock is taken or mpv is called.

use std::sync::Arc;

use super::*;
use crate::image::ImageFormat;
use crate::image::edit::preview::{Decoded, orientation_of_turn};
use crate::image::edit::{Adjustments, History};
use crate::image::rotate_file::FileIdentity;
use crate::image::save::{self, EditError, Refusal};

mod api;
mod apply;
mod folder;
mod session;
mod work;

pub use api::EditSave;
pub(super) use apply::Installed;
use folder::Folder;
pub(super) use folder::sweep;
pub(super) use session::EditSlot;
use session::{Change, Notice, Opened, Reduced, Session};
pub use session::{EditEnd, EditStart, EditState};
use work::Reading;

/// How often the event thread looks whether the file changed on disk.
const WATCH_INTERVAL: Duration = Duration::from_secs(1);

type EditResult<T> = std::result::Result<T, EditError>;

/// The picture that is loaded, as far as it matters here.
struct Subject {
    generation: u64,
    path: PathBuf,
    sniffed: crate::image::Sniffed,
    converted: bool,
}

/// What was read of its file before the session.
struct FileFacts {
    can_overwrite: std::result::Result<(), Refusal>,
    identity: FileIdentity,
    folder: Arc<Folder>,
}

fn refused(why: Refusal) -> EditError {
    EditError::NotEditable(why)
}

impl Shared {
    /// Whether a session is open.
    pub(super) fn editing(&self) -> bool {
        lock(&self.edit).session.is_some()
    }

    /// The loaded picture, when it can be edited as it is shown now. The caller holds `file`.
    fn edit_subject(&self, f: &FileCtx) -> EditResult<Subject> {
        if self.model_open() || !f.loaded || !f.is_image() || f.address.is_some() {
            return Err(refused(Refusal::NotAPicture));
        }
        if f.motion_play.is_some() {
            return Err(refused(Refusal::ClipPlaying));
        }
        if lock(&self.v360).projection.is_360() {
            return Err(refused(Refusal::SphereView));
        }
        let sniffed = f.image.ok_or_else(|| refused(Refusal::NotAPicture))?;
        if sniffed.animated {
            return Err(refused(Refusal::Animation));
        }
        let path = match &f.converted_from {
            Some(source) => source.clone(),
            None => self.mpv.get_property_string("path")?,
        };
        Ok(Subject {
            generation: f.generation,
            path: PathBuf::from(path),
            sniffed,
            converted: f.converted_from.is_some(),
        })
    }

    fn begin_edit(self: &Arc<Self>) -> EditResult<EditStart> {
        let subject = self.edit_subject(&lock(&self.file))?;
        if let Some(open) = lock(&self.edit).of(subject.generation) {
            return Ok(open.opened.start.clone());
        }
        // A turn that waits is in the file before the file is read.
        self.rotation_settle(&subject.path);
        let verdict = save::verdict(&subject.path);
        verdict.edit.map_err(refused)?;
        let facts = FileFacts {
            can_overwrite: verdict.overwrite,
            identity: FileIdentity::of(&subject.path)?,
            folder: Arc::new(Folder::create(&self.cache_dir)?),
        };

        let mut f = lock(&self.file);
        let now = self.edit_subject(&f)?;
        if now.generation != subject.generation {
            return Err(EditError::Changed);
        }
        if let Some(open) = lock(&self.edit).of(now.generation) {
            return Ok(open.opened.start.clone());
        }
        // A Blender file that is still being made ready would take the place of the picture later, and
        // the edits with it.
        self.cancel_blend();
        // The photo is edited as the SDR picture it is.
        self.drop_hdr_rendering(&mut f);
        let apply = lock(&self.v360_apply);
        let session = Session::new(self.edit_opened(now, facts)?);
        let start = session.opened.start.clone();
        let reading = Reading {
            generation: session.opened.generation,
            path: session.opened.path.clone(),
            cancel: Arc::clone(&session.cancel),
        };
        let size = session.shown_size();
        lock(&self.edit).session = Some(session);
        lock(&self.image_view).begin_edit(size, self.render_api);
        if self.push_edit_locked() {
            self.redraw_still();
        }
        self.apply_image_props_locked();
        lock(&self.slideshow).hold();
        drop(apply);
        drop(f);
        self.spawn_edit_reading(reading);
        self.repaint();
        Ok(start)
    }

    /// What the session starts from: the size and the orientation of the picture on screen, and the
    /// turn of the view that is not in the file.
    fn edit_opened(&self, subject: Subject, facts: FileFacts) -> EditResult<Opened> {
        // The orientation the file of a JPEG says now, and the turns that took it there since it was
        // loaded.
        let written = self.rotation_written(subject.generation);
        if written.is_some_and(|w| w.identity != facts.identity) {
            return Err(EditError::Changed);
        }
        let turns_of = |degrees: i64| degrees.rem_euclid(360) as u32 / 90;
        // Not known for a moment while mpv changes the track.
        let turned = self
            .mpv
            .get_property_i64("video-dec-params/rotate")
            .map_or_else(|_| lock(&self.image_view).source_rotation / 90, turns_of);
        let view_turns = self
            .mpv
            .get_property_i64("video-rotate")
            .map_or(0, turns_of);
        let primaries = self.mpv.get_property_string("video-params/primaries");
        let converted = primaries.is_ok_and(|p| {
            !matches!(
                p.as_str(),
                "" | "auto" | "bt.709" | "bt.601-525" | "bt.601-625"
            )
        });
        let base_turns = written.map_or(0, |w| w.turns);
        let own = !subject.converted
            && matches!(subject.sniffed.format, ImageFormat::Jpeg | ImageFormat::Png);
        let orientation = match written {
            Some(w) => w.orientation,
            None if own => subject.sniffed.orientation,
            // What libmpv or a converter made is upright after the turn mpv makes.
            None => orientation_of_turn(turned),
        };
        let pixels = self
            .mpv
            .get_property_node("video-params")
            .ok()
            .and_then(|node| super::image_view::decoded_size(&node));
        let logical = {
            let iv = lock(&self.image_view);
            iv.unrotated_size
                .map(|(w, h)| ((w.round() as u32, h.round() as u32), iv.rendering_ratio))
        };
        let (size, stored) = match (pixels, logical) {
            // A rendering with other pixels than the picture it stands for: the logical size counts.
            (Some(pixels), Some((logical, Some(_)))) => (pixels, logical),
            (Some(pixels), _) => (pixels, pixels),
            (None, Some((logical, _))) => (logical, logical),
            (None, None) => {
                return Err(
                    CoreError::InvalidArgument("the picture has no size yet".into()).into(),
                );
            }
        };
        let decoded = Decoded {
            size,
            orientation,
            turned,
            converted,
        };
        let source = Decoded {
            size: stored,
            ..decoded
        };
        Ok(Opened {
            generation: subject.generation,
            path: subject.path,
            identity: facts.identity,
            start: EditStart {
                size: source.upright(),
                can_overwrite: facts.can_overwrite,
                adjustments: Adjustments {
                    turns: ((view_turns + 4 - base_turns) % 4) as u8,
                    ..Adjustments::default()
                },
            },
            decoded,
            base_turns,
            folder: facts.folder,
        })
    }

    /// The session changed: the view thread (or the host) shows it. `fit`: the picture has another
    /// shape, so it is shown whole.
    fn edit_changed(&self, fit: bool) {
        let size = match lock(&self.edit).session.as_ref() {
            Some(session) => session.shown_size(),
            None => return,
        };
        lock(&self.image_view).set_edit_size(size, fit);
        self.wake_view();
        self.repaint();
    }

    /// Changes the history of the open session and shows the result; the adjustments after it.
    fn edit_history(&self, act: impl FnOnce(&mut History)) -> Option<Adjustments> {
        let (change, now) = {
            let mut slot = lock(&self.edit);
            let session = slot.session.as_mut()?;
            (session.change(act), session.adjustments().clone())
        };
        if change != Change::Nothing {
            self.edit_changed(change == Change::Turn);
        }
        Some(now)
    }

    /// The reduced picture and the adjustments, once the picture was read.
    fn edit_basis(&self) -> Option<(Arc<Reduced>, Adjustments)> {
        let slot = lock(&self.edit);
        let session = slot.session.as_ref()?;
        Some((session.reduced()?, session.adjustments().clone()))
    }

    /// The rendering mpv shows has `pixels` now.
    pub(super) fn edit_rendering_shown(&self, pixels: Option<(u32, u32)>) {
        let Some(pixels) = pixels else { return };
        let changed = lock(&self.edit)
            .session
            .as_mut()
            .is_some_and(|s| s.rendering_changed(pixels));
        if changed {
            self.edit_changed(false);
        }
    }

    /// Another file took the place of the one being edited (mpv has it; the caller holds `file`): the
    /// session is over. A save that runs goes on. What is in mpv goes when the new file starts, so the
    /// edited picture stays on screen until then.
    pub(super) fn edit_replaced(&self) {
        if lock(&self.edit).end(Some(EditEnd::OtherFile)).is_some() {
            self.wake_events();
        }
    }

    /// Ends the session: the viewer is as it was before, or shows the file again when it was
    /// overwritten.
    fn end_edit(&self, reason: Option<EditEnd>) {
        let session = {
            let f = lock(&self.file);
            let _apply = lock(&self.v360_apply);
            let Some(session) = lock(&self.edit).end(reason) else {
                return;
            };
            if session.backup.is_none() {
                self.restore_view(Some(session.opened.decoded.size));
            }
            let mut slideshow = lock(&self.slideshow);
            if slideshow.is_running() {
                slideshow.shown(Instant::now(), f.image_min_duration());
            }
            session
        };
        if session.backup.is_some() {
            self.show_saved_file(session.opened.generation, &session.opened.path);
        } else {
            // The sharper drawings are looked at again, and the events see to the HDR rendering.
            self.view_unsettled();
        }
        self.repaint();
    }

    /// The preview goes out of mpv and the view from before comes back. The caller holds `v360_apply`.
    fn restore_view(&self, pixels: Option<(u32, u32)>) {
        self.remove_edit_locked(true);
        lock(&self.image_view).end_edit(pixels);
        self.apply_image_props_locked();
    }

    /// Loads the file again that was overwritten, if it is still the one on screen.
    fn show_saved_file(&self, generation: u64, path: &Path) {
        if lock(&self.file).generation != generation {
            return;
        }
        if let Err(e) = self.load(path, None) {
            log::warn!("cannot show the saved picture: {e}");
            let _apply = lock(&self.v360_apply);
            self.restore_view(None);
        }
    }

    /// Event thread: tells the listener what happened and looks whether the file is still the one
    /// being edited.
    pub(super) fn check_edit(&self) {
        let (notices, watched) = {
            let mut slot = lock(&self.edit);
            (
                std::mem::take(&mut slot.notices),
                slot.due_look(Instant::now()),
            )
        };
        for notice in notices {
            self.tell_edit(notice);
        }
        if let Some(path) = watched {
            let now = FileIdentity::of(&path).ok();
            if lock(&self.edit).file_changed(&path, now) {
                self.end_edit(Some(EditEnd::FileChanged));
                self.wake_events();
            }
        }
    }

    fn tell_edit(&self, notice: Notice) {
        match notice {
            Notice::Ready(result) => {
                self.call_listener("on_edit_ready", |l| l.on_edit_ready(result));
            }
            Notice::Saved(result) => {
                self.call_listener("on_edit_saved", |l| l.on_edit_saved(result));
            }
            Notice::Ended(reason) => {
                self.call_listener("on_edit_ended", |l| l.on_edit_ended(reason));
            }
            Notice::Reload(generation, path) => self.show_saved_file(generation, &path),
        }
    }

    /// What a screenshot of the open session is made of: the file to read and what is shown of it.
    pub(super) fn edited_still(&self) -> Option<(PathBuf, Adjustments)> {
        let slot = lock(&self.edit);
        let session = slot.session.as_ref()?;
        Some((session.original().to_path_buf(), session.shown()))
    }
}
