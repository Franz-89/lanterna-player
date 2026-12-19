//! Win32 host for the setup pages. The composition layer draws above native controls,
//! which supply keyboard focus, hit testing and handles for accessibility providers.

mod accessibility;

use std::cell::RefCell;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use lanterna_kit::anim;
use lanterna_kit::gfx::{Fonts, Gfx, Panel};
use lanterna_kit::strings::{self, Key, text_in};
use lanterna_kit::util::wide;
use lanterna_kit::window::{client_size, dpi_of, load_icon, style_frame};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, BeginPaint, EndPaint, GetMonitorInfoW, GetStockObject, HBRUSH, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromRect, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, InitCommonControlsEx, PBM_SETPOS, PROGRESS_CLASSW,
    WC_BUTTONW, WC_STATICW, WM_MOUSELEAVE,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
    VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Error, PCWSTR, w};

use super::model::{Mode, Operation, Page, Setup};
use super::view::{HEIGHT, Id, Interaction, Item, Kind, Scene, WIDTH};
use crate::win::{Apartment, com_error};
use crate::{CancelHandle, Engine, Progress, is_cancelled, rolled_back};

const CLASS: PCWSTR = w!("LanternaSetupWindow");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0);
const EX_STYLE: WINDOW_EX_STYLE = WS_EX_APPWINDOW;
const WORK_EVENT: u32 = WM_APP + 1;
const CONTROL_EVENT: u32 = WM_APP + 2;
const TIMER: usize = 1;

thread_local! {
    /// How much the layout is shrunk so that it fits the work area of the monitor.
    static FIT: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

enum Event {
    Progress(Progress),
    Complete {
        result: io::Result<Option<String>>,
        unchanged: bool,
        cancelled: bool,
    },
}


struct Job {
    receiver: Receiver<Event>,
    cancel: CancelHandle,

    worker: JoinHandle<()>,
}

impl Job {
    fn start(hwnd: HWND, engine: Engine, mode: Mode, operation: Operation) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let cancel = engine.cancel_handle();
        let worker_cancel = cancel.clone();
        let handle = hwnd.0 as usize;
        let worker = thread::Builder::new()
            .name("lanterna-setup-worker".into())
            .spawn(move || {
                let send = |event| {
                    if sender.send(event).is_ok() {
                        // This is the UI window's handle. Posting never waits for the UI thread.
                        let _ = unsafe {
                            PostMessageW(
                                Some(HWND(handle as *mut _)),
                                WORK_EVENT,
                                WPARAM(0),
                                LPARAM(0),
                            )
                        };
                    }
                };
                let mut progress = |event| send(Event::Progress(event));
                let result = match (mode, operation) {
                    (Mode::Install { data, .. }, Operation::Install(options)) => {
                        log::info!("Installer language: {}.", options.language);
                        engine
                            .install_interactive(data, &options, &mut progress)
                            .map(|manifest| Some(manifest.version))
                    }
                    (Mode::Uninstall, Operation::Uninstall(options)) => engine
                        .uninstall_with_progress(options, &mut progress)
                        .map(|()| None),
                    _ => Err(io::Error::other(
                        "The setup operation did not match the selected page",
                    )),
                };
                // The engine decides, with one atomic state, whether it committed to the swap or
                // accepted the cancellation, and says so in the error.
                let committed = worker_cancel.is_committed();
                let cancelled = result.as_ref().is_err_and(is_cancelled);
                let unchanged = !committed || result.as_ref().is_err_and(rolled_back);
                if cancelled {
                    log::info!("The setup operation was cancelled before the file swap");
                } else if let Err(error) = &result {
                    log::error!("{error}");
                }
                send(Event::Complete {
                    result,
                    unchanged,
                    cancelled,
                });
            })?;
        Ok(Self {
            receiver,
            cancel,
            worker,
        })
    }

    /// True when the engine accepted the cancellation, false when it is too late.
    fn request_cancel(&self) -> bool {
        self.cancel.request()
    }
}

struct Child {
    item: Item,
    hwnd: HWND,
}

struct Ui {
    hwnd: HWND,
    instance: HINSTANCE,
    setup: Setup,
    engine: Option<Engine>,
    sandbox: bool,
    dir: PathBuf,
    log: PathBuf,
    job: Option<Job>,
    gfx: Gfx,
    panel: Panel,
    scene: Scene,
    children: Vec<Child>,
    keyboard_focus: bool,
    /// The child that had the focus when the window was deactivated.
    last_focus: Option<HWND>,
    /// Changes for UI Automation clients, raised when the state is no longer borrowed.
    pending: Vec<accessibility::Change>,
    started: Option<Instant>,
    animate: bool,
    closed: bool,
    fatal: Option<Error>,
}

impl Ui {
    fn build_scene(&mut self, reset_focus: bool) -> windows::core::Result<()> {
        let title = wide(text_in(self.setup.lang, self.setup.mode.title()));
        unsafe { SetWindowTextW(self.hwnd, PCWSTR(title.as_ptr()))? };
        let (size, scale) = client_dips(self.hwnd);
        if size.0 <= 0.0 || size.1 <= 0.0 {
            return Ok(());
        }
        self.scene = Scene::new(&self.setup, &self.gfx.fonts, size, &self.dir, &self.log)?;
        if reset_focus {
            for child in self.children.drain(..) {
                let _ = unsafe { DestroyWindow(child.hwnd) };
            }
        }
        self.sync_children(scale)?;
        if reset_focus {
            self.focus_page();
            self.announce_page();
        }
        self.paint()
    }

    /// Tells screen readers what the new page is, since no control got a name change for it.
    fn announce_page(&mut self) {
        let named = |id| {
            self.children
                .iter()
                .find(|child| child.item.id == id)
                .map(|child| (child.hwnd, child.item.name.clone()))
        };
        if let Some((hwnd, heading)) = named(Id::Heading) {
            let text = match named(Id::Detail) {
                Some((_, detail)) => format!("{heading}. {detail}"),
                None => heading,
            };
            self.pending.push(accessibility::Change::Announce { hwnd, text });
        }
    }

    fn focus_page(&self) {
        let target = if matches!(self.setup.page, Page::Welcome { .. }) {
            Id::Language
        } else {
            Id::Primary
        };
        let target = self
            .children
            .iter()
            .find(|child| child.item.id == target)
            .map_or(self.hwnd, |child| child.hwnd);
        let _ = unsafe { SetFocus(Some(target)) };
    }

    fn sync_children(&mut self, scale: f32) -> windows::core::Result<()> {
        let pending = &mut self.pending;
        self.children.retain(|child| {
            let keep = self.scene.items.iter().any(|item| item.id == child.item.id);
            if !keep {
                let _ = unsafe { DestroyWindow(child.hwnd) };
            }
            keep
        });
        for item in &self.scene.items {
            if let Some(child) = self
                .children
                .iter_mut()
                .find(|child| child.item.id == item.id)
            {
                child.sync(item, scale, pending)?;
            } else {
                self.children
                    .push(Child::create(self.hwnd, self.instance, item, scale)?);
            }
        }
        Ok(())
    }

    fn paint(&mut self) -> windows::core::Result<()> {
        let (size, scale) = client_dips(self.hwnd);
        if size.0 <= 0.0 || size.1 <= 0.0 {
            return Ok(());
        }
        let focus = unsafe { GetFocus() };
        let mut point = POINT::default();
        if unsafe { GetCursorPos(&mut point) }.is_err() {
            point = POINT {
                x: -32000,
                y: -32000,
            };
        }
        let hover = unsafe { WindowFromPoint(point) };
        let mut action = Interaction::default();
        for child in &self.children {
            if child.hwnd == focus && self.keyboard_focus {
                action.focused = Some(child.item.id);
            }
            if matches!(
                child.item.kind,
                Kind::Arrow | Kind::Toggle(_) | Kind::Button
            ) {
                if child.hwnd == hover {
                    action.hot = Some(child.item.id);
                }
                let state = unsafe { SendMessageW(child.hwnd, BM_GETSTATE, None, None) }.0 as u32;
                if state & BST_PUSHED != 0 {
                    action.pressed = Some(child.item.id);
                }
            }
        }
        let pulse = self
            .started
            .filter(|_| self.animate)
            .map(|started| anim::pulse(started.elapsed(), Duration::from_secs(3)));
        self.panel.paint(&self.gfx, size, scale, true, |canvas| {
            self.scene.draw(canvas, &action, pulse)
        })?;
        self.gfx.commit()
    }

    fn set_animation(&mut self) {
        let mut show = BOOL(0);
        // SPI_GETCLIENTAREAANIMATION reads the "Animation effects" accessibility setting.
        self.animate = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut show).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok()
            && show.as_bool();
        unsafe {
            if self.animate && self.started.is_some() {
                SetTimer(Some(self.hwnd), TIMER, 33, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER);
            }
        }
    }

    fn activate(&mut self, id: Id) -> windows::core::Result<()> {
        match id {
            Id::Choice(choice) => self.setup.toggle(choice),
            Id::Previous | Id::Next => {
                self.setup
                    .step_language(if id == Id::Previous { -1 } else { 1 });
                self.gfx.fonts = Fonts::for_language(self.setup.lang)?;
            }
            Id::Cancel => return self.close(),
            Id::Primary => return self.primary(),
            _ => return Ok(()),
        }
        self.build_scene(false)
    }

    fn primary(&mut self) -> windows::core::Result<()> {
        match &self.setup.page {
            Page::Finish {
                launch,
                default_player,
                ..
            } => {
                if let Err(error) =
                    super::shell::finish(&self.dir, *launch, *default_player, self.sandbox)
                {
                    self.setup.page = Page::Error {
                        error,
                        unchanged: false,
                        finish_actions: true,
                    };
                } else {
                    return self.close();
                }
            }
            Page::Error { .. } | Page::Done => return self.close(),
            Page::Welcome { .. }
                if matches!(self.setup.mode, Mode::Install { fixture: true, .. }) =>
            {
                let error = io::Error::other(text_in(self.setup.lang, Key::SetupFixture));
                log::error!("{error}");
                self.setup.page = Page::error(error, true);
            }
            _ => {
                let Some(operation) = self.setup.begin() else {
                    return Ok(());
                };
                let Some(engine) = self.engine.take() else {
                    return Err(Error::from(windows::Win32::Foundation::E_UNEXPECTED));
                };
                match Job::start(self.hwnd, engine, self.setup.mode, operation) {
                    Ok(job) => {
                        self.job = Some(job);
                        self.started = Some(Instant::now());
                        self.set_animation();
                    }
                    Err(error) => self.setup.completed(Err(error), true),
                }
            }
        }
        self.build_scene(true)
    }

    fn close(&mut self) -> windows::core::Result<()> {
        if let Page::Progress(activity) = &mut self.setup.page {
            if self.job.as_ref().is_some_and(Job::request_cancel) {
                activity.cancelling = true;
                self.build_scene(false)?;
            }
            return Ok(());
        }
        self.destroy()
    }

    fn destroy(&mut self) -> windows::core::Result<()> {
        self.closed = true;
        unsafe { DestroyWindow(self.hwnd) }
    }

    fn work_event(&mut self) -> windows::core::Result<()> {
        let Some(job) = &self.job else { return Ok(()) };
        let previous = match self.setup.page {
            Page::Progress(activity) => Some(self.setup.status(activity)),
            _ => None,
        };
        let mut complete = None;
        loop {
            match job.receiver.try_recv() {
                Ok(Event::Progress(event)) => self.setup.progress(event),
                Ok(Event::Complete {
                    result,
                    unchanged,
                    cancelled,
                }) => {
                    complete = Some((result, unchanged, cancelled));
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    let error = io::Error::other("The setup worker stopped unexpectedly");
                    complete = Some((Err(error), false, false));
                    break;
                }
            }
        }
        if let Some((result, unchanged, cancelled)) = complete {
            if let Some(job) = self.job.take() {
                let _ = job.worker.join();
            }
            // Only an explicit cancellation closes silently; any other result is shown.
            if cancelled || self.fatal.is_some() {
                return self.destroy();
            }
            self.started = None;
            self.set_animation();
            self.setup.completed(result, unchanged);
            return self.build_scene(true);
        }
        if let Page::Progress(activity) = self.setup.page {
            if previous != Some(self.setup.status(activity)) {
                return self.build_scene(false);
            }
            self.scene.set_fraction(activity.fraction());
            if let Some(item) = self.scene.items.iter().find(|item| item.id == Id::Progress)
                && let Some(child) = self
                    .children
                    .iter_mut()
                    .find(|child| child.item.id == Id::Progress)
            {
                child.sync(item, client_dips(self.hwnd).1, &mut self.pending)?;
            }
            return self.paint();
        }
        Ok(())
    }

    fn keyboard(&mut self, msg: &MSG) -> windows::core::Result<bool> {
        if msg.message != WM_KEYDOWN {
            return Ok(false);
        }
        let key = msg.wParam.0 as u16;
        let repeated = msg.lParam.0 & (1 << 30) != 0;
        self.keyboard_focus = true;
        match key {
            key if key == VK_TAB.0 => {
                let focus = unsafe { GetFocus() };
                let stops: Vec<_> = self
                    .children
                    .iter()
                    .filter(|child| child.item.tab_stop())
                    .collect();
                let backwards = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0;
                if !stops.is_empty() {
                    let next = stops.iter().position(|child| child.hwnd == focus).map_or(
                        if backwards { stops.len() - 1 } else { 0 },
                        |at| {
                            if backwards {
                                (at + stops.len() - 1) % stops.len()
                            } else {
                                (at + 1) % stops.len()
                            }
                        },
                    );
                    let _ = unsafe { SetFocus(Some(stops[next].hwnd)) };
                    self.paint()?;
                }
            }
            key if key == VK_RETURN.0 => {
                if !repeated {
                    // Enter presses the focused button, and the primary action from anywhere else.
                    let focus = unsafe { GetFocus() };
                    let pressed = self
                        .children
                        .iter()
                        .find(|child| child.hwnd == focus && matches!(child.item.kind, Kind::Button))
                        .map(|child| child.item.id);
                    match pressed {
                        Some(id) => self.activate(id)?,
                        None => self.primary()?,
                    }
                }
            }
            key if key == VK_ESCAPE.0 => {
                if !repeated {
                    self.close()?;
                }
            }
            key if key == VK_LEFT.0 || key == VK_RIGHT.0 => {
                let focus = unsafe { GetFocus() };
                if self.children.iter().any(|child| {
                    child.hwnd == focus
                        && matches!(child.item.id, Id::Language | Id::Previous | Id::Next)
                }) {
                    self.activate(if key == VK_LEFT.0 {
                        Id::Previous
                    } else {
                        Id::Next
                    })?;
                } else {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

impl Child {
    fn create(
        parent: HWND,
        instance: HINSTANCE,
        item: &Item,
        scale: f32,
    ) -> windows::core::Result<Self> {
        let (class, flags) = match item.kind {
            Kind::Text => (WC_STATICW, 0), // SS_LEFT
            Kind::Progress(_) => (PROGRESS_CLASSW, 0),
            Kind::Toggle(_) => (WC_BUTTONW, BS_CHECKBOX),
            Kind::Button | Kind::Arrow | Kind::Value => (WC_BUTTONW, BS_PUSHBUTTON),
        };
        let mut style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(flags as u32);
        if item.tab_stop() {
            style |= WS_TABSTOP;
        }
        let label = wide(&item.name);
        let [x, y, w, h] = pixels(item, scale);
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                PCWSTR(label.as_ptr()),
                style,
                x,
                y,
                w,
                h,
                Some(parent),
                None,
                Some(instance),
                None,
            )?
        };
        if !unsafe { SetWindowSubclass(hwnd, Some(child_proc), 1, parent.0 as usize) }.as_bool() {
            return Err(Error::from_thread());
        }
        let child = Self {
            item: item.clone(),
            hwnd,
        };
        child.update_value(item.kind);
        Ok(child)
    }

    fn sync(
        &mut self,
        item: &Item,
        scale: f32,
        changes: &mut Vec<accessibility::Change>,
    ) -> windows::core::Result<()> {
        let old = &self.item;
        let [x, y, w, h] = pixels(item, scale);
        // Child positions must also be reapplied when only the monitor DPI changes.
        unsafe {
            SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)?;
            if old.name != item.name {
                let name = wide(&item.name);
                SetWindowTextW(self.hwnd, PCWSTR(name.as_ptr()))?;
            }
        }
        self.update_value(item.kind);
        let hwnd = self.hwnd;
        if old.name != item.name {
            if matches!(item.kind, Kind::Value) {
                changes.push(accessibility::Change::Value {
                    hwnd,
                    old: old.name.clone(),
                    new: item.name.clone(),
                });
            }
            // For the language control the name is the label of the setting, in the new language.
            changes.push(accessibility::Change::Name { hwnd });
        }
        if let (Kind::Toggle(before), Kind::Toggle(after)) = (old.kind, item.kind)
            && before != after
        {
            changes.push(accessibility::Change::Toggle { hwnd, on: after });
        }
        self.item = item.clone();
        Ok(())
    }

    fn update_value(&self, kind: Kind) {
        unsafe {
            match kind {
                Kind::Toggle(on) => {
                    SendMessageW(self.hwnd, BM_SETCHECK, Some(WPARAM(usize::from(on))), None)
                }
                Kind::Progress(Some(fraction)) => SendMessageW(
                    self.hwnd,
                    PBM_SETPOS,
                    Some(WPARAM((fraction * 100.0).round() as usize)),
                    None,
                ),
                _ => return,
            };
        }
    }
}

fn pixels(item: &Item, scale: f32) -> [i32; 4] {
    let r = item.rect;
    let px = |dip: f32| (dip * scale).round() as i32;
    [
        px(r.x),
        px(r.y),
        px(r.right()) - px(r.x),
        px(r.bottom()) - px(r.y),
    ]
}

/// The factor that shrinks the whole layout when the page, at the scale of the monitor, would not
/// fit in its work area. `non_client` is the size of the frame around a zero-sized client area.
fn fit_factor(dpi: u32, work: (i32, i32), non_client: (i32, i32)) -> f32 {
    let scale = dpi as f32 / 96.0;
    let wide = (work.0 - non_client.0) as f32 / (WIDTH * scale);
    let high = (work.1 - non_client.1) as f32 / (HEIGHT * scale);
    wide.min(high).clamp(0.25, 1.0)
}

/// The outer size of the frame for the page at `dpi`, and the fit factor that makes it fit `work`.
fn frame_size(dpi: u32, work: (i32, i32)) -> windows::core::Result<((i32, i32), f32)> {
    let mut frame = RECT::default();
    unsafe { AdjustWindowRectExForDpi(&mut frame, STYLE, false, EX_STYLE, dpi)? };
    let non_client = (frame.right - frame.left, frame.bottom - frame.top);
    let fit = fit_factor(dpi, work, non_client);
    let scale = dpi as f32 / 96.0 * fit;
    Ok((
        (
            non_client.0 + (WIDTH * scale).round() as i32,
            non_client.1 + (HEIGHT * scale).round() as i32,
        ),
        fit,
    ))
}

fn work_size(monitor: windows::Win32::Graphics::Gdi::HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info.rcWork)
}

fn client_dips(hwnd: HWND) -> ((f32, f32), f32) {
    let scale = dpi_of(hwnd) as f32 / 96.0 * FIT.get();
    let (w, h) = client_size(hwnd);
    ((w as f32 / scale, h as f32 / scale), scale)
}

fn track_mouse(hwnd: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    let _ = unsafe { TrackMouseEvent(&mut track) };
}

unsafe extern "system" fn child_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    parent: usize,
) -> LRESULT {
    if msg == WM_GETOBJECT
        && let Some(result) = accessibility::answer(hwnd, wp, lp)
    {
        return result;
    }
    if msg == WM_MOUSEMOVE {
        track_mouse(hwnd);
    } else if msg == WM_NCDESTROY {
        accessibility::disconnect(hwnd);
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(child_proc), id) };
    }
    let value = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    if matches!(
        msg,
        WM_MOUSEMOVE
            | WM_MOUSELEAVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_CAPTURECHANGED
            | WM_SETFOCUS
            | WM_KILLFOCUS
            | WM_KEYDOWN
            | WM_KEYUP
    ) {
        let _ = unsafe {
            PostMessageW(
                Some(HWND(parent as *mut _)),
                CONTROL_EVENT,
                WPARAM(msg as usize),
                LPARAM(0),
            )
        };
    }
    value
}

fn with_ui<T>(f: impl FnOnce(&mut Ui) -> T) -> Option<T> {
    UI.with(|cell| {
        cell.try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.as_mut().map(f))
    })
}

fn dispatch(f: impl FnOnce(&mut Ui) -> windows::core::Result<()>) {
    let changes = with_ui(|ui| {
        if !ui.closed
            && let Err(error) = f(ui)
        {
            ui.fatal = Some(error);
            // The worker keeps posting to this window until it ends, so the window stays until the
            // completion arrives (a cancellation is refused once the file swap began).
            match &ui.job {
                Some(job) => {
                    job.request_cancel();
                }
                None => {
                    let _ = ui.destroy();
                }
            }
        }
        std::mem::take(&mut ui.pending)
    });
    for change in changes.unwrap_or_default() {
        accessibility::raise(change);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut paint);
                let _ = EndPaint(hwnd, &paint);
            }
            dispatch(Ui::paint);
        }
        WM_SIZE if wp.0 != SIZE_MINIMIZED as usize => dispatch(|ui| ui.build_scene(false)),
        WM_DPICHANGED => {
            // The suggested frame preserves the client area in DIPs on the new monitor.
            let rect = unsafe { &*(lp.0 as *const RECT) };
            let dpi = (wp.0 & 0xffff) as u32;
            let work = work_size(unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) });
            let (mut x, mut y, mut w, mut h) = (
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
            );
            if let Some(work) = work
                && let Ok(((fw, fh), fit)) =
                    frame_size(dpi, (work.right - work.left, work.bottom - work.top))
            {
                // Keep the page inside the work area of the new monitor, shrunk when it must be.
                FIT.set(fit);
                (w, h) = (fw, fh);
                x = x.clamp(work.left, (work.right - w).max(work.left));
                y = y.clamp(work.top, (work.bottom - h).max(work.top));
            }
            let _ = unsafe {
                SetWindowPos(hwnd, None, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER)
            };
            dispatch(|ui| ui.build_scene(false));
        }
        WM_ACTIVATE => {
            let inactive = (wp.0 & 0xffff) as u32 == WA_INACTIVE;
            // The default handler gives the focus to the frame, so the child comes after it.
            let value = if inactive {
                LRESULT(0)
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            };
            dispatch(|ui| {
                if inactive {
                    let focus = unsafe { GetFocus() };
                    ui.last_focus = ui.children.iter().find(|child| child.hwnd == focus).map(|child| child.hwnd);
                } else {
                    // Windows would give the focus to the frame itself, which has no keyboard actions.
                    match ui.last_focus.take() {
                        Some(hwnd) if ui.children.iter().any(|child| child.hwnd == hwnd) => {
                            let _ = unsafe { SetFocus(Some(hwnd)) };
                        }
                        _ => ui.focus_page(),
                    }
                }
                ui.paint()
            });
            return if inactive {
                unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
            } else {
                value
            };
        }
        WM_CLOSE => dispatch(Ui::close),
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        WM_COMMAND if lp.0 != 0 && (wp.0 >> 16) as u32 == BN_CLICKED => {
            dispatch(|ui| {
                let target = HWND(lp.0 as *mut _);
                let id = ui
                    .children
                    .iter()
                    .find(|child| child.hwnd == target)
                    .map(|child| child.item.id);
                id.map_or(Ok(()), |id| ui.activate(id))
            });
        }
        WM_SETTINGCHANGE => dispatch(|ui| {
            ui.set_animation();
            ui.paint()
        }),
        WM_TIMER if wp.0 == TIMER => dispatch(Ui::paint),
        WORK_EVENT => dispatch(Ui::work_event),
        CONTROL_EVENT => dispatch(|ui| {
            if wp.0 == WM_LBUTTONDOWN as usize {
                ui.keyboard_focus = false;
            }
            ui.paint()
        }),
        WM_MOUSEMOVE => {
            track_mouse(hwnd);
            dispatch(Ui::paint);
        }
        WM_MOUSELEAVE => dispatch(Ui::paint),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// The registered window class and the icons it owns, released together.
struct WindowClass {
    instance: HINSTANCE,
    icons: [HICON; 2],
}

impl WindowClass {
    fn register(instance: HINSTANCE) -> windows::core::Result<Self> {
        let icons = unsafe {
            [
                load_icon(
                    instance,
                    GetSystemMetrics(SM_CXICON),
                    GetSystemMetrics(SM_CYICON),
                ),
                load_icon(
                    instance,
                    GetSystemMetrics(SM_CXSMICON),
                    GetSystemMetrics(SM_CYSMICON),
                ),
            ]
        };
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: CLASS,
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            hIcon: icons[0],
            hIconSm: icons[1],
            hbrBackground: HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0),
            ..Default::default()
        };
        let owner = Self { instance, icons };
        if unsafe { RegisterClassExW(&class) } == 0 {
            // Dropping `owner` releases the icons, which no class owns yet.
            return Err(Error::from_thread());
        }
        Ok(owner)
    }
}

impl Drop for WindowClass {
    fn drop(&mut self) {
        unsafe {
            let _ = UnregisterClassW(CLASS, Some(self.instance));
            for icon in self.icons {
                let _ = DestroyIcon(icon);
            }
        }
    }
}

fn create_window(instance: HINSTANCE, title: &str) -> windows::core::Result<HWND> {
    // The cursor chooses the initial monitor. Both the client size and the frame use its DPI.
    unsafe {
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut dpi = GetDpiForSystem();
        let mut dpi_y = dpi;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let work = work_size(monitor);
        let (full, fit) = frame_size(
            dpi,
            work.map_or((i32::MAX, i32::MAX), |work| {
                (work.right - work.left, work.bottom - work.top)
            }),
        )?;
        FIT.set(fit);
        let (w, h) = full;
        let (x, y) = if let Some(work) = work {
            (
                (work.left + (work.right - work.left - w) / 2).max(work.left),
                (work.top + (work.bottom - work.top - h) / 2).max(work.top),
            )
        } else {
            (CW_USEDEFAULT, CW_USEDEFAULT)
        };
        let title = wide(title);
        CreateWindowExW(
            EX_STYLE,
            CLASS,
            PCWSTR(title.as_ptr()),
            STYLE,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

fn run_window(
    setup: Setup,
    engine: Option<Engine>,
    sandbox: bool,
    log: PathBuf,
) -> windows::core::Result<Option<io::Error>> {
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None)? }.0);
    let controls = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_PROGRESS_CLASS,
    };
    if !unsafe { InitCommonControlsEx(&controls) }.as_bool() {
        return Err(Error::from_thread());
    }
    let _class = WindowClass::register(instance)?;
    let hwnd = create_window(instance, text_in(setup.lang, setup.mode.title()))?;
    style_frame(hwnd);
    strings::set_language(setup.lang);
    let initial = (|| {
        let gfx = Gfx::new(hwnd)?;
        let panel = Panel::new(&gfx, &gfx.root)?;
        let dir = engine
            .as_ref()
            .map(|engine| engine.paths().install_dir.clone())
            .unwrap_or_default();
        let (size, scale) = client_dips(hwnd);
        let scene = Scene::new(&setup, &gfx.fonts, size, &dir, &log)?;
        let mut ui = Ui {
            hwnd,
            instance,
            setup,
            engine,
            sandbox,
            dir,
            log,
            job: None,
            gfx,
            panel,
            scene,
            children: Vec::new(),
            keyboard_focus: false,
            last_focus: None,
            pending: Vec::new(),
            started: None,
            animate: false,
            closed: false,
            fatal: None,
        };
        ui.sync_children(scale)?;
        ui.paint()?;
        UI.with(|slot| *slot.borrow_mut() = Some(ui));
        Ok(())
    })();
    if let Err(error) = initial {
        let _ = unsafe { DestroyWindow(hwnd) };
        return Err(error);
    }
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    dispatch(|ui| {
        ui.focus_page();
        ui.paint()
    });
    let mut msg = MSG::default();
    let mut loop_error = None;
    loop {
        let received = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if received <= 0 {
            if received < 0 {
                loop_error = Some(Error::from_thread());
            }
            break;
        }
        if msg.message == WM_LBUTTONDOWN {
            with_ui(|ui| ui.keyboard_focus = false);
        }
        let mut handled = false;
        dispatch(|ui| {
            handled = ui.keyboard(&msg)?;
            Ok(())
        });
        if !handled {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    let ui = UI
        .with(|cell| cell.borrow_mut().take())
        .expect("the setup window owns its UI state");
    if let Some(job) = ui.job {
        job.request_cancel();
        let _ = job.worker.join();
    }
    if let Some(error) = loop_error.or(ui.fatal) {
        return Err(error);
    }
    Ok(match ui.setup.page {
        Page::Error { error, .. } => Some(error),
        _ => None,
    })
}

pub(super) fn run(
    setup: Setup,
    engine: Option<Engine>,
    sandbox: bool,
    log: PathBuf,
) -> io::Result<()> {
    let lang = setup.lang;
    let mode = setup.mode;
    let result = Apartment::enter()
        .and_then(|_apartment| run_window(setup, engine, sandbox, log).map_err(com_error));
    match result {
        Ok(None) => Ok(()),
        Ok(Some(error)) => Err(error),
        Err(error) => {
            let title = wide(text_in(lang, mode.title()));
            let message = wide(&format!("{}\n\n{error}", text_in(lang, mode.error_title())));
            // Display initialization errors even if DirectComposition cannot start.
            unsafe {
                MessageBoxW(
                    None,
                    PCWSTR(message.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    MB_OK | MB_ICONERROR,
                );
            }
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_is_shrunk_to_fit_a_small_work_area() {
        // 1080p at 250 %: the work area is about 1920 x 1040 pixels, the frame needs 25 % more than that.
        let fit = fit_factor(240, (1920, 1040), (16, 39));
        assert!(fit < 1.0 && fit > 0.5, "{fit}");
        let scale = 2.5 * fit;
        assert!((HEIGHT * scale).round() as i32 + 39 <= 1040);
        assert!((WIDTH * scale).round() as i32 + 16 <= 1920);
        // Enough room: nothing changes.
        assert_eq!(fit_factor(96, (1920, 1040), (16, 39)), 1.0);
        assert_eq!(fit_factor(144, (2560, 1400), (16, 39)), 1.0);
    }
}
