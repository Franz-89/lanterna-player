//! Registering the window class, creating the window and running its message loop.

use super::super::model::{Page, Setup};
use super::super::view::Scene;
use super::CLASS;
use super::EX_STYLE;
use super::STYLE;
use super::ui::Ui;
use super::wndproc::client_dips;
use super::wndproc::dispatch;
use super::wndproc::frame_size;
use super::wndproc::window_proc;
use super::wndproc::with_ui;
use super::wndproc::work_size;
use super::wndproc::{FIT, UI};
use crate::Engine;
use lanterna_kit::gfx::{Gfx, Panel};
use lanterna_kit::strings::{self, text_in};
use lanterna_kit::util::wide;
use lanterna_kit::window::{monitor_dpi, style_frame, top_level_class};
use std::io;
use std::path::PathBuf;
use windows::Win32::Foundation::{HINSTANCE, HWND, POINT};
use windows::Win32::Graphics::Gdi::{InvalidateRect, MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, InitCommonControlsEx,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, PCWSTR};

/// The registered window class and the icons it owns, released together.
struct WindowClass {
    instance: HINSTANCE,
    icons: [HICON; 2],
}

impl WindowClass {
    fn register(instance: HINSTANCE) -> windows::core::Result<Self> {
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
        let class = top_level_class(
            instance,
            CLASS,
            Some(window_proc),
            WNDCLASS_STYLES(0),
            cursor,
        );
        let owner = Self {
            instance,
            icons: [class.hIcon, class.hIconSm],
        };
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
        let dpi = monitor_dpi(monitor);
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

pub(crate) fn run_window(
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
    let loop_error = lanterna_kit::window::run_message_loop(|msg| {
        if msg.message == WM_LBUTTONDOWN {
            with_ui(|ui| ui.keyboard_focus = false);
        }
        let mut handled = false;
        dispatch(|ui| {
            handled = ui.keyboard(msg)?;
            Ok(())
        });
        handled
    })
    .err();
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
