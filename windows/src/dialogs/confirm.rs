//! A dark, app-styled replacement for the system message box: a small modal window owned by the
//! caller's window, drawn with the toolkit and run with its own message loop on the calling thread.
//!
//! Like the installer window, it keeps real child windows for the controls and the message, so
//! that focus, hit testing and screen readers work natively, while the composition layer paints
//! the visible result above them.

mod dialog;
mod draw;
mod layout;
mod show;

pub use show::*;
pub(crate) use layout::label_keys;

use self::dialog::button_proc;
use self::dialog::with_dialog;
use self::dialog::track_mouse;
use self::layout::place;
use self::layout::pixels;
use self::layout::layout;
use self::layout::key_action;
use self::layout::is_affirmative;
use self::dialog::dispatch;
use self::dialog::close_with;
use self::layout::TEXT_W;
use self::layout::TEXT_SIZE;
use self::layout::PRIMARY;
use self::layout::Layout;
use self::layout::KeyAction;
use self::dialog::Dialog;
use self::dialog::DIALOG;
use self::draw::CheckBox;
use self::layout::CHECK;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use lanterna_kit::gfx::{Align, Fonts, Gfx, Panel};
use lanterna_kit::strings::{self};
use lanterna_kit::window::{dpi_of, load_icon, style_frame};
use windows::Win32::Foundation::{E_FAIL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, BeginPaint, EndPaint, GetMonitorInfoW, GetStockObject, HBRUSH, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, GetKeyState, IsWindowEnabled, SetActiveWindow, VK_SHIFT};
use windows::Win32::UI::Shell::SetWindowSubclass;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, PCWSTR, w};

use crate::dialogs::Buttons;
use crate::platform::util::wide;

const CLASS: PCWSTR = w!("LanternaConfirmWindow");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0);
/// Sent by the button subclass to repaint after a mouse or focus change.
const CONTROL_EVENT: u32 = WM_APP + 1;
/// Checks that the owner still exists, in milliseconds.
const OWNER_CHECK: u32 = 250;
const TIMER: usize = 1;
/// `WM_MOUSELEAVE`, which lives in the common controls headers.
const MOUSE_LEAVE: u32 = 0x02A3;
/// `BST_PUSHED` of `BM_GETSTATE`.
const BUTTON_PUSHED: u32 = 0x0004;
/// `SS_NOPREFIX`: an ampersand in the message is not a mnemonic.
const SS_NOPREFIX: u32 = 0x0080;
/// `SS_NOTIFY`: the message tells the dialog when it is clicked, which opens the link it contains.
const SS_NOTIFY: u32 = 0x0100;
























unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            // SAFETY: validates the update region; the drawing goes through composition.
            unsafe {
                BeginPaint(hwnd, &mut paint);
                let _ = EndPaint(hwnd, &paint);
            }
            dispatch(Dialog::paint);
        }
        WM_SIZE if wp.0 != SIZE_MINIMIZED as usize => dispatch(Dialog::paint),
        WM_DPICHANGED => {
            // The suggested frame keeps the client area in dip on the new monitor.
            // SAFETY: for this message `lp` points to the suggested rectangle.
            let rect = unsafe { *(lp.0 as *const RECT) };
            let dpi = (wp.0 & 0xffff) as u32;
            dispatch(|d| {
                d.dpi = dpi;
                d.place_children()
            });
            // SAFETY: plain call; the message it sends is handled after the borrow ended.
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )
            };
            dispatch(Dialog::paint);
        }
        WM_ACTIVATE => {
            // SAFETY: default handling first; Windows would then give the focus to the frame.
            let value = unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            if (wp.0 & 0xffff) as u32 != WA_INACTIVE {
                dispatch(|d| {
                    d.focus_control(d.focus);
                    d.paint()
                });
            }
            return value;
        }
        // The frame itself got the focus (a click on it, or Windows restoring it): pass it on.
        WM_SETFOCUS => dispatch(|d| {
            d.focus_control(d.focus);
            d.paint()
        }),
        WM_CLOSE => close_with(hwnd, None),
        WM_DESTROY => {
            // SAFETY: ends the message loop of this thread.
            unsafe { PostQuitMessage(0) }
        }
        // A click on the message opens the link in it (the terms of use of a model).
        WM_COMMAND if lp.0 != 0 && (wp.0 >> 16) as u32 == 0 /* STN_CLICKED */ && with_dialog(|d| HWND(lp.0 as *mut _) == d.message) == Some(true) => {
            if let Some(url) = with_dialog(|d| first_link(&d.text)).flatten() {
                open_link(&url);
            }
        }
        WM_COMMAND if lp.0 != 0 && (wp.0 >> 16) as u32 == BN_CLICKED => {
            let target = HWND(lp.0 as *mut _);
            match with_dialog(|d| d.control_index(target)).flatten() {
                Some(CHECK) => dispatch(Dialog::paint),
                Some(i) => close_with(hwnd, Some(i)),
                None => {}
            }
        }
        WM_TIMER if wp.0 == TIMER => {
            // SAFETY: plain query.
            if let Some((owner, withdrawn)) = with_dialog(|d| (d.owner, d.withdrawn.as_ref().is_some_and(|w| w.load(Ordering::SeqCst))))
                && (withdrawn || !unsafe { IsWindow(Some(owner)) }.as_bool())
            {
                close_with(hwnd, None);
            }
        }
        CONTROL_EVENT => {
            if wp.0 == WM_LBUTTONDOWN as usize {
                with_dialog(|d| d.keyboard_focus = false);
            }
            dispatch(Dialog::paint);
        }
        WM_MOUSEMOVE => {
            track_mouse(hwnd);
            dispatch(Dialog::paint);
        }
        MOUSE_LEAVE => dispatch(Dialog::paint),
        // SAFETY: default handling of a message received by this window procedure.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// The first `https://` address in `text`, up to the next space or line break.
fn first_link(text: &str) -> Option<String> {
    let at = text.find("https://")?;
    let url: String = text[at..].chars().take_while(|c| !c.is_whitespace()).collect();
    Some(url.trim_end_matches(['.', ',', ')']).to_string())
}

fn open_link(url: &str) {
    let url = wide(url);
    // SAFETY: opens an address with the default browser; the string is NUL terminated.
    unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), PCWSTR(url.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Registers the window class once for the process; its icons live as long as it does.
fn register_class(instance: HINSTANCE) -> windows::core::Result<()> {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    let registered = *REGISTERED.get_or_init(|| {
        // SAFETY: loads resources of this module and registers a class whose procedure is in it.
        unsafe {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: CLASS,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hIcon: load_icon(instance, GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON)),
                hIconSm: load_icon(instance, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)),
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                ..Default::default()
            };
            RegisterClassExW(&class) != 0
        }
    });
    if registered { Ok(()) } else { Err(Error::from(E_FAIL)) }
}

/// Work area of a monitor, as left, top, right, bottom.
fn work_area(monitor: HMONITOR) -> Option<[i32; 4]> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: valid structure with its size set.
    unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool().then_some([
        info.rcWork.left,
        info.rcWork.top,
        info.rcWork.right,
        info.rcWork.bottom,
    ])
}

/// Outer size in pixels of a window with the client area of `layout` at `dpi`.
fn frame_size(layout: &Layout, dpi: u32, ex_style: WINDOW_EX_STYLE) -> windows::core::Result<(i32, i32)> {
    let scale = dpi as f32 / 96.0;
    let mut frame = RECT { left: 0, top: 0, right: pixels(layout.size.0, scale), bottom: pixels(layout.size.1, scale) };
    // SAFETY: valid rectangle.
    unsafe { AdjustWindowRectExForDpi(&mut frame, STYLE, false, ex_style, dpi)? };
    Ok((frame.right - frame.left, frame.bottom - frame.top))
}

fn child(parent: HWND, instance: HINSTANCE, class: PCWSTR, text: &str, style: WINDOW_STYLE) -> windows::core::Result<HWND> {
    let text = wide(text);
    // SAFETY: the text is NUL terminated and outlives the call.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR(text.as_ptr()),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(instance),
            None,
        )
    }
}

fn button(parent: HWND, instance: HINSTANCE, label: &str, kind: i32) -> windows::core::Result<HWND> {
    let hwnd = child(parent, instance, w!("BUTTON"), label, WS_TABSTOP | WINDOW_STYLE(kind as u32))?;
    // SAFETY: the subclass procedure lives as long as the process.
    if !unsafe { SetWindowSubclass(hwnd, Some(button_proc), 1, parent.0 as usize) }.as_bool() {
        return Err(Error::from_thread());
    }
    Ok(hwnd)
}

/// Everything the dialog needs once its window exists.
#[allow(clippy::too_many_arguments, reason = "one-shot construction from the pieces `show_dialog` has computed")]
fn build(
    hwnd: HWND,
    owner: HWND,
    instance: HINSTANCE,
    text: &str,
    format: IDWriteTextFormat,
    labels: [String; 2],
    layout: Layout,
    check: Option<&str>,
) -> windows::core::Result<Dialog> {
    let gfx = Gfx::new(hwnd)?;
    let panel = Panel::new(&gfx, &gfx.root)?;
    // The message is a native text window, for screen readers; its pixels are hidden by the drawing.
    let message = child(hwnd, instance, w!("STATIC"), text, WINDOW_STYLE(SS_NOPREFIX | SS_NOTIFY))?;
    let check = check
        .map(|label| button(hwnd, instance, label, BS_AUTOCHECKBOX).map(|hwnd| CheckBox { hwnd, label: label.to_string() }))
        .transpose()?;
    let focus = if check.is_some() { CHECK } else { PRIMARY };
    let mut buttons = [HWND::default(); 2];
    for (i, control) in buttons.iter_mut().enumerate() {
        let kind = if i == PRIMARY { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON };
        *control = button(hwnd, instance, &labels[i], kind)?;
    }
    Ok(Dialog {
        hwnd,
        owner,
        dpi: dpi_of(hwnd),
        gfx,
        panel,
        text: text.to_string(),
        format,
        labels,
        layout,
        message,
        buttons,
        keyboard_focus: check.is_some(),
        check,
        focus,
        chosen: None,
        ticked: false,
        was_foreground: false,
        owner_was_enabled: true,
        withdrawn: None,
    })
}

fn show_dialog(
    owner: HWND, text: &str, buttons: Buttons, check: Option<&str>, withdrawn: Option<Arc<AtomicBool>>,
) -> windows::core::Result<(bool, bool)> {
    // SAFETY: plain query.
    if !unsafe { IsWindow(Some(owner)) }.as_bool() || withdrawn.as_ref().is_some_and(|w| w.load(Ordering::SeqCst)) {
        return Ok((false, false));
    }
    // SAFETY: loads this module's handle.
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None)? }.0);
    register_class(instance)?;
    let labels = label_keys(buttons).map(|key| strings::text(key).to_string());

    // The text decides the height; the density of the owner's monitor decides the pixels.
    let fonts = Fonts::new()?;
    let format = fonts.wrapped(TEXT_SIZE, Align::Left, strings::language())?;
    let text_h = fonts.wrapped_height(text, &format, TEXT_W)?;
    let label_w = [0, 1].map(|i| fonts.measure(&labels[i], &fonts.button));
    let check_w = check.map(|label| fonts.measure(label, &fonts.body));
    drop(fonts);
    let layout = layout(text_h, label_w, check_w);

    // SAFETY: window and monitor queries with valid out parameters.
    let (monitor, dpi, ex_style, anchor) = unsafe {
        let monitor = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
        let (mut dpi, mut dpi_y) = (GetDpiForSystem(), 0);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        // An owned window of a topmost owner (a fullscreen window may be) must stay above it.
        let topmost = GetWindowLongPtrW(owner, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        let mut rect = RECT::default();
        let on_screen = !IsIconic(owner).as_bool() && IsWindowVisible(owner).as_bool() && GetWindowRect(owner, &mut rect).is_ok();
        (
            monitor,
            dpi,
            if topmost { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) },
            on_screen.then_some([rect.left, rect.top, rect.right, rect.bottom]),
        )
    };
    let work = work_area(monitor).unwrap_or([0, 0, i32::MAX, i32::MAX]);
    let (w, h) = frame_size(&layout, dpi, ex_style)?;
    let (x, y) = place(anchor.unwrap_or(work), (w, h), work);

    let title = wide(strings::app_name());
    // SAFETY: the title is NUL terminated and outlives the call. The window is owned by `owner`, so
    // it stays above it, also over a fullscreen window.
    let hwnd = unsafe {
        CreateWindowExW(ex_style, CLASS, PCWSTR(title.as_ptr()), STYLE, x, y, w, h, Some(owner), None, Some(instance), None)?
    };
    style_frame(hwnd);
    let built = build(hwnd, owner, instance, text, format, labels, layout, check);
    let mut dialog = match built {
        Ok(dialog) => dialog,
        Err(e) => {
            destroy_unrun(hwnd);
            return Err(e);
        }
    };
    // The monitor under the window decides the density; fix the frame if it differs from the plan.
    if dialog.dpi != dpi
        && let Ok((w, h)) = frame_size(&dialog.layout, dialog.dpi, ex_style)
    {
        // SAFETY: plain call on the window created above.
        let _ = unsafe { SetWindowPos(hwnd, None, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER) };
    }
    let prepared = dialog.place_children().and_then(|()| dialog.paint());
    if let Err(e) = prepared {
        destroy_unrun(hwnd);
        return Err(e);
    }
    // SAFETY: the owner is disabled while the dialog is open and enabled again before it closes, unless
    // it was disabled already (another modal window, or another dialog) and must stay so.
    let owner_was_enabled = unsafe { IsWindowEnabled(owner) }.as_bool();
    dialog.owner_was_enabled = owner_was_enabled;
    dialog.withdrawn = withdrawn;
    DIALOG.with(|slot| *slot.borrow_mut() = Some(dialog));

    unsafe {
        let _ = EnableWindow(owner, false);
        SetTimer(Some(hwnd), TIMER, OWNER_CHECK, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
        // The foreground lock may refuse this (the caller is a worker thread): then the taskbar
        // button flashes, as for a message box, and WM_ACTIVATE gives the focus to the button as
        // soon as the user activates the dialog.
        if !SetForegroundWindow(hwnd).as_bool() {
            let _ = FlashWindow(hwnd, true);
        }
        let _ = SetActiveWindow(hwnd);
    }
    dispatch(|d| {
        d.focus_control(d.focus);
        d.paint()
    });
    run_loop();

    let state = DIALOG.with(|slot| slot.borrow_mut().take());
    // SAFETY: the owner may be gone; enabling it again is then a no-op.
    unsafe {
        if owner_was_enabled {
            let _ = EnableWindow(owner, true);
        }
        if IsWindow(Some(hwnd)).as_bool() {
            destroy_unrun(hwnd);
        }
    }
    let Some(state) = state else { return Ok((false, false)) };
    // SAFETY: plain calls; the owner gets the foreground back only when the dialog had it.
    if state.was_foreground && unsafe { IsWindow(Some(owner)) }.as_bool() {
        let _ = unsafe { SetForegroundWindow(owner) };
    }
    Ok((is_affirmative(state.chosen), state.ticked))
}

/// Destroys the window outside the message loop. Its WM_DESTROY posts a quit message that no loop
/// would take, and a stale one would end the next loop of this thread (the fallback message box) at
/// once, so it is removed here.
fn destroy_unrun(hwnd: HWND) {
    // SAFETY: destroys a window of this thread, then drops the quit message it posted.
    unsafe {
        let _ = DestroyWindow(hwnd);
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, WM_QUIT, WM_QUIT, PM_REMOVE).as_bool() {}
    }
}

/// Runs the messages of the dialog until its window is gone.
fn run_loop() {
    let mut msg = MSG::default();
    loop {
        // SAFETY: standard message loop of the thread.
        let received = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if received <= 0 {
            break;
        }
        if msg.message == WM_LBUTTONDOWN {
            with_dialog(|d| d.keyboard_focus = false);
        }
        if msg.message == WM_KEYDOWN && handle_key(&msg) {
            continue;
        }
        // SAFETY: the message was just received.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn handle_key(msg: &MSG) -> bool {
    let repeated = msg.lParam.0 & (1 << 30) != 0;
    // SAFETY: plain keyboard and focus queries for this thread.
    let (shift, focus) = unsafe { (GetKeyState(i32::from(VK_SHIFT.0)) < 0, GetFocus()) };
    let Some((hwnd, Some(action))) = with_dialog(|d| {
        let index = d.control_index(focus).unwrap_or(d.focus);
        (d.hwnd, key_action(msg.wParam.0 as u16, index, d.check.is_some(), shift))
    }) else {
        return false;
    };
    match action {
        KeyAction::Focus(i) => {
            dispatch(|d| {
                d.keyboard_focus = true;
                d.focus_control(i);
                d.paint()
            });
        }
        // A held key must not answer for a dialog that appeared under it.
        KeyAction::Press(i) if !repeated => close_with(hwnd, Some(i)),
        KeyAction::Dismiss if !repeated => close_with(hwnd, None),
        KeyAction::Toggle if !repeated => dispatch(|d| {
            if let Some(check) = &d.check {
                let state = if check.ticked() { BST_UNCHECKED } else { BST_CHECKED };
                // SAFETY: sets the state of the dialog's live check box.
                unsafe { SendMessageW(check.hwnd, BM_SETCHECK, Some(WPARAM(state.0 as usize)), None) };
                d.keyboard_focus = true;
            }
            d.paint()
        }),
        _ => {}
    }
    true
}






#[cfg(test)]
mod tests;
