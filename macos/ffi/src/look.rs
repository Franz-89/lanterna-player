//! The 360 look rules of core (`video360::look`, `video360::orient`) for the Mac app: the drag, the coast and the
//! reset of the view (methods of the core player, one clock passed in), the numbers the compass shows and the plan
//! of shapes the orientation sphere paints. Calls are cheap and take plain numbers: the app calls one of them per
//! pointer move or per frame.

use lanterna_core::video360::{look as core, orient};

use crate::player::Player;

/// The fixed numbers of the 360 look.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct LookConstants {
    /// Degrees one arrow key press turns the view.
    pub key_step_deg: f64,
    /// Zoom factor of one wheel notch.
    pub zoom_step: f64,
}

#[uniffi::export]
pub fn look_constants() -> LookConstants {
    LookConstants {
        key_step_deg: core::KEY_STEP_DEG,
        zoom_step: core::ZOOM_STEP,
    }
}

/// The drag, the coast and the reset of the view. `now` is seconds on any steady clock, the same one for every
/// call; `y` of a pointer grows downwards (the app flips AppKit's).
#[uniffi::export]
impl Player {
    /// A drag starts at `(x, y)`; whatever moved the view by itself stops.
    pub fn look_begin(&self, x: f64, y: f64) {
        self.inner.look_begin((x, y));
    }

    /// The pointer moved to `(x, y)` over a `width` x `height` picture: the view follows. True when it moved.
    pub fn look_move(&self, x: f64, y: f64, now: f64, width: f64, height: f64) -> bool {
        self.inner.look_move((x, y), now, (width, height))
    }

    /// The drag ends; with `coast` a fast release goes on turning. True when a drag was running.
    pub fn look_end(&self, now: f64, coast: bool) -> bool {
        self.inner.look_end(now, coast)
    }

    /// Starts the eased return to the initial view; false when the view is already there.
    pub fn look_reset(&self, now: f64) -> bool {
        self.inner.look_reset(now)
    }

    /// Stops a coast or a reset under way.
    pub fn look_cancel(&self) {
        self.inner.look_cancel();
    }

    /// Advances the coast or the reset to `now`; true while more frames are needed.
    pub fn look_tick(&self, now: f64) -> bool {
        self.inner.look_tick(now)
    }

    /// A coast or a reset runs.
    pub fn look_is_moving(&self) -> bool {
        self.inner.look_is_moving()
    }

    /// A drag runs.
    pub fn look_is_dragging(&self) -> bool {
        self.inner.look_is_dragging()
    }
}

/// The heading the compass shows for a yaw, 0 to 359.
#[uniffi::export]
pub fn look_heading_degrees(yaw: f64) -> u32 {
    core::heading_degrees(yaw)
}

/// The field of view the message shows, in whole degrees.
#[uniffi::export]
pub fn look_fov_degrees(fov: f64) -> u32 {
    core::fov_degrees(fov)
}

/// A colour of the orientation sphere: the core fixes the axis colours and white, the app's theme gives the others.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum OrientInk {
    Rgb { r: f32, g: f32, b: f32 },
    Text,
    HoverBg,
}

impl From<orient::Ink> for OrientInk {
    fn from(ink: orient::Ink) -> Self {
        match (ink.rgb(), ink) {
            (Some([r, g, b]), _) => OrientInk::Rgb { r, g, b },
            (None, orient::Ink::HoverBg) => OrientInk::HoverBg,
            (None, _) => OrientInk::Text,
        }
    }
}

/// One shape of the orientation sphere, in the pixels of its square (origin top left, `y` down). `alpha` multiplies
/// an `Rgb` ink; the two theme inks keep their own opacity.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum OrientShape {
    /// A white radial glow, `alpha` at the centre fading to nothing at `r`.
    Glow {
        cx: f32,
        cy: f32,
        r: f32,
        alpha: f32,
    },
    Disc {
        cx: f32,
        cy: f32,
        r: f32,
        ink: OrientInk,
        alpha: f32,
    },
    Line {
        ax: f32,
        ay: f32,
        bx: f32,
        by: f32,
        width: f32,
        ink: OrientInk,
        alpha: f32,
    },
    /// The front letter, centred on `(x, y)`.
    Letter {
        x: f32,
        y: f32,
        ink: OrientInk,
        alpha: f32,
    },
}

impl From<orient::Shape> for OrientShape {
    fn from(shape: orient::Shape) -> Self {
        match shape {
            orient::Shape::Glow { c, r, alpha } => OrientShape::Glow {
                cx: c.0,
                cy: c.1,
                r,
                alpha,
            },
            orient::Shape::Disc { c, r, ink, alpha } => OrientShape::Disc {
                cx: c.0,
                cy: c.1,
                r,
                ink: ink.into(),
                alpha,
            },
            orient::Shape::Line {
                a,
                b,
                width,
                ink,
                alpha,
            } => OrientShape::Line {
                ax: a.0,
                ay: a.1,
                bx: b.0,
                by: b.1,
                width,
                ink: ink.into(),
                alpha,
            },
            orient::Shape::Letter { c, ink, alpha } => OrientShape::Letter {
                x: c.0,
                y: c.1,
                ink: ink.into(),
                alpha,
            },
        }
    }
}

/// What the orientation sphere paints for a view in a square of `diameter` pixels, in drawing order.
#[uniffi::export]
pub fn orient_plan(yaw: f64, pitch: f64, roll: f64, diameter: f32, hot: bool) -> Vec<OrientShape> {
    orient::plan(yaw, pitch, roll, diameter, hot)
        .into_iter()
        .map(Into::into)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_crosses_the_bridge_in_drawing_order() {
        let plan = orient_plan(10.0, 20.0, 0.0, 64.0, true);
        assert!(matches!(
            plan[0],
            OrientShape::Disc {
                ink: OrientInk::HoverBg,
                ..
            }
        ));
        assert!(matches!(plan[1], OrientShape::Glow { .. }));
        assert!(matches!(
            plan.last(),
            Some(OrientShape::Disc {
                ink: OrientInk::Text,
                ..
            })
        ));
        assert!(plan.iter().any(|s| matches!(s, OrientShape::Letter { .. })));
    }

    #[test]
    fn the_axis_colours_are_the_cores() {
        assert_eq!(
            OrientInk::from(orient::Ink::Blue),
            OrientInk::Rgb {
                r: 0.42,
                g: 0.66,
                b: 1.0
            }
        );
    }
}
