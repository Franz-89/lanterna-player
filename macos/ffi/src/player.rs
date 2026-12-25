use std::path::{Path, PathBuf};
use std::sync::Arc;

use lanterna_core as lc;

use crate::panel_rows::StatisticsReading;
use crate::*;

/// The player. Create one per window; call `shutdown()` before dropping the last reference.
#[derive(uniffi::Object)]
pub struct Player {
    pub(crate) inner: Arc<lc::Player>,
}

#[uniffi::export]
impl Player {
    /// `render_api` draws through libmpv's OpenGL render API (needed on macOS); the app then calls
    /// `attach_gl_renderer` before `open`. `cache_dir` holds derived files such as converted images
    /// (defaults to `data_dir` when omitted or empty).
    #[uniffi::constructor(default(cache_dir = None))]
    pub fn new(
        libmpv_path: String,
        data_dir: String,
        render_api: bool,
        mpv_options: Vec<MpvOption>,
        settings: Settings,
        listener: Arc<dyn PlayerListener>,
        cache_dir: Option<String>,
    ) -> Res<Arc<Player>> {
        let mut config = lc::PlayerConfig::new(PathBuf::from(libmpv_path), PathBuf::from(data_dir));
        if let Some(dir) = cache_dir.filter(|d| !d.is_empty()) {
            config.cache_dir = PathBuf::from(dir);
        }
        config.render_api = render_api;
        config.mpv_options = mpv_options.into_iter().map(|o| (o.key, o.value)).collect();
        config.settings = settings.into_core();
        let inner = lc::Player::new(config, Arc::new(ListenerAdapter(listener)))?;
        Ok(Arc::new(Player { inner }))
    }

    pub fn state(&self) -> PlaybackState {
        self.inner.state().into()
    }

    pub fn open(&self, path: String) -> Res<()> {
        Ok(self.inner.open(Path::new(&path))?)
    }

    pub fn toggle_pause(&self) -> Res<()> {
        Ok(self.inner.toggle_pause()?)
    }

    pub fn set_paused(&self, paused: bool) -> Res<()> {
        Ok(self.inner.set_paused(paused)?)
    }

    pub fn seek_absolute(&self, secs: f64) -> Res<()> {
        Ok(self.inner.seek_absolute(secs)?)
    }

    pub fn seek_absolute_with(&self, secs: f64, precision: SeekPrecision) -> Res<()> {
        Ok(self.inner.seek_absolute_with(secs, precision.into())?)
    }

    pub fn seek_relative(&self, secs: f64) -> Res<()> {
        Ok(self.inner.seek_relative(secs)?)
    }

    pub fn frame_step(&self) -> Res<()> {
        Ok(self.inner.frame_step()?)
    }

    pub fn frame_back_step(&self) -> Res<()> {
        Ok(self.inner.frame_back_step()?)
    }

    pub fn set_volume(&self, volume: f64) -> Res<()> {
        Ok(self.inner.set_volume(volume)?)
    }

    /// Writes the position of the open file to the resume store now and keeps playing: the computer may go
    /// down soon after.
    pub fn save_resume_now(&self) {
        self.inner.save_resume_now();
    }

    /// The sleep timer's fade: the output plays at `gain` times the user's volume, which is kept.
    pub fn set_fade_gain(&self, gain: f64) -> Res<()> {
        Ok(self.inner.set_fade_gain(gain)?)
    }

    pub fn set_muted(&self, muted: bool) -> Res<()> {
        Ok(self.inner.set_muted(muted)?)
    }

    pub fn set_speed(&self, speed: f64) -> Res<()> {
        Ok(self.inner.set_speed(speed)?)
    }

    /// `None` restores the video's own aspect ratio.
    pub fn set_aspect_override(&self, ratio: Option<f64>) -> Res<()> {
        Ok(self.inner.set_aspect_override(ratio)?)
    }

    pub fn select_audio(&self, id: i64) -> Res<()> {
        Ok(self.inner.select_audio(id)?)
    }

    /// `None` turns subtitles off.
    pub fn select_subtitle(&self, id: Option<i64>) -> Res<()> {
        Ok(self.inner.select_subtitle(id)?)
    }

    pub fn add_subtitle_file(&self, path: String) -> Res<()> {
        Ok(self.inner.add_subtitle_file(Path::new(&path))?)
    }

    /// Keeps subtitles above a strip `inset_px` tall at the bottom of a window `window_height_px`
    /// tall (both in the video view's backing pixels); `None` puts them back. Cheap: meant for
    /// every step of the control bar's animation, skipping unchanged values on the caller's side.
    pub fn set_subtitle_bottom_inset(
        &self,
        inset_px: Option<u32>,
        window_height_px: u32,
    ) -> Res<()> {
        Ok(self
            .inner
            .set_subtitle_bottom_inset(inset_px, window_height_px)?)
    }

    pub fn next_chapter(&self) -> Res<()> {
        Ok(self.inner.next_chapter()?)
    }

    pub fn previous_chapter(&self) -> Res<()> {
        Ok(self.inner.previous_chapter()?)
    }

    pub fn screenshot(&self, path: String) -> Res<()> {
        Ok(self.inner.screenshot(Path::new(&path))?)
    }

    /// Returns whether a next file existed.
    pub fn next_in_folder(&self) -> Res<bool> {
        Ok(self.inner.next_in_folder()?)
    }

    pub fn previous_in_folder(&self) -> Res<bool> {
        Ok(self.inner.previous_in_folder()?)
    }

    /// `[index, count]` (1-based index) of the current file in its folder, or empty when unknown.
    pub fn folder_position(&self) -> Vec<u64> {
        self.inner
            .folder_position()
            .map(|(i, n)| vec![i as u64, n as u64])
            .unwrap_or_default()
    }

    /// Applies new settings at runtime (language preferences and subtitle mode for the next file,
    /// hardware decoding and position memory immediately).
    pub fn update_settings(&self, settings: Settings) -> Res<()> {
        Ok(self.inner.update_settings(settings.into_core())?)
    }

    /// Opens several files as one playlist, in the given order, replacing the folder playlist.
    pub fn open_files(&self, paths: Vec<String>) -> Res<()> {
        Ok(self.inner.open_files(paths.iter().map(PathBuf::from))?)
    }

    /// Repeat mode: `File` loops the current file in mpv, `Folder` makes the folder playlist wrap.
    pub fn set_repeat(&self, repeat: Repeat) -> Res<()> {
        Ok(self.inner.set_repeat(repeat.into())?)
    }

    /// Shuffle for the current and future playlists: random order without repeats, the current file first.
    pub fn set_shuffle(&self, enabled: bool) -> Res<()> {
        Ok(self.inner.set_shuffle(enabled)?)
    }

    /// Whether the current playlist is played in shuffled order.
    pub fn is_shuffled(&self) -> bool {
        self.inner.is_shuffled()
    }

    /// Whether the files of the playlist were chosen together, two or more in one go.
    pub fn plays_selection(&self) -> bool {
        self.inner.plays_selection()
    }

    /// The playlist in playback order (folder or files opened together); `None` before any file.
    pub fn playlist(&self) -> Option<PlaylistInfo> {
        self.inner.playlist().map(|list| PlaylistInfo {
            items: list
                .items()
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            index: list.index() as u64,
        })
    }

    /// Plays the playlist row `index`, which must still be `path` (a stale row is ignored: false).
    pub fn play_playlist_item(&self, index: u64, path: String) -> Res<bool> {
        Ok(self
            .inner
            .play_playlist_item(index as usize, Path::new(&path))?)
    }

    /// Sets and remembers a clockwise rotation added to the file's own: 0, 90, 180 or 270 degrees.
    pub fn set_rotation(&self, degrees: u32) -> Res<()> {
        Ok(self.inner.set_rotation(degrees)?)
    }

    /// The log colour conversion of the loaded file as text: `off`, the id of a format from
    /// the core's `LogProfile`, or `lut:` followed by the path of a `.cube` file.
    pub fn log_colors(&self) -> String {
        self.inner.log_colors().id()
    }

    /// The number that tells the loads of files apart: it changes with every file opened.
    pub fn file_generation(&self) -> u64 {
        self.inner.file_generation()
    }

    /// Sets and remembers the log colour conversion of the file whose `file_generation()` is `generation`
    /// (a text as `log_colors()` returns it); a choice for a file that is gone is dropped. `None` when it
    /// applies; otherwise the reason it did not (English), and nothing changes.
    pub fn set_log_colors(&self, generation: u64, id: String) -> Option<String> {
        let Some(choice) = lc::media::log_video::LogColors::from_id(&id) else {
            return Some(format!("unknown choice {id}"));
        };
        self.inner
            .set_log_colors_for_generation(generation, choice)
            .err()
            .map(|e| lc::media::log_video::reason_of(&e))
    }

    /// Returns once mpv puts out the picture with the log colours that are set (2 s at most): read its
    /// `video-out-params` only then. Not on the OpenGL thread.
    pub fn wait_for_log_colors(&self) {
        self.inner.wait_for_log_colors();
    }

    /// The rotation in the file's own metadata, before the user's.
    pub fn source_rotation(&self) -> Res<u32> {
        Ok(self.inner.source_rotation()?)
    }

    /// Crops the black bars until the picture fills the window (always off for 360 video).
    pub fn set_fill_screen(&self, enabled: bool) -> Res<()> {
        Ok(self.inner.set_fill_screen(enabled)?)
    }

    /// Loops `start`..`end` of the file at `path`, or clears the loop when either is `None`. False, changing
    /// nothing, when `path` is not the file that is loaded.
    pub fn set_ab_loop(&self, path: String, start: Option<f64>, end: Option<f64>) -> Res<bool> {
        Ok(self.inner.set_ab_loop(&path, start.zip(end))?)
    }

    /// Delays remembered for the current file.
    pub fn file_preferences(&self) -> FilePrefs {
        let prefs = self.inner.file_preferences();
        FilePrefs {
            sub_delay: prefs.sub_delay,
            audio_delay: prefs.audio_delay,
            rotation: prefs.rotation,
        }
    }

    /// The window draws the subtitles (a 360 video), or mpv does; it holds for the files opened later too.
    pub fn set_subtitles_on_host(&self, on: bool) -> Res<()> {
        Ok(self.inner.set_subtitles_on_host(on)?)
    }

    /// What the window has to draw now. A round trip to mpv: call it off the main thread.
    pub fn host_subtitles(&self) -> Res<HostSubtitles> {
        let text = self.inner.host_subtitles()?;
        Ok(HostSubtitles {
            primary: text.primary,
            secondary: text.secondary,
            secondary_position: text.secondary_position,
        })
    }

    /// Subtitle delay of the current file in seconds (saved with the file's preferences).
    pub fn set_subtitle_delay(&self, seconds: f64) -> Res<()> {
        Ok(self.inner.set_subtitle_delay(seconds)?)
    }

    /// Audio delay of the current file in seconds (saved with the file's preferences).
    pub fn set_audio_delay(&self, seconds: f64) -> Res<()> {
        Ok(self.inner.set_audio_delay(seconds)?)
    }

    /// Audio output devices mpv lists now. An empty list means unknown.
    pub fn audio_devices(&self) -> Res<Vec<AudioDevice>> {
        Ok(self
            .inner
            .audio_devices()?
            .into_iter()
            .map(|(name, description)| AudioDevice { name, description })
            .collect())
    }

    // Render API. Call these on the thread that owns the current OpenGL context.

    pub fn attach_gl_renderer(&self, host: Arc<dyn RenderHost>) -> Res<()> {
        Ok(self.inner.attach_gl_renderer(Arc::new(HostAdapter(host)))?)
    }

    /// Always draws (the last frame again when mpv has no new one), flipped vertically when `flip_y`
    /// is set. Returns whether mpv reported a new frame; call `report_swap` after presenting only then.
    pub fn render_frame(&self, fbo: i32, width: i32, height: i32, flip_y: bool) -> Res<bool> {
        Ok(self.inner.render_frame(fbo, width, height, flip_y)?)
    }

    /// The projection in effect for the current file (the manual choice, else the file's metadata).
    pub fn projection(&self) -> Projection {
        self.inner.projection().into()
    }

    /// The projection to draw right now: `projection()` with the level that follows the camera's motion
    /// frame by frame when the file has a continuous level. Read it before each frame.
    pub fn shown_projection(&self) -> Projection {
        self.inner.shown_projection().into()
    }

    /// `shown_projection()` when the picture drawn now is a sphere, else `None`. A flat video is the common case of
    /// the per-frame check and then crosses the bridge as a plain "nothing", without the whole record.
    pub fn shown_sphere(&self) -> Option<Projection> {
        let shown = self.inner.shown_projection();
        shown.is_360().then(|| shown.into())
    }

    /// Forces 360 on or off for the current file; `None` follows the file again. The listener's
    /// `on_projection_changed` reports the result.
    pub fn set_projection(&self, choice: Option<ProjectionOverride>) -> Res<()> {
        Ok(self.inner.set_projection(choice.map(Into::into))?)
    }

    /// The current 360 view. Cheap, safe to call from the main thread.
    pub fn view(&self) -> ViewState {
        self.inner.view().into()
    }

    /// Looks at `yaw`, `pitch` with a horizontal field of view `fov` (all degrees; clamped by the core).
    /// Cheap and non-blocking, meant to be called every frame of a drag. No effect on flat video.
    pub fn set_view(&self, yaw: f64, pitch: f64, fov: f64) -> Res<()> {
        Ok(self.inner.set_view(yaw, pitch, fov)?)
    }

    /// Turns the view by `dyaw` (right +) and `dpitch` (up +) degrees.
    pub fn rotate_view(&self, dyaw: f64, dpitch: f64) -> Res<()> {
        Ok(self.inner.rotate_view(dyaw, dpitch)?)
    }

    /// Zooms by `factor` (> 1 zooms in).
    pub fn zoom_view(&self, factor: f64) -> Res<()> {
        Ok(self.inner.zoom_view(factor)?)
    }

    /// Back to the initial direction and a 90 degree field of view.
    pub fn reset_view(&self) -> Res<()> {
        Ok(self.inner.reset_view()?)
    }

    /// Zooms the loaded image by `factor` (> 1 zooms in) around `cursor` (physical pixels from
    /// the viewport's top-left, or the centre when `None`). No effect on non-images or 360 views.
    pub fn zoom_image(&self, factor: f64, cursor: Option<ImagePoint>) -> Res<()> {
        Ok(self.inner.zoom_image(factor, cursor.map(|p| (p.x, p.y)))?)
    }

    /// Pans the loaded image by `(dx, dy)` physical pixels so the picture follows the pointer.
    /// No effect on non-images or 360 views.
    pub fn pan_image(&self, dx: f64, dy: f64) -> Res<()> {
        Ok(self.inner.pan_image(dx, dy)?)
    }

    /// Toggles between Fit and actual size (1:1, or 2x when Fit is already 1:1) around `cursor`.
    /// No effect on non-images or 360 views.
    pub fn toggle_image_actual_size(&self, cursor: Option<ImagePoint>) -> Res<()> {
        Ok(self
            .inner
            .toggle_image_actual_size(cursor.map(|p| (p.x, p.y)))?)
    }

    /// Resets the loaded image back to Fit with no pan. No effect on non-images or 360 views.
    pub fn reset_image_view(&self) -> Res<()> {
        Ok(self.inner.reset_image_view()?)
    }

    /// Current zoom/pan state of the loaded image, or `None` for non-images and 360 views.
    pub fn image_view(&self) -> Option<ImageViewState> {
        self.inner.image_view().map(Into::into)
    }

    /// Starts or stops the image slideshow. Returns whether the slideshow is running.
    pub fn set_slideshow(&self, on: bool) -> Res<bool> {
        Ok(self.inner.set_slideshow(on)?)
    }

    /// Plays the clip of a motion photo once in place of the picture, or stops it when it plays.
    /// Returns whether it plays now; false when the picture has no clip to play.
    pub fn toggle_motion(&self) -> Res<bool> {
        Ok(self.inner.toggle_motion()?)
    }

    /// Tells the player whether the screen the picture is shown on shows HDR (`None` when it does not).
    /// A photo with a gain map (`ImageDetails.hdr`) is then shown in HDR once its own picture is on
    /// screen, and `PlayerListener.on_hdr_picture_changed` tells when it takes the picture's place or
    /// leaves it. Ask the system when such a photo loads and when the screen changes.
    pub fn set_hdr_screen(&self, screen: Option<HdrScreen>) -> Res<()> {
        Ok(self.inner.set_hdr_screen(screen.map(Into::into))?)
    }

    /// What the Statistics panel shows about the loaded file, `None` while nothing is loaded or the file
    /// changed during the reading. Reads libmpv properties, which can wait: call it off the main thread.
    pub fn statistics(&self) -> Res<Option<Arc<StatisticsReading>>> {
        Ok(self.inner.statistics()?.map(StatisticsReading::new))
    }

    /// The rows of the information panel for the loaded picture (name, format, size, date, camera...),
    /// `None` while no picture is loaded or the file changed during the reading. Reads the original file
    /// from disk: call it off the main thread.
    pub fn image_info(&self) -> Res<Option<Vec<InfoRow>>> {
        Ok(self
            .inner
            .image_info()?
            .map(|rows| rows.into_iter().map(Into::into).collect()))
    }

    /// Reads an mpv property as text (for example `video-params/gamma`); an error when it is unavailable.
    pub fn mpv_property(&self, name: String) -> Res<String> {
        Ok(self.inner.mpv_property(&name)?)
    }

    /// Sets an mpv property or option at runtime (the output colour options for HDR on an EDR screen).
    pub fn set_mpv_property(&self, name: String, value: String) -> Res<()> {
        Ok(self.inner.set_mpv_property(&name, &value)?)
    }

    pub fn report_swap(&self) {
        self.inner.report_swap();
    }

    pub fn detach_renderer(&self) {
        self.inner.detach_renderer();
    }

    /// Saves the resume position and stops the event thread. Safe to call more than once.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }
}
