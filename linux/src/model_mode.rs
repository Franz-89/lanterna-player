//! 3D models: what the pointer and the keys do to the open model, and the clock the animations
//! run on. The camera, the inertia and the turntable are the core's (`Player::model_*`); drawing
//! is `video/model.rs`. This is the part that turns gestures and commands into calls to the core.
//! Mirrors `windows/src/model_mode`.

use std::sync::OnceLock;
use std::time::Instant;

use lanterna_core::ModelDetails;
use lanterna_core::model3d::Warning;

pub(crate) mod ui;

#[cfg(test)]
mod tests;

/// Seconds on a steady clock that starts with the first call: the one time base the core wants
/// for the drag, its release and the animation ticks.
pub(crate) fn seconds() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// What a drag on the model does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragKind {
    /// Turns the model around its centre (left button).
    Orbit,
    /// Moves it in the view plane (middle button, or Shift and the left button).
    Pan,
}

/// A drag of the model that is running: what it does and where the pointer was last, in
/// overlay coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ModelDrag {
    pub kind: DragKind,
    pub last: (f32, f32),
}

/// What a press with `middle` (the middle button, else the left one) and `shift` does. `None`: the
/// press is not on the model, which is to say a model is not open or the point is on the bar, a
/// control or the header (the header moves the window by itself).
pub(crate) fn drag_for_press(
    model_open: bool,
    on_chrome: bool,
    middle: bool,
    shift: bool,
) -> Option<DragKind> {
    if !model_open || on_chrome {
        return None;
    }
    Some(if middle || shift {
        DragKind::Pan
    } else {
        DragKind::Orbit
    })
}

/// The point the wheel and the pinch zoom towards: the pointer, or the centre of the view when it
/// is not over it.
pub(crate) fn zoom_point(mouse: Option<(f32, f32)>, viewport: (f64, f64)) -> (f64, f64) {
    mouse.map_or((viewport.0 / 2.0, viewport.1 / 2.0), |(x, y)| {
        (f64::from(x), f64::from(y))
    })
}

/// A wheel turn of `delta` notches (positive: down) as the notches the core zooms by (positive:
/// in), whole or fractional.
pub(crate) fn wheel_zoom_steps(delta: f64) -> f64 {
    -delta
}

/// The model names a file it could not find: its colours or textures may be wrong.
pub(crate) fn lacks_files(details: &ModelDetails) -> bool {
    details
        .warnings
        .iter()
        .any(|w| matches!(w, Warning::MissingFile(_)))
}
