//! Drawing of the confirmation dialog: text, buttons and the check box.

use super::BUTTON_PUSHED;
use super::layout::BACKGROUND;
use super::layout::CHECK_GAP;
use super::layout::CHECK_PAD;
use super::layout::CHECK_SIZE;
use super::layout::Layout;
use super::layout::PRIMARY;
use lanterna_kit::controls::{draw_control_frame, draw_primary_button, interaction_highlight};
use lanterna_kit::gfx::Canvas;
use lanterna_kit::theme::{self};
use lanterna_kit::util::Rect;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::Win32::UI::Controls::BST_CHECKED;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How a button is drawn.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Look {
    hot: bool,
    pressed: bool,
    focused: bool,
}

impl Look {
    pub(crate) fn read(control: HWND, hover: HWND, focus: HWND, keyboard_focus: bool) -> Self {
        // SAFETY: plain query of a live child window.
        let state = unsafe { SendMessageW(control, BM_GETSTATE, None, None) }.0 as u32;
        Self {
            hot: hover == control,
            pressed: state & BUTTON_PUSHED != 0,
            focused: keyboard_focus && focus == control,
        }
    }
}

pub(crate) fn draw(
    c: &Canvas,
    d: &Layout,
    text: &str,
    format: &IDWriteTextFormat,
    labels: &[String; 2],
    looks: [Look; 2],
    edit: Option<Rect>,
) -> windows::core::Result<()> {
    let (w, h) = (d.size.0 + 1.0, d.size.1 + 1.0);
    // Leave the native edit's pixels visible, including its caret, selection and IME.
    if let Some(r) = edit {
        for area in [
            Rect::new(0.0, 0.0, w, r.y),
            Rect::new(0.0, r.bottom(), w, h - r.bottom()),
            Rect::new(0.0, r.y, r.x, r.h),
            Rect::new(r.right(), r.y, w - r.right(), r.h),
        ] {
            c.fill_rrect(area, 0.0, BACKGROUND);
        }
    } else {
        c.fill_rrect(Rect::new(0.0, 0.0, w, h), 0.0, BACKGROUND);
    }
    c.text(text, d.text, format, theme::TEXT);
    for (i, (r, look)) in d.buttons.iter().zip(looks).enumerate() {
        if i == PRIMARY {
            draw_primary_button(c, *r, &labels[i], look.hot, look.pressed, look.focused)?;
        } else {
            draw_control_frame(c, *r, false);
            if let Some(bg) = interaction_highlight(look.hot, look.pressed) {
                c.fill_rrect(*r, theme::CONTROL_RADIUS, bg);
            }
            c.text(&labels[i], *r, &c.fonts.button, theme::TEXT);
            if look.focused {
                c.focus(*r, theme::CONTROL_RADIUS);
            }
        }
    }
    Ok(())
}

pub(crate) fn draw_check(c: &Canvas, r: Rect, label: &str, ticked: bool, look: Look) {
    let mark = Rect::new(
        r.x + CHECK_PAD,
        r.y + (r.h - CHECK_SIZE) / 2.0,
        CHECK_SIZE,
        CHECK_SIZE,
    );
    let radius = 4.0;
    c.fill_rrect(
        mark,
        radius,
        if ticked {
            theme::WARM
        } else {
            theme::BUTTON_BG
        },
    );
    c.stroke_rrect(mark, radius, c.hairline(), theme::BUTTON_BORDER);
    if let Some(bg) = interaction_highlight(look.hot, look.pressed) {
        c.fill_rrect(mark, radius, bg);
    }
    if ticked {
        let (x, y) = (mark.x, mark.y);
        c.line((x + 4.5, y + 9.0), (x + 7.5, y + 12.0), 1.8, theme::INK);
        c.line((x + 7.5, y + 12.0), (x + 13.5, y + 6.0), 1.8, theme::INK);
    }
    let x = mark.right() + CHECK_GAP;
    c.text(
        label,
        Rect::new(x, r.y, r.right() - x, r.h),
        &c.fonts.body,
        theme::TEXT,
    );
    if look.focused {
        c.focus(r, radius);
    }
}

pub(crate) struct CheckBox {
    pub(crate) hwnd: HWND,
    pub(crate) label: String,
}

impl CheckBox {
    pub(crate) fn ticked(&self) -> bool {
        // SAFETY: plain query of a live child window.
        (unsafe { SendMessageW(self.hwnd, BM_GETCHECK, None, None) }).0 == BST_CHECKED.0 as isize
    }
}
