//! Audio, subtitle, picture and settings controls, and raw mpv access.

use super::*;

pub(super) fn spdif_codecs(enabled: bool) -> &'static str {
    if enabled {
        "ac3,eac3,dts,dts-hd,truehd"
    } else {
        ""
    }
}

pub(super) fn bitstream_output(format: Option<&str>) -> bool {
    format.is_some_and(|name| name.starts_with("spdif-"))
}

impl Player {
    /// Forces a display aspect ratio (width / height); `None` restores the file's own.
    pub fn set_aspect_override(&self, ratio: Option<f64>) -> Result<()> {
        let Some(s) = self.playing()? else {
            return Ok(());
        };
        match ratio {
            Some(r) if r.is_finite() && r > 0.0 => s
                .mpv
                .set_property_string("video-aspect-override", &format!("{r:.6}")),
            Some(_) => Err(CoreError::InvalidArgument(
                "aspect ratio must be positive".into(),
            )),
            None => s.mpv.set_property_string("video-aspect-override", "no"),
        }
    }

    pub fn select_audio(&self, id: i64) -> Result<()> {
        let s = self.alive()?;
        s.change_file_preferences(
            |mpv| mpv.set_property_i64("aid", id),
            |prefs| prefs.audio_track = Some(id),
        )
    }

    /// `None` turns subtitles off.
    pub fn select_subtitle(&self, id: Option<i64>) -> Result<()> {
        let s = self.alive()?;
        let file = lock(&s.file);
        if file.loaded {
            s.select_primary_subtitle(&file, id)?;
            s.remember_primary_subtitle(&file, id);
        }
        Ok(())
    }

    /// Hides the original subtitles while their translation is on its way, or shows them again.
    pub fn set_subtitle_visibility(&self, visible: bool) -> Result<()> {
        let Some(s) = self.playing()? else {
            return Ok(());
        };
        let _options = s.lock_to_set("sub-visibility");
        s.mpv
            .set_property_string("sub-visibility", if visible { "yes" } else { "no" })
    }

    /// The current file's remembered preferences, independent of the resume position setting.
    pub fn file_preferences(&self) -> FilePrefs {
        let f = lock(&self.shared.file);
        self.shared
            .file_preferences(f.key.as_deref().filter(|_| f.loaded))
    }

    /// Sets and remembers the current file's subtitle delay, in seconds.
    pub fn set_subtitle_delay(&self, seconds: f64) -> Result<()> {
        let s = self.alive()?;
        check_finite(seconds)?;
        s.change_file_preferences(
            |mpv| mpv.set_property_f64("file-local-options/sub-delay", seconds),
            |prefs| prefs.sub_delay = Some(seconds),
        )
    }

    /// Sets and remembers the current file's audio delay, in seconds.
    pub fn set_audio_delay(&self, seconds: f64) -> Result<()> {
        let s = self.alive()?;
        check_finite(seconds)?;
        s.change_file_preferences(
            |mpv| mpv.set_property_f64("file-local-options/audio-delay", seconds),
            |prefs| prefs.audio_delay = Some(seconds),
        )
    }

    /// Sets and remembers a clockwise rotation, in degrees, relative to the file's metadata.
    pub fn set_rotation(&self, degrees: u32) -> Result<()> {
        let s = self.alive()?;
        if !matches!(degrees, 0 | 90 | 180 | 270) {
            return Err(CoreError::InvalidArgument(
                "rotation must be 0, 90, 180 or 270 degrees".into(),
            ));
        }
        // The photo editor has the turn while it is open.
        if s.editing() {
            return Ok(());
        }
        s.change_file_preferences(
            |mpv| apply_rotation(mpv, degrees),
            |prefs| prefs.rotation = Some(degrees),
        )?;
        s.on_image_rotated(degrees);
        s.rotation_turned(degrees);
        Ok(())
    }

    /// Source rotation before any user override.
    pub fn source_rotation(&self) -> Result<u32> {
        Ok(source_rotation(&self.alive()?.mpv))
    }

    /// Sets the session crop. Spherical playback always has panscan off.
    pub fn set_fill_screen(&self, enabled: bool) -> Result<()> {
        let Some(s) = self.playing()? else {
            return Ok(());
        };
        let _apply = lock(&s.v360_apply);
        let fill = enabled && !lock(&s.v360).projection.is_360();
        let _options = lock(&s.still_options);
        s.mpv.set_property_f64("panscan", f64::from(fill))
    }

    /// Applies a loop to the loaded file only; mpv restores the options when leaving it. Returns
    /// false, changing nothing, when `path` is not the file that is loaded.
    pub fn set_ab_loop(&self, path: &str, range: Option<(f64, f64)>) -> Result<bool> {
        let s = self.alive()?;
        let mut file = lock(&s.file);
        if !file.loaded || lock(&s.state).path.as_deref() != Some(path) {
            return Ok(false);
        }
        let a = "file-local-options/ab-loop-a";
        let b = "file-local-options/ab-loop-b";
        if let Some((start, end)) = range {
            check_finite(start)?;
            check_finite(end)?;
            if start < 0.0 || start >= end {
                return Err(CoreError::InvalidArgument("invalid A-B loop range".into()));
            }
            s.mpv.set_property_f64(a, start)?;
            if let Err(e) = s.mpv.set_property_f64(b, end) {
                let _ = s.mpv.set_property_string(a, "no");
                return Err(e);
            }
        } else {
            s.mpv.set_property_string(b, "no")?;
            s.mpv.set_property_string(a, "no")?;
        }
        // The loop the preview holds now, for the original if the preview fails.
        if let Some(p) = file.preview.as_mut() {
            p.holds.ab_loop = range;
        }
        Ok(true)
    }

    /// Keeps subtitles clear of an overlay (the control bar): `inset_px` is the height, in window
    /// pixels, of the strip at the bottom of the window that subtitles must stay above; `None`
    /// (or an inset within mpv's own bottom margin) restores the default placement. Uses `sub-pos`,
    /// the one option that moves text subtitles and ASS lines placed by their style alike (ASS
    /// ignores `sub-margin-y`); ASS lines with an explicit `\pos` stay where the author put them.
    pub fn set_subtitle_bottom_inset(
        &self,
        inset_px: Option<u32>,
        window_height_px: u32,
    ) -> Result<()> {
        let pos = subtitle_pos_for_inset(inset_px, window_height_px);
        let s = self.alive()?;
        if s.subtitle_bottom.load(Ordering::Relaxed) == pos {
            return Ok(());
        }
        let file = lock(&s.file);
        if s.subtitle_bottom.load(Ordering::Relaxed) == pos {
            return Ok(());
        }
        s.mpv.set_property_i64("sub-pos", pos)?;
        if file.loaded
            && s.mpv
                .get_property_i64("secondary-sid")
                .is_ok_and(|id| id > 0)
        {
            s.update_secondary_position(&s.subtitle_preferences(&file), pos)?;
        }
        s.subtitle_bottom.store(pos, Ordering::Relaxed);
        Ok(())
    }

    /// Loads an external subtitle file and selects it.
    pub fn add_subtitle_file(&self, path: &Path) -> Result<()> {
        let p = path_str(path)?;
        let Some(s) = self.playing()? else {
            return Ok(());
        };
        let file = lock(&s.file);
        s.mpv.command(&["sub-add", p, "select"])?;
        if file.loaded
            && s.subtitle_preferences(&file).can_undo_sync()
            && let Some(id) = self
                .external_subtitle_tracks(p)
                .into_iter()
                .find_map(|(id, selected)| selected.then_some(id))
        {
            s.remember_primary_subtitle(&file, Some(id));
        }
        Ok(())
    }

    /// The external subtitle tracks that were loaded from the file `path`: each id and whether it is
    /// the selected track, read from mpv's track list when called.
    pub fn external_subtitle_tracks(&self, path: &str) -> Vec<(i64, bool)> {
        let selected = self.shared.mpv.get_property_i64("sid").ok();
        let Some(count) = self
            .mpv_property("track-list/count")
            .ok()
            .and_then(|c| c.trim().parse::<usize>().ok())
        else {
            return Vec::new();
        };
        (0..count)
            .filter_map(|i| {
                let property =
                    |name: &str| self.mpv_property(&format!("track-list/{i}/{name}")).ok();
                if property("type")? != "sub" || property("external-filename")? != path {
                    return None;
                }
                let id = property("id")?.trim().parse().ok()?;
                Some((id, selected == Some(id)))
            })
            .collect()
    }

    /// Puts the subtitle file `add` into the player as a track titled `title` and takes out the earlier
    /// tracks made from the files in `remove`. What is selected stays as it was: the new track is
    /// selected when one of the removed ones was, or when `select_new`; otherwise the selection (a track
    /// of the video, or none) is put back, because mpv's own `auto` would pick the new track when nothing
    /// is selected. Returns the id of the new track. Blocks on the player: call it from a thread of its own.
    pub fn replace_external_subtitle(
        &self,
        remove: &[String],
        add: &str,
        title: &str,
        select_new: bool,
    ) -> Result<Option<i64>> {
        let Some(s) = self.playing()? else {
            return Ok(None);
        };
        let file = lock(&s.file);
        let before = self.mpv_property("sid").ok().map(|s| s.trim().to_string());
        let secondary = s.mpv.get_property_i64("secondary-sid").ok();
        let mut was_selected = false;
        let mut was_secondary = false;
        // The same subtitles saved next to the video and loaded by mpv: this track replaces that one.
        let mut remove = remove.to_vec();
        remove.extend(self.duplicate_subtitle_files(add, &remove));
        for path in &remove {
            for (id, selected) in self.external_subtitle_tracks(path) {
                was_selected |= selected;
                was_secondary |= secondary == Some(id);
                let _ = self.mpv_command(&["sub-remove", &id.to_string()]);
            }
        }
        self.mpv_command(&["sub-add", add, "auto", title])?;
        let id = self.external_subtitle_tracks(add).first().map(|t| t.0);
        log::debug!(
            "subtitle track swap: sid before {before:?}, was selected {was_selected}, select new {select_new}, new id {id:?}"
        );
        match (id, was_selected || select_new) {
            (Some(id), true) => {
                s.select_primary_subtitle(&file, Some(id))?;
                if was_secondary {
                    s.remember_secondary_replacement(&file, None);
                }
                if file.loaded && s.subtitle_preferences(&file).can_undo_sync() {
                    s.remember_primary_subtitle(&file, Some(id));
                }
            }
            (_, false) => {
                // Back to what was there. Set without looking first: mpv may pick the new track a moment
                // after `sub-add` returns, so what `sid` says right now proves nothing.
                let restore = before
                    .filter(|s| s != "auto")
                    .unwrap_or_else(|| "no".to_string());
                let _ = self.mpv_command(&["set", "sid", &restore]);
            }
            (None, true) => {}
        }
        if was_secondary
            && !(was_selected || select_new)
            && let Some(id) = id
        {
            s.mpv.set_property_i64(super::subtitles::SECONDARY_ID, id)?;
            s.remember_secondary_replacement(&file, Some(add));
        }
        Ok(id)
    }

    /// The external subtitle files of the loaded video, other than `add` and `skip`, whose content is the
    /// same as `add`: the saved copy of a generated or translated subtitle that mpv found next to the video.
    fn duplicate_subtitle_files(&self, add: &str, skip: &[String]) -> Vec<String> {
        let Some(count) = self
            .mpv_property("track-list/count")
            .ok()
            .and_then(|c| c.trim().parse::<usize>().ok())
        else {
            return Vec::new();
        };
        let external: Vec<String> = (0..count)
            .filter_map(|i| {
                let property =
                    |name: &str| self.mpv_property(&format!("track-list/{i}/{name}")).ok();
                (property("type")? == "sub")
                    .then(|| property("external-filename"))
                    .flatten()
            })
            .collect();
        crate::speech::sidecar::identical_copies(add, &external, skip)
    }

    /// Applies new settings at runtime. Preferred languages and the subtitle mode apply to the next
    /// file, and also re-run the subtitle choice for the current file when the subtitle mode or
    /// the subtitle languages changed (the current audio track is kept). `remember_position`
    /// applies immediately and `hardware_decoding` switches mpv's `hwdec` live.
    pub fn update_settings(&self, new: Settings) -> Result<()> {
        let s = self.alive()?;
        let old = std::mem::replace(&mut *lock(&s.settings), new.clone());
        let mut result = Ok(());
        let mut apply = |next| {
            if result.is_ok() {
                result = next;
            }
        };
        if old.hardware_decoding != new.hardware_decoding {
            let mut f = lock(&s.file);
            if f.insta.merged || f.software_decode {
                // The merged file keeps its copy variant (or software decoding) until it ends.
                f.hwdec_resync = true;
            } else {
                apply(
                    s.mpv
                        .set_property_string("hwdec", hwdec_value(new.hardware_decoding)),
                );
            }
        }
        if old.subtitle_scale != new.subtitle_scale {
            apply(
                s.mpv
                    .set_property_f64("sub-scale", new.subtitle_scale.scale()),
            );
        }
        if old.subtitle_background != new.subtitle_background {
            apply(s.sub_style.apply(&s.mpv, new.subtitle_background));
        }
        if old.level_horizon != new.level_horizon {
            lock(&s.v360).level = new.level_horizon;
            // The view thread pushes the new parameters (only while the 360 mode is on).
            *lock(&s.view_dirty) = true;
            s.view_cv.notify_one();
        }
        if old.slideshow_interval_secs != new.slideshow_interval_secs {
            lock(&s.slideshow).set_interval(new.slideshow_interval());
            s.wake_events();
        }
        let mut f = lock(&s.file);
        if old.audio_passthrough != new.audio_passthrough {
            log::debug!("audio passthrough setting: {}", new.audio_passthrough);
            // Give mpv an unfiltered chain before it negotiates bitstream output.
            if new.audio_passthrough {
                apply(s.update_dialogue_filter(false));
            }
            apply(
                s.mpv
                    .set_property_string("audio-spdif", spdif_codecs(new.audio_passthrough)),
            );
            // Switched off, or off and on again: a load that fell back tries the bitstream anew.
            if new.audio_passthrough {
                s.retry_bitstream(&mut f);
            } else {
                s.bitstream_declined.store(false, Ordering::SeqCst);
            }
            if !new.audio_passthrough {
                apply(s.update_dialogue_filter(false));
            }
        }
        if old.audio_device != new.audio_device {
            // Let the new device negotiate its output layout with the full source channel count.
            apply(s.update_dialogue_filter(false));
            apply(s.mpv.set_property_string(
                "audio-device",
                new.audio_device.as_deref().unwrap_or("auto"),
            ));
            // Another device may take the bitstream the last one refused.
            if new.audio_passthrough {
                s.retry_bitstream(&mut f);
            }
        } else if old.clearer_dialogue != new.clearer_dialogue {
            apply(s.update_dialogue_filter(f.loaded));
        }
        if f.loaded
            && (old.subtitle_mode != new.subtitle_mode
                || old.subtitle_languages != new.subtitle_languages)
        {
            apply(s.rechoose_subtitle(f.key.as_deref()));
        }
        result
    }

    /// Whether mpv plays the file `path` right now. It may have gone to the next file of a playlist
    /// before [`Player::state`] says so.
    pub fn plays(&self, path: &str) -> bool {
        let Ok(s) = self.alive() else {
            return false;
        };
        // What mpv plays has another name for a preview, a joined or a converted file.
        let named = lock(&s.file).source_path();
        named
            .or_else(|| s.mpv.get_property_string("path").ok())
            .is_some_and(|playing| playing == path)
    }

    /// Reads an mpv property as text, for diagnostics and tests.
    #[doc(hidden)]
    pub fn mpv_property(&self, name: &str) -> Result<String> {
        self.alive()?.mpv.get_property_string(name)
    }

    /// Sets an mpv property or option at runtime. For output options that depend on the platform
    /// shell's display (the macOS shell switches the colour output for HDR video on an EDR screen);
    /// player behaviour belongs in the typed methods above.
    pub fn set_mpv_property(&self, name: &str, value: &str) -> Result<()> {
        let s = self.alive()?;
        let _options = still::is_still_option(name).then(|| s.lock_to_set(name));
        s.mpv.set_property_string(name, value)
    }

    /// What the loaded file looks like to the casting table, read from mpv's properties.
    /// Call after the file has loaded.
    pub fn cast_media(&self) -> Result<crate::cast::CastMedia> {
        self.alive()?.cast_media()
    }

    /// Audio output devices mpv currently lists, as `(name, description)`. Read from the player's own
    /// instance, so no second libmpv is needed; an error or an empty list means "unknown".
    pub fn audio_devices(&self) -> Result<Vec<(String, String)>> {
        let node = self.alive()?.mpv.get_property_node("audio-device-list")?;
        Ok(node
            .as_array()
            .unwrap_or_default()
            .iter()
            .filter_map(|device| {
                Some((
                    device.get("name")?.as_str()?.to_owned(),
                    device.get("description")?.as_str()?.to_owned(),
                ))
            })
            .collect())
    }

    /// Runs an mpv command (for example `screenshot-to-file`), for diagnostics and tests.
    #[doc(hidden)]
    pub fn mpv_command(&self, args: &[&str]) -> Result<()> {
        self.alive()?.mpv.command(args)
    }
}
