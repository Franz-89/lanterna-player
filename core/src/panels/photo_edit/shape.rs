//! What is painted of the crop frame: the same lines in every app, which gives them their colours.

use super::CropFrame;
use crate::controls::Rect;

/// Length of the arms of a handle, in dip.
const ARM: f32 = 18.0;
/// How much wider than the arms the edge under them is, in dip.
const ARM_EDGE: f32 = 2.5;

/// A line from a point to another, in dip.
pub type Line = ((f32, f32), (f32, f32));

/// The crop frame as shapes on the surface of the picture, in dip. The app paints them in this order.
#[derive(Debug, Clone, PartialEq)]
pub struct CropShape {
    /// What is cut away: above, below, left, right. It goes dark.
    pub outside: [Rect; 4],
    /// The lines at the thirds, for while the frame is dragged or has the keyboard.
    pub thirds: [Line; 4],
    /// The frame. The line of its edge lies around it, as thick as its own.
    pub frame: Rect,
    /// The handles: the width of their lines and the lines, first the ones of the edge, then the ones on top.
    pub arms: [(f32, Vec<Line>); 2],
}

impl CropFrame {
    /// The shapes of the frame on a surface of `size` dip, on a screen of `scale`, with lines `thick` dip thick.
    pub fn shape(&self, size: (f32, f32), scale: f32, thick: f32) -> CropShape {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        // Whole pixels, so that nothing of the frame is blurred.
        let dip = |v: f64| v.round() as f32 / scale;
        let [x, y, w, h] = self.rect();
        let (left, top, right, bottom) = (dip(x), dip(y), dip(x + w), dip(y + h));
        let inner = Rect::new(left, top, right - left, bottom - top);
        let frame = whole_at_the_border(inner, size, thick);
        let arms = |width: f32| (width, handle_arms(frame, width));
        CropShape {
            outside: outside(size, inner),
            thirds: self
                .thirds()
                .map(|[x1, y1, x2, y2]| ((dip(x1), dip(y1)), (dip(x2), dip(y2)))),
            frame,
            arms: [arms(thick * 2.0 + ARM_EDGE), arms(thick * 2.0)],
        }
    }
}

/// The frame around the whole picture lies on the border of the surface: it is drawn far enough inside for its handles
/// to show whole.
fn whole_at_the_border(r: Rect, size: (f32, f32), by: f32) -> Rect {
    let inside = |at: f32, end: f32| {
        if at.abs() < by {
            by
        } else if (end - at).abs() < by {
            end - by
        } else {
            at
        }
    };
    let (x, right) = (inside(r.x, size.0), inside(r.right(), size.0));
    let (y, bottom) = (inside(r.y, size.1), inside(r.bottom(), size.1));
    Rect::new(x, y, right - x, bottom - y)
}

/// What of a surface of `size` is outside `r`: above, below, left, right.
fn outside(size: (f32, f32), r: Rect) -> [Rect; 4] {
    let (w, h) = size;
    let (x1, y1) = (r.x.clamp(0.0, w), r.y.clamp(0.0, h));
    let (x2, y2) = (r.right().clamp(x1, w), r.bottom().clamp(y1, h));
    [
        Rect::new(0.0, 0.0, w, y1),
        Rect::new(0.0, y2, w, h - y2),
        Rect::new(0.0, y1, x1, y2 - y1),
        Rect::new(x2, y1, w - x2, y2 - y1),
    ]
}

/// The lines of the handles, `width` thick: two at each corner, one in the middle of each edge.
fn handle_arms(r: Rect, width: f32) -> Vec<Line> {
    let arm = ARM.min(r.w / 3.0).min(r.h / 3.0);
    // Reaches the outer side of the other arm, so that the corner is full.
    let over = width / 2.0;
    let (cx, cy) = r.center();
    let mut arms = Vec::with_capacity(12);
    for (x, dx) in [(r.x, 1.0), (r.right(), -1.0)] {
        for (y, dy) in [(r.y, 1.0), (r.bottom(), -1.0)] {
            arms.push(((x - dx * over, y), (x + dx * arm, y)));
            arms.push(((x, y - dy * over), (x, y + dy * arm)));
        }
        arms.push(((x, cy - arm / 2.0), (x, cy + arm / 2.0)));
    }
    for y in [r.y, r.bottom()] {
        arms.push(((cx - arm / 2.0, y), (cx + arm / 2.0, y)));
    }
    arms
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::edit::Adjustments;

    const SIZE: (f32, f32) = (400.0, 300.0);

    /// The frame of the whole picture, which lies at `picture` in pixels.
    fn shape(picture: [f64; 4], scale: f32) -> CropShape {
        let frame = CropFrame::new(
            picture,
            (4000, 3000),
            &Adjustments::default(),
            None,
            scale.into(),
        );
        frame.expect("a frame").shape(SIZE, scale, 1.5)
    }

    #[test]
    fn the_shapes_are_in_dip_on_whole_pixels() {
        let shape = shape([100.4, 80.4, 400.0, 300.0], 2.0);
        assert_eq!(shape.frame, Rect::new(50.0, 40.0, 200.0, 150.0));
        let ((x, top), (_, bottom)) = shape.thirds[0];
        assert_eq!((x * 2.0).fract(), 0.0);
        assert_eq!((top, bottom), (40.0, 190.0));
    }

    #[test]
    fn what_is_outside_covers_the_rest_without_overlap() {
        let shape = shape([50.0, 40.0, 200.0, 150.0], 1.0);
        let area: f32 = shape.outside.iter().map(|r| r.w * r.h).sum();
        assert_eq!(area, 400.0 * 300.0 - 200.0 * 150.0);
        // A zoomed picture is larger than the surface: nothing is outside.
        let zoomed = outside(SIZE, Rect::new(-50.0, -50.0, 900.0, 900.0));
        assert!(zoomed.iter().all(|r| r.w * r.h == 0.0));
    }

    #[test]
    fn a_frame_on_the_border_is_drawn_inside_it() {
        let shape = shape([0.0, 0.0, 400.0, 300.0], 1.0);
        assert_eq!(shape.frame, Rect::new(1.5, 1.5, 397.0, 297.0));
        // The dark part still ends where the picture does.
        assert!(shape.outside.iter().all(|r| r.w * r.h == 0.0));
        let away = Rect::new(20.0, 30.0, 100.0, 100.0);
        assert_eq!(whole_at_the_border(away, SIZE, 1.5), away);
    }

    #[test]
    fn the_handles_are_four_corners_of_two_arms_and_four_marks() {
        let shape = shape([50.0, 40.0, 200.0, 150.0], 1.0);
        let [(edge, under), (line, over)] = &shape.arms;
        assert_eq!((*edge, *line), (5.5, 3.0));
        assert_eq!((under.len(), over.len()), (12, 12));
        assert_eq!(over[0], ((48.5, 40.0), (68.0, 40.0)), "the corner is full");
        // In a small frame the arms do not meet.
        let small = handle_arms(Rect::new(0.0, 0.0, 30.0, 30.0), 3.0);
        assert_eq!(small[0].1, (10.0, 0.0));
    }
}
