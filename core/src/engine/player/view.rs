//! The 360 projection and the view.

use super::*;

impl Player {
    /// The projection in effect for the current file: the manual choice, else the file's spherical
    /// metadata, else flat. Also in [`MediaInfo::projection`] when a file loads.
    pub fn projection(&self) -> Projection {
        lock(&self.shared.v360).projection
    }

    /// The projection as it must be drawn right now: [`Player::projection`] with the level that
    /// follows the camera's motion frame by frame when the file has a continuous level. A host that
    /// projects the picture itself (a `render_api` player) reads this before each frame.
    pub fn shown_projection(&self) -> Projection {
        lock(&self.shared.v360).shown()
    }

    /// Forces 360 on or off for the current file (for videos whose metadata is missing or wrong);
    /// `None` goes back to what the file says. The choice lasts until another file is loaded, the
    /// view restarts from the straight-ahead direction, and the listener's `on_projection_changed`
    /// is called (on the event thread) when the result differs. Does nothing while the photo editor
    /// is open.
    pub fn set_projection(&self, choice: Option<ProjectionOverride>) -> Result<()> {
        // A 3D model is no sphere, and a choice kept now would apply to the next file.
        let Some(s) = self.playing()? else {
            return Ok(());
        };
        if s.editing() {
            return Ok(());
        }
        // A clip of a motion photo on screen is not a picture to turn into a sphere.
        s.stop_motion_locked(&mut lock(&s.file));
        let before = lock(&s.v360).projection;
        lock(&s.v360).override_ = choice;
        let now = s.apply_projection(false);
        if now != before {
            let generation = lock(&s.file).generation;
            *lock(&s.projection_notice) = Some((generation, now));
            *lock(&s.wake) = true;
            s.wake_cv.notify_one();
        }
        Ok(())
    }

    /// The current 360 view ([`ViewState::default`] when the video is not 360).
    pub fn view(&self) -> ViewState {
        lock(&self.shared.v360).view
    }

    /// The view, the projection and the rotation that levels the picture before the view turns,
    /// read together, for a host that projects the picture itself (`render_api`). The rotation is
    /// the camera's levelling of a dual-fisheye picture that carries one while
    /// [`Settings::level_horizon`] is on, else `None`: the continuous level at the playback time
    /// last followed when the file has one, else the fixed level, as the shader path applies it.
    /// When the continuous level moves the host is asked to draw again
    /// ([`RenderHost::on_frame_ready`]), also while paused.
    pub fn sphere_view(
        &self,
    ) -> (
        ViewState,
        Projection,
        Option<crate::video360::projection::Rotation>,
    ) {
        let v = lock(&self.shared.v360);
        (v.view, v.projection, v.render_level())
    }

    /// Looks at `yaw` (to the right, wrapped to -180..=180) and `pitch` (up, clamped to +-90) with a
    /// horizontal field of view of `fov` degrees (clamped to 25..=120). Cheap and non-blocking: it
    /// only stores the value; a worker thread pushes the latest one to mpv, so calls at 60-120 Hz
    /// coalesce. Does nothing (and returns `Ok`) when the video is not 360.
    pub fn set_view(&self, yaw: f64, pitch: f64, fov: f64) -> Result<()> {
        check_finite(yaw)?;
        check_finite(pitch)?;
        check_finite(fov)?;
        self.alive()?.update_view(|v| ViewState {
            yaw,
            pitch,
            fov,
            ..v
        });
        Ok(())
    }

    /// Turns the view by `dyaw` (right +) and `dpitch` (up +) degrees; pitch stops at +-90.
    pub fn rotate_view(&self, dyaw: f64, dpitch: f64) -> Result<()> {
        check_finite(dyaw)?;
        check_finite(dpitch)?;
        self.alive()?.update_view(|v| ViewState {
            yaw: v.yaw + dyaw,
            pitch: v.pitch + dpitch,
            ..v
        });
        Ok(())
    }

    /// Zooms by `factor` (> 1 zooms in: the field of view is divided by it), within 25..=120 degrees.
    pub fn zoom_view(&self, factor: f64) -> Result<()> {
        check_finite(factor)?;
        if factor <= 0.0 {
            return Err(CoreError::InvalidArgument(
                "zoom factor must be positive".into(),
            ));
        }
        self.alive()?.update_view(|v| ViewState {
            fov: v.fov / factor,
            ..v
        });
        Ok(())
    }

    /// Back to the direction in the file's metadata (straight ahead without) and a 90 degree field.
    pub fn reset_view(&self) -> Result<()> {
        let s = self.alive()?;
        let initial = ViewState::initial(&lock(&s.v360).projection);
        s.update_view(|_| initial);
        Ok(())
    }
}
