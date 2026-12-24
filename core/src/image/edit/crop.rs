//! Crops: the largest upright one inside a straightened picture, and the fixed shapes.

use super::adjustments::Crop;

/// The largest crop with the shape of the picture that stays inside it when it is turned by
/// `angle` degrees, centred. `width` and `height` are those of the turned picture.
pub fn largest_crop(angle: f32, width: u32, height: u32) -> Crop {
    if !angle.is_finite() || width == 0 || height == 0 {
        return Crop::FULL;
    }
    let (sin, cos) = f64::from(angle).to_radians().sin_cos();
    let (sin, cos) = (sin.abs(), cos.abs());
    let (w, h) = (f64::from(width), f64::from(height));
    // A rectangle `s` times the picture has its corners at (±s w/2, ±s h/2): after the turn they
    // must be inside the picture, along both of its axes.
    let along_x = w / (w * cos + h * sin);
    let along_y = h / (w * sin + h * cos);
    let s = along_x.min(along_y).clamp(0.0, 1.0) as f32;
    Crop {
        x: (1.0 - s) / 2.0,
        y: (1.0 - s) / 2.0,
        width: s,
        height: s,
    }
    .clamped()
}

/// The ratio of a fixed shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ratio {
    /// That of the turned picture.
    Original,
    Square,
    FourThree,
    ThreeTwo,
    SixteenNine,
}

/// A fixed shape of the crop, wide or tall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub ratio: Ratio,
    /// Tall instead of wide (4:3, 3:2 and 16:9 only).
    pub portrait: bool,
}

impl Shape {
    /// Width over height.
    pub(crate) fn aspect(self, turned: (u32, u32)) -> f64 {
        let wide = match self.ratio {
            Ratio::Original => return f64::from(turned.0) / f64::from(turned.1.max(1)),
            Ratio::Square => return 1.0,
            Ratio::FourThree => 4.0 / 3.0,
            Ratio::ThreeTwo => 3.0 / 2.0,
            Ratio::SixteenNine => 16.0 / 9.0,
        };
        if self.portrait { 1.0 / wide } else { wide }
    }
}

/// The largest crop of `shape` inside `current`, centred in it. `turned` is the size of the turned
/// picture in pixels (the crop is a fraction of it, so its shape depends on it).
pub fn fit_shape(current: Crop, turned: (u32, u32), shape: Shape) -> Crop {
    let current = current.clamped();
    let (w, h) = (f64::from(turned.0), f64::from(turned.1));
    let (cw, ch) = (f64::from(current.width) * w, f64::from(current.height) * h);
    let aspect = shape.aspect(turned);
    let (nw, nh) = if cw / ch > aspect {
        (ch * aspect, ch)
    } else {
        (cw, cw / aspect)
    };
    let (fw, fh) = ((nw / w) as f32, (nh / h) as f32);
    Crop {
        x: current.x + (current.width - fw) / 2.0,
        y: current.y + (current.height - fh) / 2.0,
        width: fw,
        height: fh,
    }
    .clamped()
}
