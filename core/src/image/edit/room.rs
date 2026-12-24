//! Where a crop may be: inside the turned picture and, when it is straightened, clear of its empty corners.

use super::adjustments::Crop;

/// How far a crop stays from the edge of a straightened picture, in pixels: the rounding of the numbers of a
/// crop must not show an empty pixel.
const MARGIN: f64 = 0.02;
/// How often a centre is brought back inside the two shapes in turn before it is pulled to the middle.
const ROUNDS: usize = 32;
/// Pixels that are only the rounding of the maths.
const NOTHING: f64 = 1e-6;

/// A rectangle of the turned picture in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Area {
    pub(crate) left: f64,
    pub(crate) top: f64,
    pub(crate) right: f64,
    pub(crate) bottom: f64,
}

impl Area {
    pub(crate) fn around((x, y): (f64, f64), width: f64, height: f64) -> Self {
        Self {
            left: x - width / 2.0,
            top: y - height / 2.0,
            right: x + width / 2.0,
            bottom: y + height / 2.0,
        }
    }

    pub(crate) fn width(&self) -> f64 {
        self.right - self.left
    }

    pub(crate) fn height(&self) -> f64 {
        self.bottom - self.top
    }

    pub(crate) fn centre(&self) -> (f64, f64) {
        (
            (self.left + self.right) / 2.0,
            (self.top + self.bottom) / 2.0,
        )
    }

    /// The rectangle `t` of the way to `to`.
    fn towards(&self, to: &Self, t: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        Self {
            left: mix(self.left, to.left),
            top: mix(self.top, to.top),
            right: mix(self.right, to.right),
            bottom: mix(self.bottom, to.bottom),
        }
    }
}

/// The turned picture and the angle it is straightened by.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Room {
    width: f64,
    height: f64,
    sin: f64,
    cos: f64,
    /// The picture itself, less the margin.
    inner: (f64, f64),
}

impl Room {
    /// `None` for a picture without a size.
    pub(crate) fn new(angle: f32, (width, height): (u32, u32)) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let angle = if angle.is_finite() {
            f64::from(angle)
        } else {
            0.0
        };
        let (sin, cos) = angle.to_radians().sin_cos();
        let (width, height) = (f64::from(width), f64::from(height));
        let inner = |side: f64| {
            if sin == 0.0 {
                side
            } else {
                (side - 2.0 * MARGIN).max(side / 2.0)
            }
        };
        Some(Self {
            width,
            height,
            sin,
            cos,
            inner: (inner(width), inner(height)),
        })
    }

    pub(crate) fn area(&self, crop: Crop) -> Area {
        let c = crop.clamped();
        let (left, top) = (f64::from(c.x) * self.width, f64::from(c.y) * self.height);
        Area {
            left,
            top,
            right: left + f64::from(c.width) * self.width,
            bottom: top + f64::from(c.height) * self.height,
        }
    }

    pub(crate) fn crop(&self, area: &Area) -> Crop {
        Crop {
            x: (area.left / self.width) as f32,
            y: (area.top / self.height) as f32,
            width: (area.width() / self.width) as f32,
            height: (area.height() / self.height) as f32,
        }
        .clamped()
    }

    /// Width and height, along the axes of the picture, of an upright rectangle.
    fn extent(&self, width: f64, height: f64) -> (f64, f64) {
        let (sin, cos) = (self.sin.abs(), self.cos.abs());
        (width * cos + height * sin, width * sin + height * cos)
    }

    /// How far past each of the eight limits `area` reaches (negative: inside).
    fn past(&self, area: &Area) -> [f64; 8] {
        let (x, y) = area.centre();
        let (dx, dy) = (x - self.width / 2.0, y - self.height / 2.0);
        let (u, v) = (dx * self.cos + dy * self.sin, dy * self.cos - dx * self.sin);
        let (eu, ev) = self.extent(area.width(), area.height());
        let (iu, iv) = ((eu - self.inner.0) / 2.0, (ev - self.inner.1) / 2.0);
        [
            -area.left,
            area.right - self.width,
            -area.top,
            area.bottom - self.height,
            u + iu,
            iu - u,
            v + iv,
            iv - v,
        ]
    }

    /// `area` where nothing of it is outside: moved as little as it takes, and made smaller (in the same shape)
    /// only when it fits nowhere.
    pub(crate) fn inside(&self, area: &Area) -> Area {
        let (width, height) = (area.width().max(0.0), area.height().max(0.0));
        let (eu, ev) = self.extent(width, height);
        let scale = [
            self.width / width,
            self.height / height,
            self.inner.0 / eu,
            self.inner.1 / ev,
        ]
        .into_iter()
        .filter(|s| s.is_finite())
        .fold(1.0, f64::min);
        self.placed(area.centre(), width * scale, height * scale)
    }

    /// The rectangle of this size, which fits, with its centre as near to `centre` as it goes.
    fn placed(&self, centre: (f64, f64), width: f64, height: f64) -> Area {
        let half = |room: f64, size: f64| ((room - size) / 2.0).max(0.0);
        let (eu, ev) = self.extent(width, height);
        let upright = (half(self.width, width), half(self.height, height));
        let tilted = (half(self.inner.0, eu), half(self.inner.1, ev));
        let (mut dx, mut dy) = (centre.0 - self.width / 2.0, centre.1 - self.height / 2.0);
        let along =
            |dx: f64, dy: f64| (dx * self.cos + dy * self.sin, dy * self.cos - dx * self.sin);
        for _ in 0..ROUNDS {
            let (u, v) = along(
                dx.clamp(-upright.0, upright.0),
                dy.clamp(-upright.1, upright.1),
            );
            let (u, v) = (u.clamp(-tilted.0, tilted.0), v.clamp(-tilted.1, tilted.1));
            (dx, dy) = (u * self.cos - v * self.sin, u * self.sin + v * self.cos);
        }
        // The rounds end inside the tilted limits. Both kinds are the same on the two sides of the middle, so a pull
        // towards it brings the rest inside the upright ones and leaves none.
        let pull = [(dx, upright.0), (dy, upright.1)]
            .into_iter()
            .filter(|(at, limit)| at.abs() > limit + NOTHING)
            .map(|(at, limit)| limit / at.abs())
            .fold(1.0, f64::min);
        Area::around(
            (self.width / 2.0 + dx * pull, self.height / 2.0 + dy * pull),
            width,
            height,
        )
    }

    /// The rectangle nearest to `to` on the straight way from `from`, which is inside.
    pub(crate) fn reach(&self, from: &Area, to: &Area) -> Area {
        let t = self
            .past(from)
            .into_iter()
            .zip(self.past(to))
            .filter(|(start, end)| *end > start.max(0.0) + NOTHING)
            .map(|(start, end)| (-start / (end - start)).clamp(0.0, 1.0))
            .fold(1.0, f64::min);
        from.towards(to, t)
    }
}

/// `crop` moved, and made smaller when it must be, so that it shows no empty corner of the picture straightened
/// by `angle` degrees. `turned` is the size of the turned picture.
pub fn crop_inside(crop: Crop, angle: f32, turned: (u32, u32)) -> Crop {
    match Room::new(angle, turned) {
        Some(room) => room.crop(&room.inside(&room.area(crop))),
        None => crop.clamped(),
    }
}
