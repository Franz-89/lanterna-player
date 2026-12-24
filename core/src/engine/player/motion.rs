//! The clip of a motion photo on screen in place of the picture.
//!
//! mpv gets the clip as extra tracks of the file that is loaded (`video-add`), so nothing is loaded
//! again and no event of a new file arrives. While it plays, everything mpv reports about it (pause,
//! end, audio track, size) is the clip's and not the picture's: [`Shared::motion_event`] and
//! `ImageViewCtrl::motion_active` keep it from reaching the listener.

use super::*;

/// How long the way back waits for mpv to leave the end of the clip.
const LEAVE_END_TIMEOUT: Duration = Duration::from_millis(500);

/// The clock of the picture counts as back at its start below this many seconds.
const CLOCK_BACK: f64 = 0.1;

/// What a playing clip changed in mpv, to put back.
#[derive(Debug)]
pub(super) struct Playing {
    /// The video track of the picture (not always 1: a better rendering may have replaced it).
    picture_vid: i64,
    /// What `aid` was (`no` for a picture).
    audio: String,
    /// What `keep-open` was (`no` for a still).
    keep_open: String,
}

/// The tracks `video-add` made of the clip, kept for the next time it plays.
#[derive(Debug, Clone, Copy)]
pub(super) struct ClipTracks {
    video: i64,
    audio: Option<i64>,
}

impl Shared {
    /// Starts the clip of the loaded picture; false when there is none to show. Playing already is
    /// not a failure.
    pub(super) fn start_motion(&self) -> Result<bool> {
        let mut f = lock(&self.file);
        if self.stop.load(Ordering::SeqCst) {
            return Err(CoreError::Shutdown);
        }
        if f.motion_play.is_some() {
            return Ok(true);
        }
        let Some(source) = f.motion.clone() else {
            return Ok(false);
        };
        if !f.loaded || !f.is_image() || f.address.is_some() || self.editing() {
            return Ok(false);
        }
        let apply = lock(&self.v360_apply);
        if !self.picture_shown(f.generation) {
            return Ok(false);
        }
        let mpv = &self.mpv;
        let playing = Playing {
            picture_vid: mpv
                .get_property_string("vid")?
                .parse()
                .map_err(|_| CoreError::Io("the picture has no video track".into()))?,
            audio: mpv.get_property_string("aid")?,
            keep_open: mpv.get_property_string("keep-open")?,
        };
        // With `keep-open=no` the file would end with the clip and the playlist would go on.
        mpv.set_property_string("file-local-options/keep-open", "yes")?;
        // The mirror and the turn are the picture's, not the clip's.
        self.flip_rows(false);
        self.swap_turn(None);
        let tracks = match f.motion_tracks {
            Some(tracks) => self.select_clip(tracks, true),
            None => self.add_clip(&source),
        };
        let tracks = match tracks {
            Ok(tracks) => tracks,
            Err(e) => {
                self.restore_playing(&playing);
                self.flip_rows(f.is_mirrored());
                self.swap_turn(f.tiles_turn());
                return Err(e);
            }
        };
        f.motion_tracks = Some(tracks);
        f.motion_play = Some(playing);
        lock(&self.image_view).motion_active = true;
        lock(&self.state).motion = true;
        drop(apply);
        drop(f);
        self.slideshow_interact();
        self.notify_state_async();
        Ok(true)
    }

    /// Whether the picture of file `generation` is on screen as an image that is not a 360 view:
    /// the clip can take its place. Caller holds `v360_apply`.
    fn picture_shown(&self, generation: u64) -> bool {
        let iv = lock(&self.image_view);
        iv.usable() && iv.generation == generation
    }

    /// Adds the clip to the file: all its tracks, with the video selected. The first time only.
    fn add_clip(&self, source: &crate::image::MotionSource) -> Result<ClipTracks> {
        let mpv = &self.mpv;
        let path = mpv.get_property_string("path")?;
        let known: Vec<_> = parse_tracks(&mpv.get_property_node("track-list")?)
            .into_iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .map(|t| t.id)
            .collect();
        self.free_demuxer_choice();
        mpv.command(&["video-add", &source.url(Path::new(&path)), "select"])?;
        let video = mpv
            .get_property_string("vid")?
            .parse()
            .map_err(|_| CoreError::Io("the clip has no video track".into()))?;
        let audio = parse_tracks(&mpv.get_property_node("track-list")?)
            .into_iter()
            .find(|t| t.kind == TrackKind::Audio && t.external && !known.contains(&t.id))
            .map(|t| t.id);
        let tracks = ClipTracks { video, audio };
        self.select_clip(tracks, false)
    }

    /// Shows the tracks of the clip and lets it run. From a second play the clip starts again
    /// from its first frame.
    fn select_clip(&self, tracks: ClipTracks, again: bool) -> Result<ClipTracks> {
        let mpv = &self.mpv;
        if again {
            mpv.command(&["seek", "0", "absolute+exact"])?;
            mpv.set_property_i64("vid", tracks.video)?;
        }
        match tracks.audio {
            Some(audio) => mpv.set_property_i64("aid", audio)?,
            None => mpv.set_property_string("aid", "no")?,
        }
        // A TV that is not silent yet keeps the player paused: the clip must not sound over it.
        mpv.set_property_bool("pause", self.is_waiting())?;
        Ok(tracks)
    }

    /// Gives the picture back its screen and puts back what the clip changed. Does nothing when
    /// no clip plays.
    pub(super) fn stop_motion_locked(&self, f: &mut FileCtx) {
        let Some(playing) = f.motion_play.take() else {
            return;
        };
        {
            let _apply = lock(&self.v360_apply);
            self.restore_playing(&playing);
            self.flip_rows(f.is_mirrored());
            self.swap_turn(f.tiles_turn());
            lock(&self.image_view).motion_active = false;
            lock(&self.state).motion = false;
        }
        self.slideshow_interact();
        self.notify_state_async();
        if let Some(file) = f.rendering_waiting.take() {
            let generation = f.generation;
            if let Err(e) = self.swap_in(f, generation, &file) {
                log::warn!("cannot show the better rendering held back by the clip: {e}");
            }
        }
    }

    /// The picture on screen, its clock at 0, nothing paused (unless a TV holds the player back), and the
    /// options as they were.
    fn restore_playing(&self, playing: &Playing) {
        let mpv = &self.mpv;
        let steps: [(&str, Result<()>); 3] = [
            (
                "the picture",
                mpv.set_property_i64("vid", playing.picture_vid),
            ),
            ("the audio", mpv.set_property_string("aid", &playing.audio)),
            (
                "the pause",
                mpv.set_property_bool("pause", self.is_waiting()),
            ),
        ];
        for (what, result) in steps {
            if let Err(e) = result {
                log::warn!("cannot put back {what} after the clip: {e}");
            }
        }
        if let Err(e) = mpv.command(&["seek", "0", "absolute+exact"]) {
            log::warn!("cannot put the clock of the picture back at 0: {e}");
        }
        // The file must have left its end before it may end: `keep-open` is what keeps it there.
        // The seek is asked, not done: the clock of the picture is back at its start only when mpv
        // has made it, and the state must not say the picture is back before.
        let left = Instant::now() + LEAVE_END_TIMEOUT;
        while (mpv.get_property_bool("eof-reached").unwrap_or(false)
            || mpv.get_property_f64("time-pos").unwrap_or(0.0) > CLOCK_BACK)
            && Instant::now() < left
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        if let Err(e) = mpv.set_property_string("file-local-options/keep-open", &playing.keep_open)
        {
            log::warn!("cannot put keep-open back after the clip: {e}");
        }
    }

    /// Event thread: a property the clip changes changed. True when the clip is what changed it,
    /// and the state of the file must be left alone; the end of the clip brings the picture back.
    pub(super) fn motion_event(&self, name: &str, value: &MpvNode) -> bool {
        if !is_clip_property(name) {
            return false;
        }
        let mut f = lock(&self.file);
        if f.motion_play.is_none() {
            // A clip played on this file: the event may be one it caused that arrived after it was
            // stopped (stopped soon after it started, or started again at once), with a value mpv
            // has left since. A newer event carries the value of now, so the old one is dropped;
            // the file lock keeps a clip from starting between the look and the answer.
            return f.motion_tracks.is_some()
                && self
                    .mpv
                    .get_property_node(name)
                    .is_ok_and(|now| !same_value(name, &now, value));
        }
        if name == "eof-reached" && matches!(value, MpvNode::Flag(true)) {
            self.stop_motion_locked(&mut f);
        }
        true
    }

    /// Whether the clip is on screen (the listener is not told of the restarts it causes).
    pub(super) fn motion_plays(&self) -> bool {
        lock(&self.file).motion_play.is_some()
    }
}

/// Whether two reports of `name` say the same: tracks by their id (mpv reports `aid` as a number
/// or as `no`, whichever way it was set).
fn same_value(name: &str, a: &MpvNode, b: &MpvNode) -> bool {
    if name == "aid" {
        track_id(a) == track_id(b)
    } else {
        a == b
    }
}

/// The properties a clip changes: while it plays they are its own.
fn is_clip_property(name: &str) -> bool {
    matches!(
        name,
        "pause"
            | "eof-reached"
            | "aid"
            | "paused-for-cache"
            | "demuxer-cache-time"
            | "audio-out-params/format"
    )
}

impl Player {
    /// Plays the clip of the loaded motion photo once, with sound, in place of the picture; the
    /// picture comes back by itself. `Ok(false)` when there is no clip to play now: no picture,
    /// none in it, a 360 view, an address. Playing already is `Ok(true)`. The listener hears only
    /// [`PlaybackState::motion`]: no end of file, track or size of the clip.
    pub fn play_motion(&self) -> Result<bool> {
        self.alive()?.start_motion()
    }

    /// Brings the picture back before the clip ends. Does nothing when no clip plays.
    pub fn stop_motion(&self) -> Result<()> {
        let s = self.alive()?;
        s.stop_motion_locked(&mut lock(&s.file));
        Ok(())
    }

    /// Plays the clip, or stops it when it plays. Returns whether it plays now.
    pub fn toggle_motion(&self) -> Result<bool> {
        let s = self.alive()?;
        if s.motion_plays() {
            self.stop_motion()?;
            return Ok(false);
        }
        s.start_motion()
    }

    /// Whether the loaded picture has a clip that [`Player::play_motion`] can show now (not in a
    /// 360 view). Cheap, for the state of a button or menu entry.
    pub fn motion_available(&self) -> bool {
        let Ok(s) = self.alive() else {
            return false;
        };
        let f = lock(&s.file);
        f.motion.is_some()
            && f.loaded
            && f.is_image()
            && !s.editing()
            && lock(&s.image_view).usable()
    }
}
