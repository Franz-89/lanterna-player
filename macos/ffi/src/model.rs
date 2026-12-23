//! 3D models: the view of the open model (camera, wireframe, turntable) and the frame a renderer draws.
//! Core owns every rule; the Swift side only forwards pointer input and draws what `modelFrame` says.

use lanterna_core as lc;

use crate::mirror::mirror_enum;
use crate::player::Player;

/// The depth range the renderer's clip space uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DepthRange {
    /// OpenGL: clip depth runs from -1 to 1.
    MinusOneToOne,
    /// Direct3D and Metal: clip depth runs from 0 to 1.
    ZeroToOne,
}

mirror_enum!(lc::model3d::DepthRange, DepthRange; MinusOneToOne, ZeroToOne);

/// What the view switches of the open model say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ModelViewState {
    /// The triangles are drawn as edges.
    pub wireframe: bool,
    /// The slow turntable runs.
    pub auto_rotate: bool,
}

impl From<lc::ModelViewState> for ModelViewState {
    fn from(s: lc::ModelViewState) -> Self {
        ModelViewState {
            wireframe: s.wireframe,
            auto_rotate: s.auto_rotate,
        }
    }
}

impl From<ModelViewState> for lc::ModelViewState {
    fn from(s: ModelViewState) -> Self {
        Self {
            wireframe: s.wireframe,
            auto_rotate: s.auto_rotate,
            layers: lc::model3d::ModelLayers::ALL,
            available: lc::model3d::ModelLayers::NONE,
        }
    }
}

/// One picture of the open model. Matrices are column-major (16 values).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ModelFrame {
    /// World to view.
    pub view: Vec<f32>,
    /// View to clip, in the depth range asked for.
    pub projection: Vec<f32>,
    /// The eye in the world (3 values).
    pub eye: Vec<f32>,
    /// Unit vector from the model to the main light (3 values); it follows the camera.
    pub light: Vec<f32>,
    pub wireframe: bool,
}

impl From<lc::model3d::ModelFrame> for ModelFrame {
    fn from(f: lc::model3d::ModelFrame) -> Self {
        ModelFrame {
            view: f.view.to_vec(),
            projection: f.projection.to_vec(),
            eye: f.eye.to_vec(),
            light: f.light.to_vec(),
            wireframe: f.wireframe,
        }
    }
}

/// The 3D model that is the open file (all of these do nothing when none is open). Times are seconds on
/// one steady clock the app chooses and uses for every call. Pointers and viewports are in pixels, the
/// pointer from the top left. Each change asks the render host to draw again (`RenderHost.onFrameReady`);
/// `modelTick` then says whether the picture changed, and `modelIsAnimating` whether to keep ticking.
#[uniffi::export]
impl Player {
    pub fn model_begin_drag(&self) {
        self.inner.model_begin_drag();
    }

    pub fn model_orbit(&self, dx: f64, dy: f64, width: f64, height: f64, now: f64) {
        self.inner.model_orbit(dx, dy, (width, height), now);
    }

    pub fn model_pan(&self, dx: f64, dy: f64, width: f64, height: f64) {
        self.inner.model_pan(dx, dy, (width, height));
    }

    pub fn model_release(&self, now: f64) {
        self.inner.model_release(now);
    }

    /// Wheel notches, positive zooms in, towards the pointer `(x, y)`.
    pub fn model_zoom_steps(&self, steps: f64, x: f64, y: f64, width: f64, height: f64) {
        self.inner.model_zoom_steps(steps, (x, y), (width, height));
    }

    /// A pinch factor, above 1 zooms in, towards the pointer `(x, y)`.
    pub fn model_zoom_factor(&self, factor: f64, x: f64, y: f64, width: f64, height: f64) {
        self.inner
            .model_zoom_factor(factor, (x, y), (width, height));
    }

    pub fn model_key_orbit(&self, dyaw_steps: f64, dpitch_steps: f64) {
        self.inner.model_key_orbit(dyaw_steps, dpitch_steps);
    }

    pub fn model_reset(&self) {
        self.inner.model_reset();
    }

    pub fn model_set_wireframe(&self, on: bool) {
        self.inner.model_set_wireframe(on);
    }

    pub fn model_set_auto_rotate(&self, on: bool) {
        self.inner.model_set_auto_rotate(on);
    }

    /// The switches of the open model, `None` when the open file is not a model.
    pub fn model_state(&self) -> Option<ModelViewState> {
        self.inner.model_state().map(Into::into)
    }

    pub fn model_tick(&self, now: f64) -> bool {
        self.inner.model_tick(now)
    }

    pub fn model_is_animating(&self) -> bool {
        self.inner.model_is_animating()
    }

    /// What a renderer needs to draw the open model, `None` when the open file is not a model.
    pub fn model_frame(&self, width: f64, height: f64, depth: DepthRange) -> Option<ModelFrame> {
        self.inner
            .model_frame(width, height, depth.into())
            .map(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_depth_range_goes_both_ways() {
        for (ffi, core) in [
            (
                DepthRange::MinusOneToOne,
                lc::model3d::DepthRange::MinusOneToOne,
            ),
            (DepthRange::ZeroToOne, lc::model3d::DepthRange::ZeroToOne),
        ] {
            assert_eq!(lc::model3d::DepthRange::from(ffi), core);
            assert_eq!(DepthRange::from(core), ffi);
        }
    }

    #[test]
    fn the_view_switches_are_copied() {
        let state = ModelViewState::from(lc::ModelViewState {
            wireframe: true,
            auto_rotate: false,
            layers: lc::model3d::ModelLayers::NONE,
            available: lc::model3d::ModelLayers::NONE,
        });
        assert_eq!(
            state,
            ModelViewState {
                wireframe: true,
                auto_rotate: false
            }
        );
    }

    #[test]
    fn a_frame_keeps_its_matrices_in_order_and_its_sizes() {
        let mut view = [0.0f32; 16];
        let mut projection = [0.0f32; 16];
        for i in 0..16 {
            view[i] = i as f32;
            projection[i] = 100.0 + i as f32;
        }
        let frame = ModelFrame::from(lc::model3d::ModelFrame {
            view,
            projection,
            eye: [1.0, 2.0, 3.0],
            light: [0.0, 0.0, 1.0],
            wireframe: true,
        });
        assert_eq!(frame.view, view.to_vec());
        assert_eq!(frame.projection, projection.to_vec());
        assert_eq!(frame.eye, vec![1.0, 2.0, 3.0]);
        assert_eq!(frame.light, vec![0.0, 0.0, 1.0]);
        assert!(frame.wireframe);
    }
}
