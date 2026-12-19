//! The dialog state, its message dispatch and the button subclass.

use windows::Win32::UI::WindowsAndMessaging::*;
use super::{CONTROL_EVENT, MOUSE_LEAVE};
use super::layout::pixels;
use super::draw::draw_check;
use super::draw::draw;
use super::draw::Look;
use super::layout::Layout;
use super::draw::CheckBox;
use super::layout::CHECK;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use lanterna_kit::gfx::{Gfx, Panel};
use lanterna_kit::util::Rect;
use lanterna_kit::window::client_size;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};

pub(crate) struct Dialog {
    pub(crate) hwnd: HWND,
    pub(crate) owner: HWND,
    pub(crate) dpi: u32,
    pub(crate) gfx: Gfx,
    pub(crate) panel: Panel,
    pub(crate) text: String,
    pub(crate) format: IDWriteTextFormat,
    pub(crate) labels: [String; 2],
    pub(crate) layout: Layout,
    pub(crate) message: HWND,
    pub(crate) buttons: [HWND; 2],
    pub(crate) check: Option<CheckBox>,
    /// The control that has the focus, or had it last.
    pub(crate) focus: usize,
    /// Whether to paint the keyboard focus ring.
    pub(crate) keyboard_focus: bool,
    pub(crate) chosen: Option<usize>,
    /// The state of the check box at close, saved before the native control is destroyed.
    pub(crate) ticked: bool,
    pub(crate) was_foreground: bool,
    /// The owner was enabled before the dialog disabled it: only then is it enabled again.
    pub(crate) owner_was_enabled: bool,
    /// Set by whoever asked when the question is no longer wanted (the run it belongs to was stopped):
    /// the dialog closes without an answer.
    pub(crate) withdrawn: Option<Arc<AtomicBool>>,
}

thread_local! {
    pub(crate) static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

pub(crate) fn with_dialog<T>(f: impl FnOnce(&mut Dialog) -> T) -> Option<T> {
    DIALOG.with(|cell| cell.try_borrow_mut().ok().and_then(|mut slot| slot.as_mut().map(f)))
}

pub(crate) fn dispatch(f: impl FnOnce(&mut Dialog) -> windows::core::Result<()>) {
    if let Some(Err(e)) = with_dialog(f) {
        log::warn!("confirm dialog: {e}");
    }
}

impl Dialog {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    /// Moves the child windows to where the layout puts them at the current density.
    pub(crate) fn place_children(&self) -> windows::core::Result<()> {
        let scale = self.scale();
        let at = |hwnd: HWND, r: Rect| {
            let (x, y) = (pixels(r.x, scale), pixels(r.y, scale));
            // SAFETY: plain call on a child window this dialog owns.
            unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    x,
                    y,
                    pixels(r.right(), scale) - x,
                    pixels(r.bottom(), scale) - y,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            }
        };
        at(self.message, self.layout.text)?;
        if let (Some(check), Some(r)) = (&self.check, self.layout.check) {
            at(check.hwnd, r)?;
        }
        for (hwnd, r) in self.buttons.into_iter().zip(self.layout.buttons) {
            at(hwnd, r)?;
        }
        Ok(())
    }

    pub(crate) fn paint(&mut self) -> windows::core::Result<()> {
        let scale = self.scale();
        let (w, h) = client_size(self.hwnd);
        if w <= 0 || h <= 0 {
            return Ok(());
        }
        // SAFETY: plain queries.
        let (focus, hover) = unsafe {
            let mut point = POINT { x: -32000, y: -32000 };
            let _ = GetCursorPos(&mut point);
            (GetFocus(), WindowFromPoint(point))
        };
        if let Some(i) = self.control_index(focus) {
            self.focus = i;
        }
        let look = |hwnd| Look::read(hwnd, hover, focus, self.keyboard_focus);
        let looks = self.buttons.map(look);
        let check = self.check.as_ref().map(|check| (&check.label, check.ticked(), look(check.hwnd)));
        let size = (w as f32 / scale, h as f32 / scale);
        self.panel.paint(&self.gfx, size, scale, true, |c| {
            draw(c, &self.layout, &self.text, &self.format, &self.labels, looks)?;
            if let (Some(r), Some((label, ticked, look))) = (self.layout.check, check) {
                draw_check(c, r, label, ticked, look);
            }
            Ok(())
        })?;
        self.gfx.commit()
    }

    pub(crate) fn control_index(&self, hwnd: HWND) -> Option<usize> {
        self.buttons.iter().position(|b| *b == hwnd)
            .or_else(|| self.check.as_ref().is_some_and(|check| check.hwnd == hwnd).then_some(CHECK))
    }

    /// Gives the keyboard focus to a child control instead of the frame.
    pub(crate) fn focus_control(&mut self, index: usize) {
        let hwnd = if index == CHECK { self.check.as_ref().map(|check| check.hwnd) } else { self.buttons.get(index).copied() };
        if let Some(hwnd) = hwnd {
            self.focus = index;
            // SAFETY: plain call on a live child window.
            let _ = unsafe { SetFocus(Some(hwnd)) };
        }
    }
}

/// Ends the dialog: the owner is enabled again first, so that it takes the activation back.
pub(crate) fn close_with(hwnd: HWND, chosen: Option<usize>) {
    // SAFETY: plain queries and calls on the dialog's own windows.
    let Some((owner, enable)) = with_dialog(|d| {
        d.chosen = chosen;
        d.ticked = d.check.as_ref().is_some_and(CheckBox::ticked);
        d.was_foreground = unsafe { GetForegroundWindow() } == hwnd;
        (d.owner, d.owner_was_enabled)
    }) else {
        return;
    };
    unsafe {
        if enable {
            let _ = EnableWindow(owner, true);
        }
        let _ = DestroyWindow(hwnd);
    }
}

pub(crate) fn track_mouse(hwnd: HWND) {
    let mut track =
        TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
    // SAFETY: valid structure.
    let _ = unsafe { TrackMouseEvent(&mut track) };
}

/// Subclass of the buttons: tells the dialog when their look may have changed.
pub(crate) unsafe extern "system" fn button_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, parent: usize) -> LRESULT {
    if msg == WM_MOUSEMOVE {
        track_mouse(hwnd);
    } else if msg == WM_NCDESTROY {
        // SAFETY: removes the subclass installed at creation.
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(button_proc), id) };
    }
    // SAFETY: forwards the message that was received.
    let value = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    if matches!(msg, WM_MOUSEMOVE | MOUSE_LEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_CAPTURECHANGED | WM_SETFOCUS | WM_KILLFOCUS)
    {
        // SAFETY: posting to the dialog; a destroyed window only makes the call fail.
        let _ = unsafe { PostMessageW(Some(HWND(parent as *mut _)), CONTROL_EVENT, WPARAM(msg as usize), LPARAM(0)) };
    }
    value
}
