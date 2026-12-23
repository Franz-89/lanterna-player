//! The frame of the crop over the picture: where it is drawn, what of it is under the pointer, and the crop a drag
//! or a key makes. Everything is in physical pixels of the surface the picture is on.

use crate::image::edit::{Adjustments, Area, Crop, Room, Shape};

/// How near the pointer takes hold of an edge or a corner, and the size of a drawn handle, at a scale of 1.
const REACH: f64 = 14.0;
const HANDLE: f64 = 12.0;
/// Smallest side of the frame at a scale of 1.
const MIN_SIDE: f64 = 32.0;

/// A handle of the frame, clockwise from the top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl Handle {
    pub const ALL: [Handle; 8] = [
        Handle::TopLeft,
        Handle::Top,
        Handle::TopRight,
        Handle::Right,
        Handle::BottomRight,
        Handle::Bottom,
        Handle::BottomLeft,
        Handle::Left,
    ];

    /// The name of the text a screen reader says.
    pub const fn name_id(self) -> &'static str {
        match self {
            Handle::TopLeft => "edit_crop_top_left",
            Handle::Top => "edit_crop_top",
            Handle::TopRight => "edit_crop_top_right",
            Handle::Right => "edit_crop_right",
            Handle::BottomRight => "edit_crop_bottom_right",
            Handle::Bottom => "edit_crop_bottom",
            Handle::BottomLeft => "edit_crop_bottom_left",
            Handle::Left => "edit_crop_left",
        }
    }

    /// Which edges it moves: -1 the left or the top one, 1 the right or the bottom one, 0 none.
    const fn moves(self) -> (i8, i8) {
        match self {
            Handle::TopLeft => (-1, -1),
            Handle::Top => (0, -1),
            Handle::TopRight => (1, -1),
            Handle::Right => (1, 0),
            Handle::BottomRight => (1, 1),
            Handle::Bottom => (0, 1),
            Handle::BottomLeft => (-1, 1),
            Handle::Left => (-1, 0),
        }
    }

    fn moving(edges: (i8, i8)) -> Option<Handle> {
        Handle::ALL.into_iter().find(|h| h.moves() == edges)
    }
}

/// What of the frame the pointer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grab {
    Handle(Handle),
    /// The inside, which moves the whole frame.
    Inside,
}

/// The pointer over the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PictureCursor {
    Move,
    /// Left and right.
    ResizeX,
    /// Up and down.
    ResizeY,
    /// From the top left to the bottom right.
    ResizeFalling,
    /// From the bottom left to the top right.
    ResizeRising,
    /// The gray point is picked.
    Pick,
}

impl Grab {
    pub const fn cursor(self) -> PictureCursor {
        match self {
            Grab::Inside => PictureCursor::Move,
            Grab::Handle(Handle::Left | Handle::Right) => PictureCursor::ResizeX,
            Grab::Handle(Handle::Top | Handle::Bottom) => PictureCursor::ResizeY,
            Grab::Handle(Handle::TopLeft | Handle::BottomRight) => PictureCursor::ResizeFalling,
            Grab::Handle(Handle::TopRight | Handle::BottomLeft) => PictureCursor::ResizeRising,
        }
    }
}

/// The frame as it is now.
#[derive(Debug, Clone)]
pub struct CropFrame {
    /// The turned picture on the surface: left, top, width, height.
    picture: [f64; 4],
    room: Room,
    /// The size of the turned picture.
    turned: (f64, f64),
    area: Area,
    /// Width over height, when the shape is kept.
    aspect: Option<f64>,
    scale: f64,
}

impl CropFrame {
    /// `picture` is where the whole turned picture lies ([`Player::edit_picture_rect`](crate::Player::edit_picture_rect)
    /// with the crop tool on), `source` the size of the photo before its turns, `scale` the scale of the screen.
    /// `None` when the picture has no size.
    pub fn new(
        picture: [f64; 4],
        source: (u32, u32),
        adjustments: &Adjustments,
        shape: Option<Shape>,
        scale: f64,
    ) -> Option<Self> {
        let [_, _, width, height] = picture;
        if !picture.iter().all(|v| v.is_finite()) || width <= 0.0 || height <= 0.0 {
            return None;
        }
        let turned = adjustments.turned_size(source.0, source.1);
        let room = Room::new(adjustments.straighten, turned)?;
        Some(Self {
            picture,
            room,
            turned: (f64::from(turned.0), f64::from(turned.1)),
            area: room.area(adjustments.crop),
            aspect: shape.map(|s| s.aspect(turned)),
            scale: if scale.is_finite() && scale > 0.0 {
                scale
            } else {
                1.0
            },
        })
    }

    /// The frame on the surface: left, top, width, height.
    pub fn rect(&self) -> [f64; 4] {
        let [x, y, w, h] = self.picture;
        let (kx, ky) = (w / self.turned.0, h / self.turned.1);
        [
            x + self.area.left * kx,
            y + self.area.top * ky,
            self.area.width() * kx,
            self.area.height() * ky,
        ]
    }

    /// The lines at the thirds, two upright and two level: from (x, y) to (x, y).
    pub fn thirds(&self) -> [[f64; 4]; 4] {
        let [x, y, w, h] = self.rect();
        let upright = |k: f64| [x + w * k, y, x + w * k, y + h];
        let level = |k: f64| [x, y + h * k, x + w, y + h * k];
        [
            upright(1.0 / 3.0),
            upright(2.0 / 3.0),
            level(1.0 / 3.0),
            level(2.0 / 3.0),
        ]
    }

    /// The eight handles as squares around their point.
    pub fn handles(&self) -> [(Handle, [f64; 4]); 8] {
        let [x, y, w, h] = self.rect();
        let side = HANDLE * self.scale;
        Handle::ALL.map(|handle| {
            let (mx, my) = handle.moves();
            let at = |edge: i8, start: f64, size: f64| start + size * f64::from(edge + 1) / 2.0;
            (
                handle,
                [
                    at(mx, x, w) - side / 2.0,
                    at(my, y, h) - side / 2.0,
                    side,
                    side,
                ],
            )
        })
    }

    /// What of the frame is at a point: the corners first, then the whole length of the edges, then the inside.
    pub fn hit(&self, px: f64, py: f64) -> Option<Grab> {
        let [x, y, w, h] = self.rect();
        let reach = REACH * self.scale;
        // -1 near the first edge, 1 near the second, 0 between them. A small frame keeps an inside to hold.
        let near = |at: f64, start: f64, size: f64| -> Option<i8> {
            let within = reach.min(size / 4.0);
            let end = start + size;
            if !(at >= start - reach && at <= end + reach) {
                None
            } else if at <= start + within {
                Some(-1)
            } else if at >= end - within {
                Some(1)
            } else {
                Some(0)
            }
        };
        match (near(px, x, w)?, near(py, y, h)?) {
            (0, 0) => Some(Grab::Inside),
            edges => Handle::moving(edges).map(Grab::Handle),
        }
    }

    /// The crop once what is `grab`bed moved by (`dx`, `dy`) on the surface. A shape is kept, the frame stays on
    /// the picture and away from the empty corners, and it never gets smaller than a hand can hold.
    pub fn dragged(&self, grab: Grab, dx: f64, dy: f64) -> Crop {
        if !dx.is_finite() || !dy.is_finite() {
            return self.room.crop(&self.area);
        }
        let (kx, ky) = (
            self.turned.0 / self.picture[2],
            self.turned.1 / self.picture[3],
        );
        let (dx, dy) = (dx * kx, dy * ky);
        let start = self.room.inside(&self.area);
        let area = match grab {
            Grab::Inside => self.room.inside(&Area {
                left: start.left + dx,
                top: start.top + dy,
                right: start.right + dx,
                bottom: start.bottom + dy,
            }),
            Grab::Handle(handle) => {
                let min = MIN_SIDE * self.scale;
                let min = (
                    (min * kx).min(start.width()),
                    (min * ky).min(start.height()),
                );
                match self.aspect {
                    Some(aspect) => self.resized_in_shape(start, handle, (dx, dy), min, aspect),
                    None => self.resized(start, handle, (dx, dy), min),
                }
            }
        };
        self.room.crop(&area)
    }

    fn resized(&self, start: Area, handle: Handle, by: (f64, f64), min: (f64, f64)) -> Area {
        let (mx, my) = handle.moves();
        let mut to = start;
        match mx {
            -1 => to.left = (start.left + by.0).min(start.right - min.0),
            1 => to.right = (start.right + by.0).max(start.left + min.0),
            _ => {}
        }
        match my {
            -1 => to.top = (start.top + by.1).min(start.bottom - min.1),
            1 => to.bottom = (start.bottom + by.1).max(start.top + min.1),
            _ => {}
        }
        // Both ways at once, then what is left of each: the corner slides along a limit instead of stopping at it.
        let both = self.room.reach(&start, &to);
        let across = Area {
            left: to.left,
            right: to.right,
            ..both
        };
        let across = self.room.reach(&both, &across);
        let down = Area {
            top: to.top,
            bottom: to.bottom,
            ..across
        };
        self.room.reach(&across, &down)
    }

    fn resized_in_shape(
        &self,
        start: Area,
        handle: Handle,
        by: (f64, f64),
        min: (f64, f64),
        aspect: f64,
    ) -> Area {
        let (mx, my) = handle.moves();
        // The rectangle of this width with the opposite corner, or the middle of the opposite edge, where it was.
        let sized = |width: f64| {
            let height = width / aspect;
            let (cx, cy) = start.centre();
            let (left, right) = match mx {
                -1 => (start.right - width, start.right),
                1 => (start.left, start.left + width),
                _ => (cx - width / 2.0, cx + width / 2.0),
            };
            let (top, bottom) = match my {
                -1 => (start.bottom - height, start.bottom),
                1 => (start.top, start.top + height),
                _ => (cy - height / 2.0, cy + height / 2.0),
            };
            Area {
                left,
                top,
                right,
                bottom,
            }
        };
        // The start in the exact shape, not larger than it is.
        let from = start.width().min(start.height() * aspect);
        let across = start.width() + by.0 * f64::from(mx);
        let down = (start.height() + by.1 * f64::from(my)) * aspect;
        let wanted = match (mx, my) {
            (0, _) => down,
            (_, 0) => across,
            _ => across.max(down),
        };
        let least = min.0.max(min.1 * aspect).min(from);
        self.room.reach(&sized(from), &sized(wanted.max(least)))
    }
}
