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
use crate::theme::{self, Color};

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
    let shape = frame.shape(size, c.scale, look.thick);
    for part in shape.outside {
        c.fill_rrect(part, 0.0, look.outside);
    }
    let focused = edit.panel.focus_visible && edit.panel.focus() == PartId::CropFrame;
    let line = if focused { look.focus } else { look.line };
    if edit.framing || focused {
        for (a, b) in shape.thirds {
            c.line(a, b, 2.0 * c.hairline(), look.edge.faded(0.6));
            c.line(a, b, c.hairline(), look.line.faded(0.75));
        }
    }
    let (r, thick) = (shape.frame, look.thick);
    c.stroke_rrect(r.inflate(thick, thick), 0.0, thick, look.edge);
    c.stroke_rrect(r, 0.0, thick, line);
    for ((width, arms), color) in shape.arms.into_iter().zip([look.edge, line]) {
        for (a, b) in arms {
            c.line(a, b, width, color);
        }
    }
}
