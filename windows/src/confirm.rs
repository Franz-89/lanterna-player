//! A dark, app-styled replacement for the system message box: a small modal window owned by the
//! caller's window, drawn with the toolkit and run with its own message loop on the calling thread.
//!
//! Like the installer window, it keeps real child windows for the controls and the message, so
//! that focus, hit testing and screen readers work natively, while the composition layer paints
//! the visible result above them.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use lanterna_kit::controls::{draw_control_frame, draw_honey_face};
use lanterna_kit::gfx::{Align, Canvas, Fonts, Gfx, Panel};
use lanterna_kit::strings::{self, Key};
use lanterna_kit::theme::{self, Color};
use lanterna_kit::util::Rect;
use lanterna_kit::window::{client_size, dpi_of, load_icon, style_frame};
use windows::Win32::Foundation::{E_FAIL, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, BeginPaint, EndPaint, GetMonitorInfoW, GetStockObject, HBRUSH, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, PAINTSTRUCT,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, GetKeyState, IsWindowEnabled, SetActiveWindow, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, PCWSTR, w};

use crate::dialogs::Buttons;
use crate::util::wide;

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

// ---- layout, in dip
/// Width of the message text.
const TEXT_W: f32 = 372.0;
const PAD_X: f32 = 24.0;
const PAD_TOP: f32 = 24.0;
const PAD_BOTTOM: f32 = 20.0;
/// Space between the message and the buttons.
const TEXT_GAP: f32 = 24.0;
const BUTTON_H: f32 = theme::SETTINGS_CONTROL_H;
const BUTTON_GAP: f32 = 8.0;
const BUTTON_MIN_W: f32 = 96.0;
const BUTTON_PAD_X: f32 = 22.0;
const TEXT_SIZE: f32 = theme::FONT_BODY + 1.0;
const CHECK_SIZE: f32 = 18.0;
const CHECK_PAD: f32 = 4.0;
const CHECK_GAP: f32 = 9.0;
/// Background of the installer window, so that the two dialogs of the family match.
const BACKGROUND: Color = Color::rgba(0.032, 0.036, 0.049, 1.0);

/// Index of the primary button (OK or Yes); the secondary one (Cancel or No) is 1.
const PRIMARY: usize = 0;
/// Index following the buttons in the cyclic focus order.
const CHECK: usize = 2;

/// Where everything goes, in dip.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Layout {
    /// Client size.
    size: (f32, f32),
    text: Rect,
    check: Option<Rect>,
    buttons: [Rect; 2],
}

/// Lays out the message, optional check box and two buttons at the bottom right.
fn layout(text_h: f32, label_w: [f32; 2], check_w: Option<f32>) -> Layout {
    let widths = label_w.map(|w| (w + 2.0 * BUTTON_PAD_X).max(BUTTON_MIN_W));
    let text = Rect::new(PAD_X, PAD_TOP, TEXT_W, text_h.max(1.0));
    let check = check_w.map(|w| Rect::new(PAD_X, text.bottom() + TEXT_GAP / 2.0, w + CHECK_SIZE + CHECK_GAP + 2.0 * CHECK_PAD, BUTTON_H));
    let w = TEXT_W.max(widths[0] + widths[1] + BUTTON_GAP).max(check.map_or(0.0, |r| r.w)) + 2.0 * PAD_X;
    let y = text.bottom() + TEXT_GAP + check.map_or(0.0, |r| r.h);
    let second = Rect::new(w - PAD_X - widths[1], y, widths[1], BUTTON_H);
    let first = Rect::new(second.x - BUTTON_GAP - widths[0], y, widths[0], BUTTON_H);
    Layout { size: (w, y + BUTTON_H + PAD_BOTTOM), text, check, buttons: [first, second] }
}

/// What a key does in the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyAction {
    /// Moves the keyboard focus to a control.
    Focus(usize),
    /// Presses a button.
    Press(usize),
    /// Toggles the check box.
    Toggle,
    /// Closes the dialog without an answer.
    Dismiss,
}

/// Maps keys to actions starting from the focused control.
fn key_action(key: u16, focus: usize, has_check: bool, shift: bool) -> Option<KeyAction> {
    let stops = if has_check { 3 } else { 2 };
    match key {
        k if k == VK_LEFT.0 || (k == VK_TAB.0 && shift) => Some(KeyAction::Focus((focus + stops - 1) % stops)),
        k if k == VK_RIGHT.0 || k == VK_TAB.0 => Some(KeyAction::Focus((focus + 1) % stops)),
        k if k == VK_SPACE.0 && focus == CHECK => Some(KeyAction::Toggle),
        k if k == VK_RETURN.0 && focus == CHECK => Some(KeyAction::Press(PRIMARY)),
        k if k == VK_RETURN.0 || k == VK_SPACE.0 => Some(KeyAction::Press(focus)),
        k if k == VK_ESCAPE.0 => Some(KeyAction::Dismiss),
        _ => None,
    }
}

/// The answer of a closed dialog: true only when the primary button was pressed.
fn is_affirmative(chosen: Option<usize>) -> bool {
    chosen == Some(PRIMARY)
}

/// The labels of the buttons, primary first.
pub(crate) fn label_keys(buttons: Buttons) -> [Key; 2] {
    match buttons {
        Buttons::OkCancel => [Key::DialogOk, Key::SetupCancel],
        Buttons::YesNo => [Key::SettingYes, Key::SettingNo],
        Buttons::Download => [Key::SpeechDownloadButton, Key::SetupCancel],
        Buttons::Translate => [Key::TranslateAskYes, Key::TranslateAskNo],
        Buttons::DeleteKeep => [Key::TranslationDeleteModel, Key::TranslationKeepModel],
    }
}

/// Top left of a window of `size` centred on `anchor` and kept inside `work` (both as left, top,
/// right, bottom in pixels).
fn place(anchor: [i32; 4], size: (i32, i32), work: [i32; 4]) -> (i32, i32) {
    let centred = |lo: i32, hi: i32, len: i32| lo + (hi - lo - len) / 2;
    let x = centred(anchor[0], anchor[2], size.0).min(work[2] - size.0).max(work[0]);
    let y = centred(anchor[1], anchor[3], size.1).min(work[3] - size.1).max(work[1]);
    (x, y)
}

/// Device pixels of a length in dip, rounded up so that the drawing always covers the client area.
fn pixels(dip: f32, scale: f32) -> i32 {
    (dip * scale).ceil() as i32
}

/// How a button is drawn.
#[derive(Debug, Clone, Copy, Default)]
struct Look {
    hot: bool,
    pressed: bool,
    focused: bool,
}

impl Look {
    fn read(control: HWND, hover: HWND, focus: HWND, keyboard_focus: bool) -> Self {
        // SAFETY: plain query of a live child window.
        let state = unsafe { SendMessageW(control, BM_GETSTATE, None, None) }.0 as u32;
        Self { hot: hover == control, pressed: state & BUTTON_PUSHED != 0, focused: keyboard_focus && focus == control }
    }
}

fn draw(
    c: &Canvas,
    d: &Layout,
    text: &str,
    format: &IDWriteTextFormat,
    labels: &[String; 2],
    looks: [Look; 2],
) -> windows::core::Result<()> {
    c.fill_rrect(Rect::new(0.0, 0.0, d.size.0 + 1.0, d.size.1 + 1.0), 0.0, BACKGROUND);
    c.text(text, d.text, format, theme::TEXT);
    for (i, (r, look)) in d.buttons.iter().zip(looks).enumerate() {
        if i == PRIMARY {
            draw_honey_face(c, *r, look.hot, look.pressed)?;
            c.text(&labels[i], *r, &c.fonts.button, theme::INK);
            if look.focused {
                c.focus(*r, r.h / 2.0);
            }
        } else {
            draw_control_frame(c, *r, false);
            if look.pressed {
                c.fill_rrect(*r, theme::CONTROL_RADIUS, theme::PRESSED_BG);
            } else if look.hot {
                c.fill_rrect(*r, theme::CONTROL_RADIUS, theme::HOVER_BG);
            }
            c.text(&labels[i], *r, &c.fonts.button, theme::TEXT);
            if look.focused {
                c.focus(*r, theme::CONTROL_RADIUS);
            }
        }
    }
    Ok(())
}

fn draw_check(c: &Canvas, r: Rect, label: &str, ticked: bool, look: Look) {
    let mark = Rect::new(r.x + CHECK_PAD, r.y + (r.h - CHECK_SIZE) / 2.0, CHECK_SIZE, CHECK_SIZE);
    let radius = 4.0;
    c.fill_rrect(mark, radius, if ticked { theme::WARM } else { theme::BUTTON_BG });
    c.stroke_rrect(mark, radius, c.hairline(), theme::BUTTON_BORDER);
    if look.pressed {
        c.fill_rrect(mark, radius, theme::PRESSED_BG);
    } else if look.hot {
        c.fill_rrect(mark, radius, theme::HOVER_BG);
    }
    if ticked {
        let (x, y) = (mark.x, mark.y);
        c.line((x + 4.5, y + 9.0), (x + 7.5, y + 12.0), 1.8, theme::INK);
        c.line((x + 7.5, y + 12.0), (x + 13.5, y + 6.0), 1.8, theme::INK);
    }
    let x = mark.right() + CHECK_GAP;
    c.text(label, Rect::new(x, r.y, r.right() - x, r.h), &c.fonts.body, theme::TEXT);
    if look.focused {
        c.focus(r, radius);
    }
}

struct CheckBox {
    hwnd: HWND,
    label: String,
}

impl CheckBox {
    fn ticked(&self) -> bool {
        // SAFETY: plain query of a live child window.
        (unsafe { SendMessageW(self.hwnd, BM_GETCHECK, None, None) }).0 == BST_CHECKED.0 as isize
    }
}

struct Dialog {
    hwnd: HWND,
    owner: HWND,
    dpi: u32,
    gfx: Gfx,
    panel: Panel,
    text: String,
    format: IDWriteTextFormat,
    labels: [String; 2],
    layout: Layout,
    message: HWND,
    buttons: [HWND; 2],
    check: Option<CheckBox>,
    /// The control that has the focus, or had it last.
    focus: usize,
    /// Whether to paint the keyboard focus ring.
    keyboard_focus: bool,
    chosen: Option<usize>,
    /// The state of the check box at close, saved before the native control is destroyed.
    ticked: bool,
    was_foreground: bool,
    /// The owner was enabled before the dialog disabled it: only then is it enabled again.
    owner_was_enabled: bool,
    /// Set by whoever asked when the question is no longer wanted (the run it belongs to was stopped):
    /// the dialog closes without an answer.
    withdrawn: Option<Arc<AtomicBool>>,
}

thread_local! {
    static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

fn with_dialog<T>(f: impl FnOnce(&mut Dialog) -> T) -> Option<T> {
    DIALOG.with(|cell| cell.try_borrow_mut().ok().and_then(|mut slot| slot.as_mut().map(f)))
}

fn dispatch(f: impl FnOnce(&mut Dialog) -> windows::core::Result<()>) {
    if let Some(Err(e)) = with_dialog(f) {
        log::warn!("confirm dialog: {e}");
    }
}

impl Dialog {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    /// Moves the child windows to where the layout puts them at the current density.
    fn place_children(&self) -> windows::core::Result<()> {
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

    fn paint(&mut self) -> windows::core::Result<()> {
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

    fn control_index(&self, hwnd: HWND) -> Option<usize> {
        self.buttons.iter().position(|b| *b == hwnd)
            .or_else(|| self.check.as_ref().is_some_and(|check| check.hwnd == hwnd).then_some(CHECK))
    }

    /// Gives the keyboard focus to a child control instead of the frame.
    fn focus_control(&mut self, index: usize) {
        let hwnd = if index == CHECK { self.check.as_ref().map(|check| check.hwnd) } else { self.buttons.get(index).copied() };
        if let Some(hwnd) = hwnd {
            self.focus = index;
            // SAFETY: plain call on a live child window.
            let _ = unsafe { SetFocus(Some(hwnd)) };
        }
    }
}

/// Ends the dialog: the owner is enabled again first, so that it takes the activation back.
fn close_with(hwnd: HWND, chosen: Option<usize>) {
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

fn track_mouse(hwnd: HWND) {
    let mut track =
        TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
    // SAFETY: valid structure.
    let _ = unsafe { TrackMouseEvent(&mut track) };
}

/// Subclass of the buttons: tells the dialog when their look may have changed.
unsafe extern "system" fn button_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, parent: usize) -> LRESULT {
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

/// Shows `text` with two buttons over `owner`, and returns true for OK or Yes. Blocks the calling
/// thread, which must not be the one that owns `owner`'s message loop. An `Err` means that the
/// dialog could not be shown at all.
pub fn show(owner: HWND, text: &str, buttons: Buttons) -> windows::core::Result<bool> {
    show_unless(owner, text, buttons, None)
}

/// Like [`show`], for a question that belongs to a run: it is not shown when `withdrawn` is already set,
/// and it closes (as if dismissed) within a quarter of a second after it is set.
pub fn show_unless(owner: HWND, text: &str, buttons: Buttons, withdrawn: Option<Arc<AtomicBool>>) -> windows::core::Result<bool> {
    show_modal(owner, text, buttons, None, withdrawn).map(|(answer, _)| answer)
}

/// Like [`show`], with an initially unticked check box. Returns whether the primary button was
/// chosen and whether the box was ticked when the dialog closed.
/// Like [`show_unless`], `withdrawn` closes it (as if dismissed) when it is set.
pub fn show_with_check(
    owner: HWND, text: &str, buttons: Buttons, check: &str, withdrawn: Option<Arc<AtomicBool>>,
) -> windows::core::Result<(bool, bool)> {
    show_modal(owner, text, buttons, Some(check), withdrawn)
}

fn show_modal(
    owner: HWND, text: &str, buttons: Buttons, check: Option<&str>, withdrawn: Option<Arc<AtomicBool>>,
) -> windows::core::Result<(bool, bool)> {
    // SAFETY: COM is initialised for this thread, and released after every object created here.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = show_dialog(owner, text, buttons, check, withdrawn);
        if com {
            CoUninitialize();
        }
        result
    }
}

/// Shows the dialogs without the conditions that normally lead to them, over a window of its own:
/// `lanterna.exe --debug-ask [--debug-lang <code>]`. The title of that window tells each answer.
#[cfg(debug_assertions)]
pub fn debug_show() {
    use windows::Win32::System::Threading::GetCurrentThreadId;

    // SAFETY: a plain window of the system STATIC class stands for the player's window; the
    // answers come from a worker thread, as they do for the casting code.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let Ok(owner) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("Dialog check"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            200,
            150,
            640,
            400,
            None,
            None,
            Some(module.into()),
            None,
        ) else {
            return;
        };
        let (raw, thread) = (owner.0 as isize, GetCurrentThreadId());
        let worker = std::thread::spawn(move || {
            let owner = HWND(raw as *mut _);
            let long = "A longer message that has to wrap over several lines, with a path that cannot break \
                C:\\Users\\Someone\\Videos\\A-very-long-folder-name-without-any-space\\and-a-file-name.mkv, and then more \
                text to check the height of the window and the placement of the buttons below it.";
            let cases = [
                ("firewall", strings::text(Key::CastFirewallExplain), Buttons::OkCancel),
                ("network", strings::text(Key::CastPublicNetwork), Buttons::YesNo),
                ("download", strings::text(Key::SpeechConfirmDownload), Buttons::Download),
                ("long", long, Buttons::OkCancel),
            ];
            for (name, text, buttons) in cases {
                let answer = show(owner, text, buttons);
                let title = wide(&format!("Dialog check: {name} = {answer:?}"));
                let _ = SetWindowTextW(owner, PCWSTR(title.as_ptr()));
            }
            let source = strings::language_name("en").unwrap_or("English");
            let target = strings::language_name("it").unwrap_or("Italian");
            let text = strings::text_with(Key::TranslateAskText, &[("source", source), ("target", target)]);
            crate::dialogs::ask_with_check(owner, &text, Buttons::Translate, strings::text(Key::TranslateAskNever), None);
            let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0));
        });
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = worker.join();
        let _ = DestroyWindow(owner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_link_of_a_message_is_found_without_its_punctuation() {
        assert_eq!(first_link("Terms: https://ai.google.dev/gemma/terms\n(click)").as_deref(), Some("https://ai.google.dev/gemma/terms"));
        assert_eq!(first_link("See https://a.b/c.").as_deref(), Some("https://a.b/c"));
        assert_eq!(first_link("no link, http://plain"), None);
    }

    #[test]
    fn the_buttons_sit_on_the_bottom_right() {
        let l = layout(60.0, [20.0, 40.0], None);
        let [first, second] = l.buttons;
        assert_eq!(l.size.0, TEXT_W + 2.0 * PAD_X, "narrow labels keep the text column width");
        assert_eq!(second.right(), l.size.0 - PAD_X);
        assert_eq!(first.right() + BUTTON_GAP, second.x);
        assert_eq!(first.y, second.y);
        assert_eq!(l.text.bottom() + TEXT_GAP, first.y);
        assert_eq!(l.size.1, first.bottom() + PAD_BOTTOM);
        assert!(first.w >= BUTTON_MIN_W && second.w >= BUTTON_MIN_W);
    }

    #[test]
    fn a_check_box_fits_between_the_message_and_the_buttons() {
        let plain = layout(60.0, [20.0, 40.0], None);
        let checked = layout(60.0, [20.0, 40.0], Some(120.0));
        let check = checked.check.unwrap();
        assert_eq!(plain.check, None);
        assert_eq!(plain.text, checked.text);
        assert_eq!(plain.size.0, checked.size.0);
        assert!(check.y > checked.text.bottom());
        assert!(check.bottom() <= checked.buttons[0].y);
        assert_eq!(checked.size.1 - plain.size.1, check.h);
    }

    #[test]
    fn a_taller_message_makes_a_taller_window() {
        let short = layout(20.0, [30.0, 30.0], None);
        let tall = layout(120.0, [30.0, 30.0], None);
        assert_eq!(tall.size.1 - short.size.1, 100.0);
        assert_eq!(tall.size.0, short.size.0);
    }

    #[test]
    fn long_labels_widen_the_window_without_overlap() {
        let l = layout(40.0, [220.0, 220.0], None);
        let [first, second] = l.buttons;
        assert!(l.size.0 > TEXT_W + 2.0 * PAD_X);
        assert!(first.x >= PAD_X && first.right() < second.x);
        assert_eq!(second.right(), l.size.0 - PAD_X);
    }

    #[test]
    fn keys_move_the_focus_press_and_dismiss() {
        let action = |key, focus| key_action(key, focus, false, false);
        assert_eq!(action(VK_TAB.0, 0), Some(KeyAction::Focus(1)));
        assert_eq!(action(VK_TAB.0, 1), Some(KeyAction::Focus(0)));
        assert_eq!(action(VK_LEFT.0, 1), Some(KeyAction::Focus(0)));
        assert_eq!(action(VK_RIGHT.0, 0), Some(KeyAction::Focus(1)));
        assert_eq!(action(VK_RETURN.0, 1), Some(KeyAction::Press(1)));
        assert_eq!(action(VK_SPACE.0, 0), Some(KeyAction::Press(0)));
        assert_eq!(action(VK_ESCAPE.0, 0), Some(KeyAction::Dismiss));
        assert_eq!(action(u16::from(b'A'), 0), None);
    }

    #[test]
    fn the_check_box_is_in_the_tab_order_and_space_toggles_it() {
        let action = |key, focus| key_action(key, focus, true, false);
        assert_eq!(action(VK_TAB.0, CHECK), Some(KeyAction::Focus(PRIMARY)));
        assert_eq!(action(VK_TAB.0, PRIMARY), Some(KeyAction::Focus(1)));
        assert_eq!(action(VK_TAB.0, 1), Some(KeyAction::Focus(CHECK)));
        assert_eq!(key_action(VK_TAB.0, PRIMARY, true, true), Some(KeyAction::Focus(CHECK)));
        assert_eq!(action(VK_SPACE.0, CHECK), Some(KeyAction::Toggle));
        assert_eq!(action(VK_RETURN.0, CHECK), Some(KeyAction::Press(PRIMARY)));
        assert_eq!(action(VK_ESCAPE.0, CHECK), Some(KeyAction::Dismiss));
    }

    #[test]
    fn only_the_primary_button_answers_yes() {
        assert!(is_affirmative(Some(PRIMARY)));
        assert!(!is_affirmative(Some(1)));
        assert!(!is_affirmative(None), "closing the window is a no");
    }

    #[test]
    fn the_labels_follow_the_kind_of_question() {
        assert!(matches!(label_keys(Buttons::OkCancel), [Key::DialogOk, Key::SetupCancel]));
        assert!(matches!(label_keys(Buttons::YesNo), [Key::SettingYes, Key::SettingNo]));
        assert!(matches!(label_keys(Buttons::Download), [Key::SpeechDownloadButton, Key::SetupCancel]));
        assert!(matches!(label_keys(Buttons::Translate), [Key::TranslateAskYes, Key::TranslateAskNo]));
        assert!(matches!(label_keys(Buttons::DeleteKeep), [Key::TranslationDeleteModel, Key::TranslationKeepModel]));
    }

    #[test]
    fn a_two_button_dialog_has_the_delete_button_as_default() {
        let keys = label_keys(Buttons::DeleteKeep);
        assert_eq!(keys[PRIMARY], Key::TranslationDeleteModel);
        assert_eq!(keys[1], Key::TranslationKeepModel);
        assert!(is_affirmative(Some(PRIMARY)), "pressing the primary (delete) button answers yes");
        assert!(!is_affirmative(Some(1)), "pressing keep answers no");
        assert!(!is_affirmative(None), "dismissing the dialog keeps the model");
        assert_eq!(key_action(VK_RETURN.0, PRIMARY, false, false), Some(KeyAction::Press(PRIMARY)));

        let l = layout(72.0, [130.0, 70.0], None);
        let [delete_btn, keep_btn] = l.buttons;
        assert!(delete_btn.x >= PAD_X);
        assert!(delete_btn.right() + BUTTON_GAP <= keep_btn.x + 0.01);
        assert_eq!(keep_btn.right(), l.size.0 - PAD_X);
    }

    #[test]
    fn the_window_is_centred_and_kept_on_the_work_area() {
        let work = [0, 0, 1920, 1040];
        // Centred over the owner.
        assert_eq!(place([100, 100, 900, 700], (400, 200), work), (300, 300));
        // An owner that sticks out of the screen: the dialog stays inside.
        assert_eq!(place([-500, 900, 100, 1300], (400, 200), work), (0, 840));
        assert_eq!(place([1800, -200, 2400, 100], (400, 200), work), (1520, 0));
        // The work area of a second monitor.
        assert_eq!(place([2000, 0, 3000, 800], (400, 200), [1920, 0, 3840, 1040]), (2300, 300));
    }

    #[test]
    fn dip_lengths_cover_the_client_area() {
        assert_eq!(pixels(420.0, 1.0), 420);
        assert_eq!(pixels(420.5, 1.25), 526);
        assert_eq!(pixels(100.0, 1.5), 150);
    }
}
