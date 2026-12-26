//! Files dragged over the window while the conversion panel is shown: the pointer says whether
//! letting go would do anything, which `WM_DROPFILES` cannot. The panel registers this target
//! when it opens and revokes it when it closes; the rest of the time drops arrive as messages.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::rc::Rc;

use windows::Win32::Foundation::{HWND, POINT, POINTL};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl,
    OleInitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{CLSID_DragDropHelper, DragQueryFileW, HDROP, IDropTargetHelper};
use windows::core::{Ref, Result, implement};

/// The files of a drop.
pub(crate) fn dropped_paths(drop: HDROP) -> Vec<PathBuf> {
    // SAFETY: the handle is a drop's, and each buffer is as long as the call is told.
    unsafe {
        let count = DragQueryFileW(drop, u32::MAX, None);
        (0..count)
            .filter_map(|index| {
                let len = DragQueryFileW(drop, index, None) as usize;
                let mut buf = vec![0u16; len + 1];
                let n = DragQueryFileW(drop, index, Some(&mut buf)) as usize;
                (n > 0).then(|| PathBuf::from(OsString::from_wide(&buf[..n.min(len)])))
            })
            .collect()
    }
}

/// Whether files let go at a point, in client pixels, would do anything.
type Takes = Box<dyn Fn(&[PathBuf], (i32, i32)) -> bool>;
/// Hands over files that were let go.
type Deliver = Box<dyn Fn(Vec<PathBuf>, (i32, i32))>;

/// Lets `hwnd` answer drags. The thread must have a message loop and a single-threaded apartment.
pub(crate) fn register(hwnd: HWND, takes: Takes, deliver: Deliver) -> Result<()> {
    // SAFETY: called on the thread that owns the window; the target is kept by the registration.
    unsafe {
        OleInitialize(None)?;
        let target: IDropTarget = Target::new(hwnd, takes, deliver).into();
        RegisterDragDrop(hwnd, &target)
    }
}

pub(crate) fn revoke(hwnd: HWND) {
    // SAFETY: a window with no target only makes the call fail.
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}

/// What the target of this thread's window works with. A COM object has to be shareable between
/// threads and none of this is, so it stays beside it: only this thread is ever called.
struct State {
    takes: Takes,
    deliver: Deliver,
    /// Draws the picture of what is dragged, as the shell does for a window with no target.
    helper: Option<IDropTargetHelper>,
    /// What the drag over the window holds.
    paths: RefCell<Vec<PathBuf>>,
    /// The effect last answered, which the drop keeps to.
    effect: Cell<DROPEFFECT>,
}

thread_local! {
    static STATE: RefCell<Option<Rc<State>>> = const { RefCell::new(None) };
}

fn state() -> Option<Rc<State>> {
    STATE.with_borrow(Clone::clone)
}

#[implement(IDropTarget, Agile = false)]
struct Target {
    hwnd: isize,
}

impl Target {
    fn new(hwnd: HWND, takes: Takes, deliver: Deliver) -> Target {
        // SAFETY: a plain in-process object; without it only the picture is missing.
        let helper =
            unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
        let state = State {
            takes,
            deliver,
            helper,
            paths: RefCell::default(),
            effect: Cell::new(DROPEFFECT_NONE),
        };
        STATE.set(Some(Rc::new(state)));
        Target {
            hwnd: hwnd.0 as isize,
        }
    }

    fn window(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    fn client(&self, at: &POINTL) -> (i32, i32) {
        let mut point = POINT { x: at.x, y: at.y };
        // SAFETY: plain call on our own window.
        unsafe {
            let _ = ScreenToClient(self.window(), &mut point);
        }
        (point.x, point.y)
    }

    /// Writes into `effect`, which holds what the source allows, what a drop here would do.
    fn answer(&self, state: &State, at: &POINTL, effect: *mut DROPEFFECT) {
        let paths = state.paths.borrow();
        let takes = !paths.is_empty() && (state.takes)(&paths, self.client(at));
        // SAFETY: the caller's effect, valid for the call.
        if let Some(effect) = unsafe { effect.as_mut() } {
            *effect = match takes {
                true => DROPEFFECT(effect.0 & DROPEFFECT_COPY.0),
                false => DROPEFFECT_NONE,
            };
            state.effect.set(*effect);
        }
    }
}

/// The files `data` holds; none for anything else.
fn files_of(data: &IDataObject) -> Vec<PathBuf> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // SAFETY: the medium asked for is a global handle, released once after it was read.
    unsafe {
        let Ok(mut medium) = data.GetData(&format) else {
            return Vec::new();
        };
        let paths = dropped_paths(HDROP(medium.u.hGlobal.0));
        ReleaseStgMedium(&mut medium);
        paths
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let Some(state) = state() else {
            return Ok(());
        };
        *state.paths.borrow_mut() = data.as_ref().map(files_of).unwrap_or_default();
        self.answer(&state, at, effect);
        if let (Some(helper), Some(data)) = (&state.helper, data.as_ref()) {
            let point = POINT { x: at.x, y: at.y };
            // SAFETY: the picture only; the objects are the caller's.
            unsafe {
                let _ = helper.DragEnter(self.window(), data, &point, state.effect.get());
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let Some(state) = state() else {
            return Ok(());
        };
        self.answer(&state, at, effect);
        if let Some(helper) = &state.helper {
            let point = POINT { x: at.x, y: at.y };
            // SAFETY: the picture only.
            unsafe {
                let _ = helper.DragOver(&point, state.effect.get());
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        let Some(state) = state() else {
            return Ok(());
        };
        state.paths.borrow_mut().clear();
        if let Some(helper) = &state.helper {
            // SAFETY: the picture only.
            unsafe {
                let _ = helper.DragLeave();
            }
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let Some(state) = state() else {
            return Ok(());
        };
        *state.paths.borrow_mut() = data.as_ref().map(files_of).unwrap_or_default();
        self.answer(&state, at, effect);
        if let (Some(helper), Some(data)) = (&state.helper, data.as_ref()) {
            let point = POINT { x: at.x, y: at.y };
            // SAFETY: the picture only.
            unsafe {
                let _ = helper.Drop(data, &point, state.effect.get());
            }
        }
        let paths = std::mem::take(&mut *state.paths.borrow_mut());
        if state.effect.get() != DROPEFFECT_NONE {
            (state.deliver)(paths, self.client(at));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
