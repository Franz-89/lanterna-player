//! The dialog state, its message dispatch and the button subclass.

use super::draw::CheckBox;
use super::draw::Look;
use super::draw::draw;
use super::draw::draw_check;
use super::layout::CHECK;
use super::layout::Layout;
use super::layout::pixels;
use super::{CONTROL_EVENT, MOUSE_LEAVE};
use lanterna_kit::gfx::{Gfx, Panel};
use lanterna_kit::util::Rect;
use lanterna_kit::window::{client_size, forward_control_event};
use std::cell::RefCell;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The dialogs open on each owner window: (owner, number of dialogs, owner was enabled before the first
/// one). Dialogs on one owner come from different worker threads, so the owner is disabled by the first
/// and enabled again only when the last one closes, and only if it was enabled before.
static OWNERS: Mutex<Vec<(isize, u32, bool)>> = Mutex::new(Vec::new());

/// Registers a dialog on `owner`; `enabled` is the owner's state now. True for the first dialog, which
/// is the one that disables the owner.
pub(crate) fn owner_enter(owner: isize, enabled: bool) -> bool {
    let mut owners = OWNERS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = owners.iter_mut().find(|e| e.0 == owner) {
        entry.1 += 1;
        false
    } else {
        owners.push((owner, 1, enabled));
        true
    }
}

/// Unregisters a dialog of `owner`. True when it was the last one and the owner was enabled before the
/// first: then the owner is enabled again.
pub(crate) fn owner_leave(owner: isize) -> bool {
    let mut owners = OWNERS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(at) = owners.iter().position(|e| e.0 == owner) else {
        return false;
    };
    owners[at].1 -= 1;
    if owners[at].1 == 0 {
        owners.remove(at).2
    } else {
        false
    }
}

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
    pub(crate) edit: Option<HWND>,
    pub(crate) address: Option<String>,
    /// The control that has the focus, or had it last.
    pub(crate) focus: usize,
    /// Whether to paint the keyboard focus ring.
    pub(crate) keyboard_focus: bool,
    pub(crate) chosen: Option<usize>,
    /// The state of the check box at close, saved before the native control is destroyed.
    pub(crate) ticked: bool,
    pub(crate) was_foreground: bool,
    /// The dialog is counted in the owner gate: it must leave it once, when it closes.
    pub(crate) owner_held: bool,
    /// Set by whoever asked when the question is no longer wanted (the run it belongs to was stopped):
    /// the dialog closes without an answer.
    pub(crate) withdrawn: Option<Arc<AtomicBool>>,
}

thread_local! {
    pub(crate) static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

pub(crate) fn with_dialog<T>(f: impl FnOnce(&mut Dialog) -> T) -> Option<T> {
    DIALOG.with(|cell| {
        cell.try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.as_mut().map(f))
    })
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
        if let (Some(edit), Some(r)) = (self.edit, self.layout.check) {
            at(edit, r)?;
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
            let mut point = POINT {
                x: -32000,
                y: -32000,
            };
            let _ = GetCursorPos(&mut point);
            (GetFocus(), WindowFromPoint(point))
        };
        if let Some(i) = self.control_index(focus) {
            self.focus = i;
        }
        let look = |hwnd| Look::read(hwnd, hover, focus, self.keyboard_focus);
        let looks = self.buttons.map(look);
        let check = self
            .check
            .as_ref()
            .map(|check| (&check.label, check.ticked(), look(check.hwnd)));
        let size = (w as f32 / scale, h as f32 / scale);
        self.panel.paint(&self.gfx, size, scale, true, |c| {
            draw(
                c,
                &self.layout,
                &self.text,
                &self.format,
                &self.labels,
                looks,
                self.edit.and(self.layout.check),
            )?;
            if let (Some(r), Some((label, ticked, look))) = (self.layout.check, check) {
                draw_check(c, r, label, ticked, look);
            }
            Ok(())
        })?;
        self.gfx.commit()
    }

    pub(crate) fn control_index(&self, hwnd: HWND) -> Option<usize> {
        self.buttons.iter().position(|b| *b == hwnd).or_else(|| {
            (self.edit == Some(hwnd) || self.check.as_ref().is_some_and(|check| check.hwnd == hwnd))
                .then_some(CHECK)
        })
    }

    /// Gives the keyboard focus to a child control instead of the frame.
    pub(crate) fn focus_control(&mut self, index: usize) {
        let hwnd = if index == CHECK {
            self.edit
                .or_else(|| self.check.as_ref().map(|check| check.hwnd))
        } else {
            self.buttons.get(index).copied()
        };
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
    let Some((owner, held)) = with_dialog(|d| {
        d.chosen = chosen;
        if chosen == Some(super::PRIMARY)
            && let Some(edit) = d.edit
        {
            // SAFETY: the edit HWND belongs to this dialog on the current thread.
            d.address = Some(unsafe {
                let mut buf = vec![0u16; GetWindowTextLengthW(edit) as usize + 1];
                let copied = GetWindowTextW(edit, &mut buf) as usize;
                String::from_utf16_lossy(&buf[..copied])
            });
        }
        d.ticked = d.check.as_ref().is_some_and(CheckBox::ticked);
        d.was_foreground = unsafe { GetForegroundWindow() } == hwnd;
        (d.owner, std::mem::take(&mut d.owner_held))
    }) else {
        return;
    };
    unsafe {
        if held && owner_leave(owner.0 as isize) {
            let _ = EnableWindow(owner, true);
        }
        let _ = DestroyWindow(hwnd);
    }
}

pub(crate) fn track_mouse(hwnd: HWND) {
    let _ = lanterna_kit::window::track_mouse_leave(hwnd);
}

/// Subclass of the buttons: tells the dialog when their look may have changed.
pub(crate) unsafe extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    parent: usize,
) -> LRESULT {
    if msg == WM_MOUSEMOVE {
        track_mouse(hwnd);
    } else if msg == WM_NCDESTROY {
        // SAFETY: removes the subclass installed at creation.
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(button_proc), id) };
    }
    // SAFETY: forwards the message that was received.
    let value = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    forward_control_event(
        parent,
        CONTROL_EVENT,
        msg,
        &[
            WM_MOUSEMOVE,
            MOUSE_LEAVE,
            WM_LBUTTONDOWN,
            WM_LBUTTONUP,
            WM_CAPTURECHANGED,
            WM_SETFOCUS,
            WM_KILLFOCUS,
        ],
    );
    value
}
