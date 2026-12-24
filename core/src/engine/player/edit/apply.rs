//! The preview in mpv: what a session puts into mpv's options, and taking it out again.
//!
//! Where mpv draws with user hooks the two hooks of `image::edit::preview` are in `glsl-shaders` for the
//! whole session, doing nothing while nothing is changed, so the first change is only a number. Where
//! the host draws, mpv only keeps the turn the session started with. All of it is done with
//! [`Shared::v360_apply`] held.

use std::sync::Arc;

use super::super::*;
use super::folder::Folder;
use crate::image::edit::preview::{Place, View, colour_hook, geometry_hook, hook_options};

/// How the names of the parameters of the editor's hooks start.
const OPTIONS: &str = "edit_";
const ROTATE: &str = "file-local-options/video-rotate";
/// `no`: the picture fills the window whatever its shape, and zoom and pan do nothing.
const KEEP_ASPECT: &str = "file-local-options/keepaspect";
const GAMUT: &str = "gamut-mapping-mode";
const SLOPE: &str = "sigmoid-slope";

/// What of a session is in mpv, with what was there before.
#[derive(Debug)]
pub(in super::super) struct Installed {
    generation: u64,
    rotate: String,
    keep_aspect: String,
    place: Place,
    /// `None` where the host draws.
    hooks: Option<Hooks>,
}

#[derive(Debug)]
struct Hooks {
    folder: Arc<Folder>,
    geometry: String,
    /// The colour hook in the list and the one it replaced, which mpv may still be reading.
    colour: String,
    replaced: Option<String>,
    curves_revision: u64,
    options: String,
    gamut: String,
    slope: String,
}

/// What the preview needs of the session, read at once.
struct Wanted {
    generation: u64,
    place: Place,
    options: String,
    curves_revision: u64,
    /// The text of the colour hook, when the curves are not those of `had`.
    colour: Option<String>,
    folder: Arc<Folder>,
}

fn hook_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Writes the text of a hook into the session's folder and gives its path as mpv takes it. A new curve
/// is a new file: mpv reads a hook once and keeps it by its path.
fn write_hook(folder: &Folder, name: &str, text: &str) -> Result<String> {
    let path = folder.file(name);
    std::fs::write(&path, text)?;
    Ok(hook_path(&path))
}

impl Shared {
    /// What the session on screen wants in mpv; `None` without one, or while its picture is not the
    /// one on screen. Takes `image_view` and `edit` one after the other.
    fn edit_wanted(&self, had: Option<u64>) -> Option<Wanted> {
        let (generation, view) = {
            let iv = lock(&self.image_view);
            if !iv.usable() || iv.edit.is_none() {
                return None;
            }
            // Before the first size of the window is known nothing is seen either.
            (iv.generation, iv.on_surface())
        };
        let view = view.unwrap_or(View {
            picture: [0.0, 0.0, 1.0, 1.0],
            surface: (1.0, 1.0),
        });
        let mut slot = lock(&self.edit);
        let session = slot.of(generation)?;
        let space = session.space();
        let frame = session.frame(&space);
        let curves_revision = session.curves_revision();
        Some(Wanted {
            generation,
            place: frame.place(),
            options: hook_options(&frame.hook_numbers(&view)),
            curves_revision,
            colour: (had != Some(curves_revision)).then(|| colour_hook(&frame.curve_table())),
            folder: Arc::clone(&session.opened.folder),
        })
    }

    /// Brings mpv in line with the session. True when the picture must be drawn again for it, which
    /// the caller asks once it has set the zoom and pan too. Caller holds `v360_apply`.
    pub(in super::super) fn push_edit_locked(&self) -> bool {
        let mut installed = lock(&self.edit_installed);
        let had = installed
            .as_ref()
            .and_then(|i| i.hooks.as_ref())
            .map(|h| h.curves_revision);
        let Some(wanted) = self.edit_wanted(had) else {
            return false;
        };
        let pushed = match installed.as_mut() {
            Some(i) if i.generation == wanted.generation => self.update_edit(i, wanted),
            _ => {
                // The leftovers of a session of a file that has gone.
                if let Some(old) = installed.take() {
                    self.take_out(old, false);
                }
                self.install_edit(wanted).map(|new| {
                    *installed = Some(new);
                    true
                })
            }
        };
        pushed.unwrap_or_else(|e| {
            log::warn!("cannot show the edited picture: {e}");
            false
        })
    }

    fn install_edit(&self, wanted: Wanted) -> Result<Installed> {
        let read = |name: &str| self.mpv.get_property_string(name);
        let mut installed = Installed {
            generation: wanted.generation,
            rotate: read("video-rotate")?,
            keep_aspect: read("keepaspect")?,
            place: Place {
                turns: u32::MAX,
                moved: false,
            },
            hooks: None,
        };
        if self.render_api {
            self.set_turns(wanted.place.turns)?;
            installed.place = wanted.place;
            return Ok(installed);
        }
        let (gamut, slope) = (read(GAMUT)?, read(SLOPE)?);
        let folder = Arc::clone(&wanted.folder);
        let geometry = write_hook(&folder, "geometry.glsl", &geometry_hook())?;
        installed.hooks = Some(Hooks {
            folder,
            geometry,
            colour: String::new(),
            replaced: None,
            curves_revision: 0,
            options: String::new(),
            gamut,
            slope,
        });
        // Colours the screen cannot show are clipped, so that the way to the file's colours and back
        // changes nothing.
        let done = self
            .mpv
            .set_property_string(GAMUT, "clip")
            .and_then(|()| self.update_edit(&mut installed, wanted));
        match done {
            Ok(_) => Ok(installed),
            Err(e) => {
                self.take_out(installed, true);
                Err(e)
            }
        }
    }

    fn set_turns(&self, turns: u32) -> Result<()> {
        self.mpv
            .set_property_string(ROTATE, &(turns * 90).to_string())
    }

    fn update_edit(&self, installed: &mut Installed, wanted: Wanted) -> Result<bool> {
        let Some(hooks) = installed.hooks.as_mut() else {
            // The host's pass makes every change.
            return Ok(false);
        };
        let mut changed = false;
        // The numbers first: a hook that comes in finds its own.
        if hooks.options != wanted.options {
            self.set_shader_options(OPTIONS, &wanted.options)?;
            hooks.options = wanted.options;
            changed = true;
        }
        if let Some(text) = wanted.colour {
            let name = format!("colour-{}.glsl", wanted.curves_revision);
            let colour = write_hook(&hooks.folder, &name, &text)?;
            let geometry = &hooks.geometry;
            self.edit_shader_list(|list| {
                list.retain(|entry| *entry != hooks.colour && entry != geometry);
                list.extend([geometry.clone(), colour.clone()]);
            })?;
            let older = hooks
                .replaced
                .replace(std::mem::replace(&mut hooks.colour, colour));
            if let Some(older) = older.filter(|path| !path.is_empty()) {
                let _ = std::fs::remove_file(older);
            }
            hooks.curves_revision = wanted.curves_revision;
            changed = true;
        }
        if installed.place.moved != wanted.place.moved {
            let keep = if wanted.place.moved {
                "no"
            } else {
                &installed.keep_aspect
            };
            self.mpv.set_property_string(KEEP_ASPECT, keep)?;
            installed.place.moved = wanted.place.moved;
            changed = true;
        }
        if installed.place.turns != wanted.place.turns {
            self.set_turns(wanted.place.turns)?;
            installed.place.turns = wanted.place.turns;
            changed = true;
        }
        Ok(changed)
    }

    /// Takes the preview out of mpv. `same_file`: the picture is still loaded, so its own turn and shape
    /// come back and it is drawn again. Does nothing when nothing is in. Caller holds `v360_apply`.
    pub(in super::super) fn remove_edit_locked(&self, same_file: bool) {
        if let Some(installed) = lock(&self.edit_installed).take() {
            self.take_out(installed, same_file);
        }
    }

    fn take_out(&self, installed: Installed, same_file: bool) {
        let note = |what: &str, result: Result<()>| {
            if let Err(e) = result {
                log::warn!("cannot put {what} back after editing: {e}");
            }
        };
        if let Some(hooks) = &installed.hooks {
            note(
                "the shaders",
                self.edit_shader_list(|list| {
                    list.retain(|entry| *entry != hooks.colour && *entry != hooks.geometry);
                }),
            );
            note("the shader options", self.set_shader_options(OPTIONS, ""));
            note(
                "the gamut mapping",
                self.mpv.set_property_string(GAMUT, &hooks.gamut),
            );
        }
        if same_file {
            note(
                "the shape",
                self.mpv
                    .set_property_string(KEEP_ASPECT, &installed.keep_aspect),
            );
            note(
                "the turn",
                self.mpv.set_property_string(ROTATE, &installed.rotate),
            );
        }
        if let Some(hooks) = &installed.hooks {
            self.redraw_still_with(&hooks.slope);
        }
    }

    /// The preview of a session that is over goes out of mpv: before a new file starts, or when none
    /// comes. Cheap when there is none.
    pub(in super::super) fn clear_finished_edit(&self) {
        let _apply = lock(&self.v360_apply);
        if !self.editing() {
            self.remove_edit_locked(false);
        }
    }
}
