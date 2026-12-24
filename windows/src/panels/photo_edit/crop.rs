//! The crop frame over the picture: what is cut away in the dark, the frame with its handles, and the lines at the
//! thirds while it is dragged. In high contrast it has the colours of the system.

use lanterna_core::panels::photo_edit::{CropFrame, PartId};
use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;
use windows::Win32::Graphics::Gdi::{
    COLOR_HIGHLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};

use super::EditUi;
use crate::draw::Ui;
use crate::draw::gfx::{Canvas, Gfx, Panel, Result};
use crate::platform::util::Rect;
use crate::theme::{self, Color};

/// Length of the arms of a handle, in dip.
const ARM: f32 = 18.0;

/// The colours and the thickness of the frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Look {
    outside: Color,
    line: Color,
    edge: Color,
    focus: Color,
    /// Thickness of the frame in dip.
    thick: f32,
}

impl Look {
    pub(super) const PLAIN: Look = Look {
        outside: Color::black(0.58),
        line: Color::white(0.96),
        edge: Color::black(0.55),
        focus: theme::FOCUS_RING,
        thick: 1.5,
    };

    /// The one that fits the contrast the user chose in Windows.
    fn now() -> Look {
        if !high_contrast() {
            return Self::PLAIN;
        }
        Look {
            outside: system(COLOR_WINDOW).with_alpha(0.8),
            line: system(COLOR_WINDOWTEXT),
            edge: system(COLOR_WINDOW),
            focus: system(COLOR_HIGHLIGHT),
            thick: 3.0,
        }
    }
}

fn high_contrast() -> bool {
    let mut state = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure is live, writable and as large as it says.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            state.cbSize,
            Some((&raw mut state).cast()),
            Default::default(),
        )
    };
    read.is_ok() && state.dwFlags.contains(HCF_HIGHCONTRASTON)
}

fn system(index: SYS_COLOR_INDEX) -> Color {
    // SAFETY: plain query of a system colour.
    let bgr = unsafe { GetSysColor(index) };
    let part = |shift: u32| ((bgr >> shift) & 0xFF) as f32 / 255.0;
    Color::rgba(part(0), part(8), part(16), 1.0)
}

/// The visual of the frame. It exists only while the frame shows.
pub(crate) struct CropLayer(Panel);

impl CropLayer {
    /// Puts the frame of `ui` in `slot`, below `above`, or takes it away.
    pub(crate) fn sync(
        slot: &mut Option<CropLayer>,
        gfx: &Gfx,
        above: &IDCompositionVisual,
        ui: &Ui,
    ) -> Result<()> {
        let edit = ui.edit_ref().filter(|e| !e.closed);
        if let Some(edit) = edit
            && !edit.crop_dirty.replace(false)
        {
            return match slot {
                Some(layer) => layer.0.set_opacity(ui.settings_t()),
                None => Ok(()),
            };
        }
        let Some((edit, frame)) = edit.and_then(|e| Some((e, e.panel.crop_frame()?))) else {
            if let Some(old) = slot.take() {
                // SAFETY: this visual belongs to the root.
                unsafe { gfx.root.RemoveVisual(&old.0.visual)? };
            }
            return Ok(());
        };
        let layer = match slot {
            Some(layer) => layer,
            None => {
                let panel = Panel::new(gfx, &gfx.root)?;
                // SAFETY: both visuals share the root.
                unsafe {
                    gfx.root.RemoveVisual(&panel.visual)?;
                    gfx.root.AddVisual(&panel.visual, false, above)?;
                }
                slot.insert(CropLayer(panel))
            }
        };
        let (w, h) = ui.picture_px();
        let size = (w as f32 / ui.scale, h as f32 / ui.scale);
        layer.0.set_opacity(ui.settings_t())?;
        layer.0.paint(gfx, size, ui.scale, true, |c| {
            draw_frame(c, size, &frame, edit, Look::now());
            Ok(())
        })
    }
}

fn draw_frame(c: &Canvas, size: (f32, f32), frame: &CropFrame, edit: &EditUi, look: Look) {
    // Whole pixels, so that nothing of the frame is blurred.
    let dip = |v: f64| v.round() as f32 / c.scale;
    let [x, y, w, h] = frame.rect();
    let (left, top, right, bottom) = (dip(x), dip(y), dip(x + w), dip(y + h));
    let r = Rect::new(left, top, right - left, bottom - top);
    for part in outside(size, r) {
        c.fill_rrect(part, 0.0, look.outside);
    }
    let focused = edit.panel.focus_visible && edit.panel.focus() == PartId::CropFrame;
    let line = if focused { look.focus } else { look.line };
    if edit.framing || focused {
        for [x1, y1, x2, y2] in frame.thirds() {
            let (a, b) = ((dip(x1), dip(y1)), (dip(x2), dip(y2)));
            c.line(a, b, 2.0 * c.hairline(), look.edge.faded(0.6));
            c.line(a, b, c.hairline(), look.line.faded(0.75));
        }
    }
    let thick = look.thick;
    let r = whole_at_the_border(r, size, thick);
    c.stroke_rrect(r.inflate(thick, thick), 0.0, thick, look.edge);
    c.stroke_rrect(r, 0.0, thick, line);
    for (width, color) in [(thick * 2.0 + 2.5, look.edge), (thick * 2.0, line)] {
        for (a, b) in handle_arms(r, width) {
            c.line(a, b, width, color);
        }
    }
}

/// The frame around the whole picture lies on the border of the window: it is drawn far enough inside for its
/// handles to show whole.
pub(super) fn whole_at_the_border(r: Rect, size: (f32, f32), by: f32) -> Rect {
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
pub(super) fn outside(size: (f32, f32), r: Rect) -> [Rect; 4] {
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

/// The strokes of the handles, `width` thick: two at each corner, one in the middle of each edge.
fn handle_arms(r: Rect, width: f32) -> Vec<((f32, f32), (f32, f32))> {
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
