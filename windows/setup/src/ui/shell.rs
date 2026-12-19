use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, IServiceProvider};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows, SID_STopLevelBrowser,
    SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows,
};
use windows::core::{BSTR, Interface};

use crate::win::{Apartment, com_error};

const DEFAULT_APPS: &str = "ms-settings:defaultapps?registeredAppUser=Lanterna";

/// Delegates execution to the desktop Explorer process, which owns the user's shell token.
/// See Microsoft's Execute in Explorer sample.
fn open_as_desktop_user(target: BSTR, directory: VARIANT) -> windows::core::Result<()> {
    let empty = VARIANT::default();
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let mut hwnd = 0;
        let desktop =
            windows.FindWindowSW(&empty, &empty, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
        let provider: IServiceProvider = desktop.cast()?;
        let browser: IShellBrowser = provider.QueryService(&SID_STopLevelBrowser)?;
        let view: IShellFolderViewDual = browser
            .QueryActiveShellView()?
            .GetItemObject(SVGIO_BACKGROUND)?;
        let shell: IShellDispatch2 = view.Application()?.cast()?;
        shell.ShellExecute(&target, &empty, &directory, &empty, &VARIANT::from(1_i32))
    }
}

pub(super) fn finish(
    dir: &Path,
    launch: bool,
    default_player: bool,
    sandbox: bool,
) -> io::Result<()> {
    let player = dir.join(crate::PLAYER);
    if sandbox {
        if launch {
            log::info!("Would launch {} as the desktop user", player.display());
        }
        if default_player {
            log::info!("Would open {DEFAULT_APPS}");
        }
        return Ok(());
    }
    if !launch && !default_player {
        return Ok(());
    }
    let _apartment = Apartment::enter()?;
    let mut result = Ok(());
    if launch {
        let target = BSTR::from_wide(&player.as_os_str().encode_wide().collect::<Vec<_>>());
        let directory = BSTR::from_wide(&dir.as_os_str().encode_wide().collect::<Vec<_>>());
        result = open_as_desktop_user(target, VARIANT::from(directory)).map_err(com_error);
        if let Err(error) = &result {
            log::error!("Could not launch {}: {error}", player.display());
        }
    }
    if default_player
        && let Err(error) =
            open_as_desktop_user(BSTR::from(DEFAULT_APPS), VARIANT::default()).map_err(com_error)
    {
        log::error!("Could not open {DEFAULT_APPS}: {error}");
        if result.is_ok() {
            result = Err(error);
        }
    }
    result
}
