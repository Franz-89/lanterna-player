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

/// A layer of the look of a 3D model, in the order of the keys 1 to 5. The definition repeats the core's; the compiler
/// checks that the two are the same.
pub(crate) type ModelLayer = lc::model3d::ModelLayer;

#[uniffi::remote(Enum)]
pub enum ModelLayer {
    Color,
    Relief,
    Metal,
    Glow,
    Shadows,
}

/// The layers of a set, in the order of the keys.
pub(crate) fn layer_list(set: lc::model3d::ModelLayers) -> Vec<ModelLayer> {
    set.iter().collect()
}

/// The set of the layers in a list (a layer twice counts once).
pub(crate) fn layer_set(list: &[ModelLayer]) -> lc::model3d::ModelLayers {
    list.iter()
        .fold(lc::model3d::ModelLayers::NONE, |set, &layer| {
            set.with(layer)
        })
}

/// What the view switches of the open model say.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ModelViewState {
    /// The triangles are drawn as edges.
    pub wireframe: bool,
    /// The model has triangles: the wireframe means something.
    pub triangles: bool,
    /// The slow turntable runs.
    pub auto_rotate: bool,
    /// The layers of the look that are on, among the ones the file has.
    pub layers: Vec<ModelLayer>,
    /// The layers the file has: only these can be switched.
    pub available: Vec<ModelLayer>,
}

impl From<lc::ModelViewState> for ModelViewState {
    fn from(s: lc::ModelViewState) -> Self {
        ModelViewState {
            wireframe: s.wireframe,
            triangles: s.triangles,
            auto_rotate: s.auto_rotate,
            layers: layer_list(s.layers),
            available: layer_list(s.available),
        }
    }
}

impl From<ModelViewState> for lc::ModelViewState {
    fn from(s: ModelViewState) -> Self {
        Self {
            wireframe: s.wireframe,
            triangles: s.triangles,
            auto_rotate: s.auto_rotate,
            layers: layer_set(&s.layers),
            available: layer_set(&s.available),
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
    /// The most points of a cloud this picture draws (`u64::MAX`: all).
    pub point_budget: u64,
    /// The layers of the look that are drawn.
    pub layers: Vec<ModelLayer>,
}

impl From<lc::model3d::ModelFrame> for ModelFrame {
    fn from(f: lc::model3d::ModelFrame) -> Self {
        ModelFrame {
            view: f.view.to_vec(),
            projection: f.projection.to_vec(),
            eye: f.eye.to_vec(),
            light: f.light.to_vec(),
            wireframe: f.wireframe,
            point_budget: u64::try_from(f.point_budget).unwrap_or(u64::MAX),
            layers: layer_list(f.layers),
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

    /// Switches a layer of the look (colour, relief, metal, glow, shadows) of the open model. Does nothing when the
    /// file does not have the layer; the choice carries over to the models opened after it.
    pub fn model_toggle_layer(&self, layer: ModelLayer) {
        self.inner.model_toggle_layer(layer);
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
    fn the_view_switches_and_their_layers_go_both_ways() {
        use lc::model3d::ModelLayers;
        let core_state = lc::ModelViewState {
            wireframe: true,
            triangles: true,
            auto_rotate: false,
            layers: ModelLayers::only(ModelLayer::Color).with(ModelLayer::Shadows),
            available: ModelLayers::only(ModelLayer::Color)
                .with(ModelLayer::Glow)
                .with(ModelLayer::Shadows),
        };
        let state = ModelViewState::from(core_state);
        assert_eq!(
            state,
            ModelViewState {
                wireframe: true,
                triangles: true,
                auto_rotate: false,
                layers: vec![ModelLayer::Color, ModelLayer::Shadows],
                available: vec![ModelLayer::Color, ModelLayer::Glow, ModelLayer::Shadows],
            }
        );
        assert_eq!(lc::ModelViewState::from(state), core_state);
    }

    #[test]
    fn a_state_without_layers_has_empty_lists() {
        let state = ModelViewState::from(lc::ModelViewState {
            wireframe: false,
            triangles: true,
            auto_rotate: true,
            layers: lc::model3d::ModelLayers::NONE,
            available: lc::model3d::ModelLayers::NONE,
        });
        assert!(state.layers.is_empty() && state.available.is_empty());
    }

    #[test]
    fn a_layer_twice_in_a_list_counts_once() {
        let set = layer_set(&[ModelLayer::Glow, ModelLayer::Glow, ModelLayer::Relief]);
        assert_eq!(
            layer_list(set),
            vec![ModelLayer::Relief, ModelLayer::Glow],
            "the order is the keys', not the list's"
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
            point_budget: 5,
            layers: lc::model3d::ModelLayers::only(ModelLayer::Glow),
        });
        assert_eq!(frame.view, view.to_vec());
        assert_eq!(frame.projection, projection.to_vec());
        assert_eq!(frame.eye, vec![1.0, 2.0, 3.0]);
        assert_eq!(frame.light, vec![0.0, 0.0, 1.0]);
        assert!(frame.wireframe && frame.point_budget == 5);
        assert_eq!(frame.layers, vec![ModelLayer::Glow]);
    }
}
