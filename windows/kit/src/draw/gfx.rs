//! Graphics device objects shared by all panels (Direct3D, Direct2D, DirectComposition,
//! DirectWrite), the [`Fonts`] set, the [`Canvas`] drawing helper and the [`Panel`] visual.

mod canvas;
mod device;
mod fonts;
mod panel;
#[cfg(any(test, feature = "test-support"))]
mod snapshot;

pub use canvas::*;
pub use device::*;
pub use fonts::*;
pub use panel::*;
#[cfg(any(test, feature = "test-support"))]
pub use snapshot::*;

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};

use crate::theme::Color;
use crate::util::Rect;

pub type Result<T> = windows::core::Result<T>;

pub fn d2d_color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

pub fn d2d_rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

// Only fixed theme palettes are cached. Moving the endpoints reuses a brush
// across all control sizes and monitor scales, including during scrubbing.
