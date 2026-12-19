//! Registering the window class, creating the window and running its message loop.

use super::wndproc::{FIT, UI};
use windows::Win32::UI::WindowsAndMessaging::*;
use super::wndproc::work_size;
use super::wndproc::with_ui;
use super::wndproc::window_proc;
use super::wndproc::frame_size;
use super::wndproc::dispatch;
use super::wndproc::client_dips;
use super::ui::Ui;
use super::STYLE;
use super::EX_STYLE;
use super::CLASS;
use std::io;
use std::path::PathBuf;
use lanterna_kit::gfx::{Gfx, Panel};
use lanterna_kit::strings::{self, text_in};
use lanterna_kit::util::wide;
use lanterna_kit::window::{load_icon, style_frame};
use windows::Win32::Foundation::{HINSTANCE, HWND, POINT};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH, InvalidateRect, MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{ICC_PROGRESS_CLASS, InitCommonControlsEx, INITCOMMONCONTROLSEX};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
use windows::core::{Error, PCWSTR};
use crate::Engine;
use super::super::model::{Page, Setup};
use super::super::view::Scene;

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
