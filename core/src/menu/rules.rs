//! When an entry of a menu can be used.

use crate::ModelViewState;
use crate::input::Platform;
use crate::media::profile::{MediaProfile, Renderer};
use crate::{mute_locked, volume_locked};

/// What decides whether an entry can be used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MenuFacts {
    /// A file is open.
    pub has_media: bool,
    /// A file is being loaded.
    pub loading: bool,
    /// What the kind of the open file allows.
    pub profile: MediaProfile,
    /// The picture is shown as a sphere.
    pub is_360: bool,
    /// The video carries the motion data that levels its horizon.
    pub can_level: bool,
    /// The window is the small Picture-in-Picture one.
    pub pip: bool,
    /// The file plays on a TV.
    pub casting: bool,
    /// The app has the transcript panel: without it the entry is left out.
    pub transcript_available: bool,
    /// The transcript panel is open.
    pub transcript_open: bool,
    /// The file is a network address.
    pub address: bool,
    /// Files in the playlist.
    pub playlist_count: usize,
    /// There is a file to step to.
    pub has_previous: bool,
    pub has_next: bool,
    /// The slideshow runs.
    pub slideshow: bool,
    /// The picture has a clip to play.
    pub can_motion: bool,
    /// The switches of the open 3D model.
    pub model: Option<ModelViewState>,
    /// The file has a length, so a stretch of it can loop.
    pub can_repeat_ab: bool,
    pub chapter_count: usize,
    pub audio_count: usize,
    /// The sound goes to a receiver, which has the volume.
    pub passthrough: bool,
    pub muted: bool,
}

/// Which entries can be used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Availability {
    /// The Audio and Subtitles menus: they also hold preferences, so they open without a file and for music. A
    /// picture has no use for them.
    pub sound_menus: bool,
    pub playback_menu: bool,
    pub video_menu: bool,
    /// Subtitle tracks and files apply.
    pub subtitles: bool,
    /// The transcript panel applies: the entry is left out otherwise.
    pub transcript: bool,
    pub audio_tracks: bool,
    pub volume: bool,
    pub mute: bool,
    pub play_pause: bool,
    pub seek: bool,
    pub speed: bool,
    pub repeat: bool,
    pub repeat_ab: bool,
    pub shuffle: bool,
    pub playlist: bool,
    pub previous_file: bool,
    pub next_file: bool,
    pub slideshow: bool,
    pub motion: bool,
    /// The file has chapters to list.
    pub chapters: bool,
    /// They can be jumped to.
    pub chapter_jump: bool,
    /// The marks of the series intro apply: the entry is left out otherwise.
    pub intro: bool,
    /// The sleep timer applies: the entry is left out otherwise.
    pub sleep_timer: bool,
    pub phone_remote: bool,
    pub statistics: bool,
    pub image_info: bool,
    /// The photo editor opens: a still picture of a file, flat and settled.
    pub edit: bool,
    /// The view of a 3D model can be turned back, turned by itself and drawn as edges.
    pub model: bool,
    /// The model has triangles: edges mean nothing for a cloud of points.
    pub model_wireframe: bool,
    /// The model has layers of its look to switch.
    pub model_layers: bool,
    pub zoom: bool,
    pub aspect: bool,
    /// Flat and settled only: a sphere has its own view, and a file that is still loading has nothing to crop.
    pub fill_screen: bool,
    pub rotate: bool,
    pub log_colors: bool,
    pub view360: bool,
    pub level_horizon: bool,
    pub reset_view: bool,
    pub screenshot: bool,
    pub always_on_top: bool,
    pub pip: bool,
    pub cast: bool,
    /// The settings and the About panel do not fit in the compact window.
    pub panels: bool,
}

impl MenuFacts {
    pub fn availability(&self, platform: Platform) -> Availability {
        let p = &self.profile;
        let open = self.has_media;
        let settled = open && !self.loading;
        let flat = settled && !self.is_360;
        let sound = !open || p.volume;
        let view360 = open && p.view360;
        let model = p.renderer == Renderer::Model;
        Availability {
            sound_menus: sound,
            playback_menu: open || !self.pip,
            video_menu: open,
            subtitles: open && p.subtitles,
            transcript: open && p.transcript && self.transcript_available,
            audio_tracks: open && self.audio_count > 0,
            volume: sound && !volume_locked(self.passthrough, self.casting),
            mute: sound && !mute_locked(self.passthrough, self.casting, self.muted),
            play_pause: open && p.play_pause,
            seek: open && p.timeline,
            // A TV has no speed, no stretch that loops and no chapters.
            speed: open && p.speed && !self.casting,
            // A 3D model does not play, and mpv knows nothing of it.
            repeat: open && !model,
            repeat_ab: open && self.can_repeat_ab && !self.casting,
            shuffle: settled && self.playlist_count > 1,
            playlist: settled && self.playlist_count > 0 && !self.pip,
            previous_file: open && self.has_previous,
            next_file: open && self.has_next,
            slideshow: open && p.slideshow && (self.slideshow || self.playlist_count > 1),
            motion: open && self.can_motion,
            chapters: open && self.chapter_count > 0,
            chapter_jump: open && self.chapter_count > 0 && !self.casting,
            intro: p.intro_menu,
            sleep_timer: p.sleep_timer,
            phone_remote: !self.pip,
            statistics: open && !self.pip && !model,
            image_info: open && p.info && !self.pip,
            edit: flat && p.edit && !self.address && !self.pip,
            model: open && self.model.is_some(),
            model_wireframe: open && self.model.is_some_and(|m| m.triangles),
            model_layers: open && self.model.is_some_and(|m| !m.available.is_empty()),
            zoom: open && p.zoom_pan && !self.is_360,
            aspect: open && p.aspect,
            fill_screen: flat && p.fill_screen,
            rotate: flat && p.rotate,
            log_colors: settled && p.log_colors,
            view360,
            level_horizon: view360 && self.is_360 && self.can_level,
            reset_view: view360 && self.is_360,
            screenshot: open && p.screenshot,
            always_on_top: !self.pip,
            pip: open && p.pip,
            // A TV cannot be given an address the app does not serve. Windows offers it all the same.
            cast: open
                && p.cast
                && (self.casting || !self.address || platform == Platform::Windows),
            panels: !self.pip,
        }
    }
}
