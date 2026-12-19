//! Win32 host for the setup pages. The composition layer draws above native controls,
//! which supply keyboard focus, hit testing and handles for accessibility providers.

mod accessibility;
mod child;
mod create;
mod job;
mod ui;
mod wndproc;

use self::create::run_window;
use wndproc::*;

use std::io;
use std::path::PathBuf;

use lanterna_kit::strings::text_in;
use lanterna_kit::util::wide;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use super::model::Setup;
use super::view::{Item, Kind};
use crate::win::{Apartment, com_error};
use crate::Engine;

const CLASS: PCWSTR = w!("LanternaSetupWindow");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0);
const EX_STYLE: WINDOW_EX_STYLE = WS_EX_APPWINDOW;
const WORK_EVENT: u32 = WM_APP + 1;
const CONTROL_EVENT: u32 = WM_APP + 2;
const TIMER: usize = 1;

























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
mod tests;
