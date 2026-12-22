//! Log colours: the conversion of a flat camera recording to Rec.709, chosen per file.
//!
//! The conversion is a GLSL hook (see `media::log_video::shader`) that mpv runs on the picture, plus a
//! video filter that tells mpv the picture is Rec.709 afterwards, so nothing is tone-mapped twice whatever
//! the file's own tags say (a log file is often tagged BT.709, BT.2020 or HLG). Both belong to the player
//! and are added to and removed from mpv's global lists, next to the 360 shader.

use super::*;
use crate::media::log_video::shader::{SourceRange, bits_of_pixel_format};
use crate::media::log_video::{LogColors, cache, cube, shader};
use std::time::Instant;

/// Label of the video filter that retags the picture.
const FILTER_LABEL: &str = "@lanterna-log";
/// The retagging filter: after the hook the picture is a Rec.709 signal. mpv shows it the way it shows
/// any Rec.709 video. mpv 0.41 keeps the light and the peak of a file tagged HLG or PQ when only the
/// curve changes, and tone-maps the converted picture once more: both are named here.
const FILTER: &str = "@lanterna-log:format=primaries=bt.709:gamma=bt.1886:light=display:sig-peak=1";
/// The same for an mpv without `sig-peak`, which later versions replace by the peak in nits.
const FILTER_MAX_LUMA: &str =
    "@lanterna-log:format=primaries=bt.709:gamma=bt.1886:light=display:max-luma=203";

/// What is in mpv's lists now.
#[derive(Debug)]
pub(super) struct LogApplied {
    /// The conversion on the picture now. A remembered table that could not be loaded is not here: this is
    /// what the user sees, the resume store holds what is remembered.
    pub(super) choice: LogColors,
    /// The hook file in mpv's `glsl-shaders`.
    shader: Option<String>,
    /// The retagging filter is in `vf`.
    filter: bool,
    /// How the built-in hook in `shader` reads the samples. Starts as what mpv assumes for a file that
    /// says nothing; the first video parameters of the load correct it.
    pub(super) range: SourceRange,
}

impl LogApplied {
    /// The picture is retagged as Rec.709 on its way to the screen.
    pub(super) fn has_filter(&self) -> bool {
        self.filter
    }
}

impl Default for LogApplied {
    fn default() -> Self {
        LogApplied {
            choice: LogColors::Off,
            shader: None,
            filter: false,
            range: SourceRange::default(),
        }
    }
}

/// The reason a `.cube` file cannot be used, as shown to the user.
pub(super) fn lut_error(e: &cube::CubeError) -> CoreError {
    CoreError::InvalidArgument(e.to_string())
}

/// Which load a choice was made for.
enum Load {
    Any,
    At(Instant),
    Generation(u64),
}

/// Pixel format names of hardware surfaces: they say nothing about the depth of the samples.
fn is_hardware_format(name: &str) -> bool {
    [
        "d3d11",
        "d3d12",
        "dxva2",
        "vaapi",
        "vdpau",
        "videotoolbox",
        "cuda",
        "mediacodec",
        "drm",
        "vulkan",
        "opengl",
        "mmal",
        "qsv",
        "amf",
    ]
    .iter()
    .any(|h| name.starts_with(h))
}

impl Shared {
    /// Changes mpv's `glsl-shaders` as one list, under one lock: the log hook and the 360 shader both
    /// edit it, and each must keep the other's entry. The list is set as an array, so a path keeps
    /// every character it has.
    pub(super) fn edit_shader_list(&self, edit: impl FnOnce(&mut Vec<String>)) -> Result<()> {
        let _guard = lock(&self.shader_list);
        let mut list = self.mpv.get_property_string_list("glsl-shaders")?;
        edit(&mut list);
        self.mpv.set_property_string_list("glsl-shaders", &list)
    }

    /// What the picture of the loaded file declares: the range when it says one, the sample depth when
    /// the decoder reports it. `None` for what is not known yet.
    fn source_range(&self, known: SourceRange) -> SourceRange {
        let mut range = known;
        match self
            .mpv
            .get_property_string("video-params/colorlevels")
            .as_deref()
        {
            Ok("limited") => range.limited = true,
            Ok("full") => range.limited = false,
            // "auto": the file says nothing yet; mpv's own guess (limited) stays.
            _ => {}
        }
        let format = self
            .mpv
            .get_property_string("video-params/hw-pixelformat")
            .or_else(|_| self.mpv.get_property_string("video-params/pixelformat"));
        if let Ok(name) = format
            && !is_hardware_format(&name)
            && let Some(bits) = bits_of_pixel_format(&name)
        {
            range.bits = bits;
        }
        range
    }

    /// Puts `choice` into mpv: the hook and the retagging filter together. On an error everything is as
    /// it was before the call.
    pub(super) fn show_log_colors(&self, choice: &LogColors, range: SourceRange) -> Result<()> {
        let text = match choice {
            LogColors::Off => None,
            LogColors::Profile(p) => Some(shader::builtin(*p, range)),
            LogColors::Lut(path) => {
                let table = cube::read_file(path).map_err(|e| lut_error(&e))?;
                Some(shader::lut(&table))
            }
        };
        let mut applied = lock(&self.log);
        let before = (applied.shader.clone(), applied.filter);
        let path = match &text {
            Some(text) => {
                let active: Vec<&Path> = before.0.iter().map(Path::new).collect();
                Some(
                    cache::store(&self.data_dir, text, &active)?
                        .to_string_lossy()
                        .into_owned(),
                )
            }
            None => None,
        };
        let want_filter = path.is_some();
        if path != before.0 {
            let (old, new) = (before.0.clone(), path.clone());
            self.edit_shader_list(|list| {
                list.retain(|entry| Some(entry) != old.as_ref() && Some(entry) != new.as_ref());
                if let Some(new) = new {
                    // First: the conversion runs before the 360 shader.
                    list.insert(0, new);
                }
            })?;
        }
        if want_filter != before.1 {
            let result = if want_filter {
                self.mpv
                    .command(&["vf", "add", FILTER])
                    .or_else(|_| self.mpv.command(&["vf", "add", FILTER_MAX_LUMA]))
            } else {
                self.mpv.command(&["vf", "remove", FILTER_LABEL])
            };
            if let Err(e) = result {
                // The hook without the retag (or the retag without the hook) would show wrong colours:
                // the list goes back to what it was.
                let (old, new) = (before.0.clone(), path.clone());
                let _ = self.edit_shader_list(|list| {
                    list.retain(|entry| Some(entry) != new.as_ref() && Some(entry) != old.as_ref());
                    if let Some(old) = old {
                        list.insert(0, old);
                    }
                });
                return Err(e);
            }
        }
        applied.shader = path;
        applied.filter = want_filter;
        applied.choice = choice.clone();
        applied.range = range;
        Ok(())
    }

    /// A load failed: the conversion goes out of mpv's lists, so nothing stays tagged or shaded for a file
    /// that is not there. What the file remembers is untouched.
    pub(super) fn clear_log_colors(&self) {
        if let Err(e) = self.show_log_colors(&LogColors::Off, SourceRange::default()) {
            log::warn!("cannot take the log colours out: {e}");
        }
    }

    /// Before a file starts (hook `on_preloaded`): the file's remembered choice goes in, or the
    /// conversion goes out for a file that is not video. Returns what went wrong, if the remembered
    /// table cannot be used: the file plays without it.
    pub(super) fn restore_log_colors(
        &self,
        profile: MediaProfile,
        key: Option<&str>,
    ) -> Option<(String, String)> {
        let stored = if profile.log_colors {
            key.and_then(|k| lock(&self.resume).log_colors(k))
                .and_then(|id| LogColors::from_id(&id))
        } else {
            None
        }
        .unwrap_or_default();
        // The new file's own range is not known yet: it starts from what mpv assumes, and the first
        // video parameters of the load correct it.
        let range = SourceRange::default();
        match self.show_log_colors(&stored, range) {
            Ok(()) => None,
            Err(e) => {
                log::warn!("log colours are not applied: {e}");
                self.clear_log_colors();
                let file = stored
                    .lut_path()
                    .map(|p| {
                        p.file_name()
                            .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into())
                    })
                    .unwrap_or_default();
                let reason = match e {
                    CoreError::InvalidArgument(reason) => reason,
                    other => other.to_string(),
                };
                Some((file, reason))
            }
        }
    }

    /// The video parameters of the load are known or changed (and at FILE_LOADED): a built-in hook written
    /// for another range or depth is replaced. A table takes the picture as mpv delivers it and needs
    /// nothing.
    pub(super) fn sync_log_range(&self) {
        let (choice, installed) = {
            let applied = lock(&self.log);
            (applied.choice.clone(), applied.range)
        };
        if !matches!(choice, LogColors::Profile(_)) {
            return;
        }
        let now = self.source_range(installed);
        if now != installed
            && let Err(e) = self.show_log_colors(&choice, now)
        {
            log::warn!("cannot adjust the log colours to the file's range: {e}");
        }
    }
}

impl Player {
    /// The log-colour conversion on the picture of the loaded file; [`LogColors::Off`] for a file without
    /// a choice, for anything that is not video, and for a remembered table that could not be loaded
    /// (the file remembers it, the picture does not have it).
    pub fn log_colors(&self) -> LogColors {
        let Ok(s) = self.alive() else {
            return LogColors::Off;
        };
        let f = lock(&s.file);
        if !f.loaded || !f.profile().is_some_and(|p| p.log_colors) {
            return LogColors::Off;
        }
        lock(&s.log).choice.clone()
    }

    /// Converts the loaded video from log to Rec.709, and remembers the choice for this file. A `.cube`
    /// file that cannot be used is an error and changes nothing. Does nothing for a file that is not
    /// video. Choosing the table that is already active loads it again.
    pub fn set_log_colors(&self, choice: LogColors) -> Result<()> {
        self.set_log_colors_for(Load::Any, choice)
    }

    /// [`Player::set_log_colors`] for the load that reported `loaded_at` in its [`MediaInfo`]: a choice
    /// made for a file that has been replaced since (a queued menu action, a file dialog that returns
    /// after the next episode started) is dropped without error.
    pub fn set_log_colors_for_load(&self, loaded_at: Instant, choice: LogColors) -> Result<()> {
        self.set_log_colors_for(Load::At(loaded_at), choice)
    }

    /// The same for the load that had [`Player::file_generation`] `generation` (for hosts that do not
    /// carry the [`MediaInfo`] around).
    pub fn set_log_colors_for_generation(&self, generation: u64, choice: LogColors) -> Result<()> {
        self.set_log_colors_for(Load::Generation(generation), choice)
    }

    /// Returns once the picture on screen has the log colours that are set, for a host that then reads what
    /// mpv puts out (at the end of a file a change takes some tenths of a second), or after 2 s. Not on the
    /// GL thread.
    pub fn wait_for_log_colors(&self) {
        if let Ok(s) = self.alive() {
            s.wait_for_log_colors();
        }
    }

    fn set_log_colors_for(&self, load: Load, choice: LogColors) -> Result<()> {
        let s = self.alive()?;
        let f = lock(&s.file);
        if s.stop.load(Ordering::SeqCst) {
            return Err(CoreError::Shutdown);
        }
        if !f.loaded || !f.profile().is_some_and(|p| p.log_colors) {
            return Ok(());
        }
        let current = match load {
            Load::Any => true,
            Load::At(at) => f.is_loaded_at(at),
            Load::Generation(generation) => f.generation == generation,
        };
        if !current {
            return Ok(());
        }
        let installed = lock(&s.log).range;
        s.show_log_colors(&choice, s.source_range(installed))?;
        if let Some(key) = f.key.as_deref() {
            let id = (!choice.is_off()).then(|| choice.id());
            lock(&s.resume).set_log_colors(key, id);
        }
        Ok(())
    }
}
