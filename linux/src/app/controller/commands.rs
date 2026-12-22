//! The commands the interface sends to the player: queued, so they never block the main loop.

use lanterna_core::library::playlist::{OpenSelection, OpenSelectionPolicy, prepare_open};
use lanterna_core::media::address;
use lanterna_core::media::formats::is_media_file;
use lanterna_core::video360::insta360::{full_resolution_for_lrv, lrv_original_of};

use super::*;

/// The entry of an explicit selection that is an Insta360 LRV preview whose complete original sits
/// beside it, with that original's path: only the entry this request starts playing is eligible,
/// the first media file. Reads the disk, so it runs on the command thread.
pub(super) fn preview_to_ask_about(paths: &[PathBuf]) -> Option<(usize, PathBuf)> {
    let single = paths.len() == 1;
    let index = paths.iter().position(|p| single || is_media_file(p))?;
    let preview = &paths[index];
    // The name decides first: most files are not LRVs and need no disk access.
    lrv_original_of(preview)?;
    preview.is_file().then_some(())?;
    Some((index, full_resolution_for_lrv(preview)?))
}

impl Controller {
    // ---- commands (queued; they never block the main loop)

    pub(crate) fn run(
        &self,
        what: &'static str,
        key: Option<&'static str>,
        f: impl FnOnce(&Player) -> CoreResult<()> + Send + 'static,
    ) {
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.enqueue(
                key,
                Box::new(move |player| {
                    if let Err(e) = f(player) {
                        eprintln!("lanterna: {what}: {e}");
                    }
                }),
            );
        }
    }

    /// Runs `f` on the player's command queue, in order with every other command (file loads, track
    /// picks), for work that must not interleave with them.
    pub fn on_player(&self, what: &'static str, f: impl FnOnce(&Player) + Send + 'static) {
        self.run(what, None, move |player| {
            f(player);
            Ok(())
        });
    }

    /// Counts the opens, dialogs and pastes that asked for something to play. An answer that was
    /// waited for (the clipboard) is dropped when the count moved meanwhile.
    pub fn open_serial(&self) -> u64 {
        self.open_serial.get()
    }

    /// Something else now asks for a file: older pending answers are void. Returns the new count.
    pub fn bump_open_serial(&self) -> u64 {
        self.open_serial.set(self.open_serial.get() + 1);
        self.open_serial.get()
    }

    /// Opens a file; see [`Controller::open_paths`].
    pub fn open(&self, path: PathBuf) {
        self.open_paths(vec![path]);
    }

    /// Opens a file, or several as one playlist in the order given. Before the video renderer is
    /// attached only the latest request is remembered (it opens at that moment); after, it is queued
    /// with every other command, so a seek or a next-file right after it cannot reach the previous
    /// file. A document portal path (Flatpak) becomes the file's real path, so its folder can be
    /// listed.
    pub fn open_paths(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let paths = paths
            .into_iter()
            .map(crate::platform::portal::host_path)
            .collect();
        self.open_serial.set(self.open_serial.get() + 1);
        self.recent.borrow_mut().tracker.cancel_continue();
        self.notify(&Update::Opening);
        if let Some(paths) = (self.request_open)(paths) {
            self.open_now(paths);
        }
    }

    /// Queues the opening of `paths` (the renderer is attached). Files that do not exist are left
    /// out, unless that leaves nothing: the failure is then reported for the first one.
    ///
    /// When the file this request starts is an Insta360 LRV preview with a complete original beside
    /// it, nothing opens yet: the interface is asked ([`Update::FullResolution`]).
    pub fn open_now(&self, paths: Vec<PathBuf>) {
        self.queue_open(paths, true);
    }

    /// Opens `paths` after the Insta360 question was answered: the answer already chose between the
    /// preview and the original.
    pub fn open_resolved(&self, paths: Vec<PathBuf>) {
        self.queue_open(paths, false);
    }

    fn queue_open(&self, paths: Vec<PathBuf>, may_ask: bool) {
        let bridge = self.bridge.clone();
        let serial = self.open_serial.get();
        self.run("open", None, move |p| {
            // An address is not a file on disk (pruning missing files would drop it) and cannot
            // join a playlist of files: files win, and the notice names no address.
            let (addresses, paths): (Vec<_>, Vec<_>) = paths
                .into_iter()
                .partition(|path| address::from_path(path).is_some());
            if paths.is_empty() {
                let [first, rest @ ..] = addresses.as_slice() else {
                    return Ok(());
                };
                if !rest.is_empty() {
                    bridge.push(Raw::Error(
                        "cannot open more than one address at a time".into(),
                    ));
                }
                return p
                    .open(first)
                    .inspect_err(|e| bridge.push(Raw::Error(format!("cannot open address: {e}"))));
            }
            if !addresses.is_empty() {
                bridge.push(Raw::Error(
                    "cannot open an address together with files".into(),
                ));
            }
            let selection = prepare_open(
                paths,
                OpenSelectionPolicy {
                    prune_missing: true,
                    ..OpenSelectionPolicy::default()
                },
            );
            let selection = if may_ask {
                let paths = selection.into_paths();
                if let Some((index, original)) = preview_to_ask_about(&paths) {
                    bridge.push(Raw::FullResolution {
                        serial,
                        paths,
                        index,
                        original,
                    });
                    return Ok(());
                }
                OpenSelection::from_paths(paths)
            } else {
                selection
            };
            let first = match &selection {
                OpenSelection::Single(path) => Some(path.display().to_string()),
                OpenSelection::Playlist(paths) => paths.first().map(|f| f.display().to_string()),
            };
            let result = match &selection {
                OpenSelection::Single(path) => p.open(path),
                OpenSelection::Playlist(paths) => p.open_files(paths),
            };
            result.inspect_err(|e| {
                if let Some(maker) = e.unsupported_raw_maker() {
                    bridge.push(Raw::UnsupportedCamera(maker.to_string()));
                } else if let Some(refusal) = refusal_of(e) {
                    bridge.push(refusal);
                } else {
                    bridge.push(Raw::Error(format!(
                        "cannot open {}: {e}",
                        first.unwrap_or_default()
                    )));
                }
            })
        });
    }

    /// Reads the statistics of the playing file on the player's queue (property reads can wait for
    /// libmpv) and reports them as [`Update::Statistics`]. Skipped when `token` is cleared before
    /// the read starts; a newer request replaces one that has not started.
    pub fn request_statistics(&self, token: Arc<AtomicBool>) {
        let bridge = self.bridge.clone();
        self.run("statistics", Some("statistics"), move |p| {
            if !token.load(Ordering::Relaxed) {
                return Ok(());
            }
            // Before the read: a load that begins meanwhile makes the snapshot stale, and the
            // difference shows when the main loop compares it with the file it has.
            let loaded_at = bridge.loaded_at();
            let snapshot = p.statistics()?.map(Box::new);
            bridge.push(Raw::Statistics {
                token,
                loaded_at,
                snapshot,
            });
            Ok(())
        });
    }

    /// Reads the information of the loaded picture on the player's queue (it reads the file) and
    /// reports it as [`Update::ImageInfo`]. Skipped when `token` is cleared before the read
    /// starts; a newer request replaces one that has not started.
    pub fn request_image_info(&self, token: Arc<AtomicBool>) {
        let bridge = self.bridge.clone();
        self.run("image information", Some("image-info"), move |p| {
            if !token.load(Ordering::Relaxed) {
                return Ok(());
            }
            // Before the read, as for the statistics: the load these rows belong to.
            let loaded_at = bridge.loaded_at();
            let rows = p.image_info()?;
            // A load that began during the read leaves rows that are not the open picture's.
            let rows = rows.filter(|_| bridge.loaded_at() == loaded_at);
            bridge.push(Raw::ImageInfo {
                token,
                loaded_at,
                rows,
            });
            Ok(())
        });
    }

    /// Opens a row of "Continue watching": from `resume` when the file has progress to continue.
    pub fn open_recent(&self, path: PathBuf, resume: Option<f64>) {
        self.open(path.clone());
        self.recent.borrow_mut().tracker.continue_from(path, resume);
    }

    pub fn toggle_pause(&self) {
        self.run("toggle pause", None, Player::toggle_pause);
    }

    pub fn set_paused(&self, paused: bool) {
        self.run("pause", None, move |p| p.set_paused(paused));
    }

    /// Absolute seek; while dragging only the newest target runs.
    #[allow(dead_code)]
    pub fn seek_absolute(&self, secs: f64) {
        self.recent.borrow_mut().tracker.user_seeked();
        self.run("seek", Some("seek"), move |p| p.seek_absolute(secs));
    }

    /// Seek to the nearest keyframe: fast, for scrubbing. Newer seeks replace older ones waiting.
    pub fn seek_scrub(&self, secs: f64) {
        self.recent.borrow_mut().tracker.user_seeked();
        self.run("seek", Some("seek"), move |p| {
            p.seek_absolute_with(secs, SeekPrecision::Keyframes)
        });
    }

    /// Frame-exact seek: the final position of a scrub.
    pub fn seek_exact(&self, secs: f64) {
        self.recent.borrow_mut().tracker.user_seeked();
        self.run("seek", Some("seek"), move |p| {
            p.seek_absolute_with(secs, SeekPrecision::Exact)
        });
    }

    /// Seek of the skip button: it runs only if the file that was open when it was asked for is
    /// still the one that plays.
    pub fn seek_loaded_file(&self, loaded_at: Instant, secs: f64) {
        self.recent.borrow_mut().tracker.user_seeked();
        self.run("skip chapter", None, move |p| {
            p.seek_loaded_file(loaded_at, secs)
        });
    }

    pub fn seek_relative(&self, secs: f64) {
        self.recent.borrow_mut().tracker.user_seeked();
        self.run("seek", None, move |p| p.seek_relative(secs));
    }

    /// Sets the volume (0 to 130 %), remembers it in the settings and shows it in the state at once.
    pub fn set_volume(&self, volume: f64) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, VOLUME_MAX)
        } else {
            return;
        };
        self.state.borrow_mut().volume = volume;
        self.volume_override.set(Some((volume, Instant::now())));
        self.settings.borrow_mut().volume = volume.round() as u32;
        self.run("volume", Some("volume"), move |p| p.set_volume(volume));
        self.schedule_save();
        self.notify(&Update::State);
    }

    pub fn set_muted(&self, muted: bool) {
        self.state.borrow_mut().muted = muted;
        self.mute_override.set(Some((muted, Instant::now())));
        self.run("mute", Some("mute"), move |p| p.set_muted(muted));
        self.notify(&Update::State);
    }

    pub fn toggle_mute(&self) {
        let muted = !self.state.borrow().muted;
        self.set_muted(muted);
    }

    /// Selects a subtitle track (`None` turns subtitles off) and shows it in the state at once.
    pub fn select_subtitle(&self, track: Option<i64>) {
        self.state.borrow_mut().subtitle_track = track;
        self.subtitle_override.set(Some((track, Instant::now())));
        self.run("subtitle track", Some("subtitle"), move |p| {
            p.select_subtitle(track)
        });
        self.notify(&Update::State);
    }

    /// Sets the playback speed and shows it in the state at once.
    pub fn set_speed(&self, speed: f64) {
        self.state.borrow_mut().speed = speed;
        self.speed_override.set(Some((speed, Instant::now())));
        self.run("speed", Some("speed"), move |p| p.set_speed(speed));
        self.notify(&Update::State);
    }

    /// Forces the display aspect ratio (`None`: the file's own).
    pub fn set_aspect_override(&self, ratio: Option<f64>) {
        self.run("aspect ratio", Some("aspect"), move |p| {
            p.set_aspect_override(ratio)
        });
    }

    /// The 360 mode of the open file from the menu (`None`: follow the file's metadata). The new
    /// projection comes back as [`Update::Projection`].
    pub fn set_projection(&self, choice: Option<ProjectionOverride>) {
        self.run("360 mode", None, move |p| p.set_projection(choice));
    }

    /// Sets an mpv option (queued with the other commands, so it keeps their order).
    pub fn set_mpv_option(&self, name: &'static str, value: String) {
        self.run("mpv option", None, move |p| {
            p.set_mpv_property(name, &value)
        });
    }

    /// Adds an external subtitle file and selects it; the result comes back as
    /// [`Update::SubtitlesLoaded`].
    pub fn add_subtitle_file(&self, path: PathBuf) {
        let bridge = self.bridge.clone();
        self.run("load subtitles", None, move |p| {
            let result = p.add_subtitle_file(&path);
            bridge.push(Raw::SubtitlesLoaded(result.is_ok()));
            result
        });
    }

    /// Selects an audio track and shows it in the state at once.
    pub fn select_audio(&self, track: i64) {
        self.state.borrow_mut().audio_track = Some(track);
        self.audio_override.set(Some((track, Instant::now())));
        self.run("audio track", Some("audio"), move |p| p.select_audio(track));
        self.notify(&Update::State);
    }

    pub fn next_chapter(&self) {
        self.run("next chapter", None, Player::next_chapter);
    }

    pub fn previous_chapter(&self) {
        self.run("previous chapter", None, Player::previous_chapter);
    }

    /// One frame forward or back (the player is paused).
    pub fn frame_step(&self, forward: bool) {
        self.run("frame step", None, move |p| {
            if forward {
                p.frame_step()
            } else {
                p.frame_back_step()
            }
        });
    }

    /// Saves the current frame to `path` (creating its folder); the result comes back as
    /// [`Update::Screenshot`].
    pub fn screenshot(&self, path: PathBuf) {
        let bridge = self.bridge.clone();
        self.run("screenshot", None, move |p| {
            let result = (|| {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                p.screenshot(&path)
            })();
            bridge.push(Raw::Screenshot(result.is_ok()));
            result
        });
    }

    /// Fill screen: the picture crops the black bars (a session setting; a sphere ignores it).
    pub fn set_fill_screen(&self, enabled: bool) {
        self.run("fill screen", Some("fill-screen"), move |p| {
            p.set_fill_screen(enabled)
        });
    }

    /// Starts or stops the slideshow of the open picture; the state comes back with the
    /// playback state. It stays off when there is no other picture to go to.
    pub fn set_slideshow(&self, on: bool) {
        self.run("slideshow", None, move |p| p.set_slideshow(on).map(|_| ()));
    }

    /// Plays the clip of the open motion photo, or brings the picture back; the state comes back
    /// with the playback state.
    pub fn toggle_motion(&self) {
        self.run("motion", None, |p| p.toggle_motion().map(|_| ()));
    }

    /// Turns the open file to `degrees` (0, 90, 180 or 270) on top of its own rotation and
    /// remembers it for the file; [`Update::Rotated`] follows. Nothing happens when the file is
    /// already turned that far, is a sphere, or is not the open one any more.
    pub fn rotate(&self, degrees: u32) {
        let Some((path, picture)) = self.media.borrow().as_ref().map(|m| {
            let picture = lanterna_core::MediaProfile::for_info(m).image_pipeline;
            (m.path.clone(), picture)
        }) else {
            return;
        };
        // The core keeps no preferences for a picture: its rotation is compared here.
        if picture && self.file_preferences().rotation.unwrap_or_default() == degrees {
            return;
        }
        let bridge = self.bridge.clone();
        self.run("video rotation", None, move |p| {
            if p.state().path.as_deref() == Some(path.as_str())
                && !p.projection().is_360()
                && (picture || p.file_preferences().rotation.unwrap_or_default() != degrees)
            {
                p.set_rotation(degrees)?;
                let effective = (p.source_rotation()? + degrees) % 360;
                bridge.push(Raw::Rotated {
                    path,
                    degrees,
                    effective,
                });
            }
            Ok(())
        });
    }

    /// Converts the log recording that reported `loaded_at` to Rec.709 with `choice` (or stops converting)
    /// and remembers it for the file; [`Update::LogColors`] follows, or [`Update::LogColorsFailed`] and
    /// nothing changes. A choice for a file that is not the open one any more is dropped by the core.
    pub fn set_log_colors(
        &self,
        loaded_at: std::time::Instant,
        choice: lanterna_core::media::log_video::LogColors,
    ) {
        let Some(path) = self.media.borrow().as_ref().map(|m| m.path.clone()) else {
            return;
        };
        let bridge = self.bridge.clone();
        self.run("log colors", None, move |p| {
            let file = choice
                .lut_path()
                .and_then(|lut| lut.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            match p.set_log_colors_for_load(loaded_at, choice) {
                Ok(()) => bridge.push(Raw::LogColors {
                    path,
                    choice: p.log_colors(),
                }),
                Err(error) => bridge.push(Raw::LogColorsFailed {
                    file,
                    reason: lanterna_core::media::log_video::reason_of(&error),
                }),
            }
            Ok(())
        });
    }

    /// Loops the open file `path` over `range` (seconds), or stops looping. A file that is no
    /// longer the open one is left alone and reported as [`Update::AbLoopRefused`].
    pub fn set_ab_loop(&self, path: String, range: Option<(f64, f64)>) {
        let bridge = self.bridge.clone();
        self.run("A-B repeat", None, move |p| {
            if !p.set_ab_loop(&path, range)? && range.is_some() {
                bridge.push(Raw::AbLoopRefused { path });
            }
            Ok(())
        });
    }

    /// Plays the playlist in shuffled order, or in its own; [`Update::Playlist`] follows.
    pub fn set_shuffle(&self, enabled: bool) {
        let bridge = self.bridge.clone();
        self.run("shuffle", None, move |p| {
            p.set_shuffle(enabled)?;
            bridge.push(Raw::Playlist);
            Ok(())
        });
    }

    /// Plays row `index` of the playlist (`path` is the file the row showed: a stale row is
    /// ignored). A file that ended is played at once.
    pub fn play_playlist_item(&self, index: usize, path: PathBuf, at_end: bool) {
        let bridge = self.bridge.clone();
        self.run("jump to playlist item", None, move |p| {
            match p.play_playlist_item(index, &path) {
                Ok(true) if at_end => p.set_paused(false),
                Ok(true) => Ok(()),
                Ok(false) => {
                    bridge.push(Raw::NotOpened);
                    Ok(())
                }
                Err(e) => {
                    bridge.push(refusal_of(&e).unwrap_or_else(|| {
                        Raw::Error(format!("cannot open {}: {e}", path.display()))
                    }));
                    Err(e)
                }
            }
        });
    }

    pub fn next_in_folder(&self) {
        let bridge = self.bridge.clone();
        self.run("next file", None, move |p| {
            switched(&bridge, p.next_in_folder())
        });
    }

    /// Next file of the folder, playing at once (mpv pauses at the end of a file, also when the
    /// shell moves on), for the load that reported `loaded_at`: it does nothing when another file
    /// is open by the time it runs.
    pub fn next_in_folder_playing_after(&self, loaded_at: Instant) {
        let bridge = self.bridge.clone();
        self.run("next file", None, move |p| {
            if !p.is_loaded_at(loaded_at) {
                return Ok(());
            }
            let moved = p.next_in_folder();
            if matches!(moved, Ok(true)) {
                p.set_paused(false)?;
            }
            switched(&bridge, moved)
        });
    }

    pub fn previous_in_folder(&self) {
        let bridge = self.bridge.clone();
        self.run("previous file", None, move |p| {
            switched(&bridge, p.previous_in_folder())
        });
    }
}
