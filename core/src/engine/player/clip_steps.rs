//! Stepping through a folder skips the `.mov` that is the clip of the Live Photo beside it. The
//! playlist panel still lists it, and opening it from there plays it as the video it is.

use super::hand_over::Step;
use super::*;
use crate::image::motion::{clip_belongs_to, photos_beside};

impl Shared {
    /// Moves the playlist to the next (or previous) entry that is not the clip of a photo and
    /// returns it; `None`, with the playlist where it was, when there is none. A movie is read only
    /// when a photo of its folder has its name, and what is found stays with the playlist.
    /// `step`: the playlist of a file opened after it began is left alone.
    pub(super) fn step_playlist(&self, forward: bool, step: Option<Step>) -> Option<PathBuf> {
        let stands = |f: &FileCtx| step.is_none_or(|step| self.step_stands(f, step));
        let (start, count) = {
            let f = lock(&self.file);
            let playlist = f.playlist.as_ref()?;
            (playlist.index(), playlist.items().len())
        };
        for _ in 0..count {
            let (target, photos) = {
                let mut f = lock(&self.file);
                if !stands(&f) {
                    return None;
                }
                let playlist = f.playlist.as_mut()?;
                let moved = if forward {
                    playlist.next()
                } else {
                    playlist.previous()
                };
                let Some(target) = moved.map(Path::to_path_buf) else {
                    break;
                };
                match playlist.remembered_clip(&target) {
                    Some(false) => return Some(target),
                    Some(true) => continue,
                    None => {}
                }
                let photos = photos_beside(&target, playlist.items());
                (target, photos)
            };
            if photos.is_empty() {
                return Some(target);
            }
            // Read without the lock: it opens the files.
            let is_clip = photos.iter().any(|photo| clip_belongs_to(&target, photo));
            {
                let mut f = lock(&self.file);
                if !stands(&f) {
                    return None;
                }
                if let Some(playlist) = f.playlist.as_mut() {
                    playlist.remember_clip(target.clone(), is_clip);
                }
            }
            if !is_clip {
                return Some(target);
            }
        }
        let mut f = lock(&self.file);
        if stands(&f)
            && let Some(playlist) = f.playlist.as_mut()
            && playlist.index() != start
            && start < playlist.items().len()
        {
            playlist.select(start);
        }
        None
    }
}
