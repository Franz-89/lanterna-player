use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use lanterna_kit::platform::com::Apartment as ComApartment;
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, PROPERTYKEY, WIN32_ERROR, WPARAM};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, IPersistFile,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    IShellLinkW, KF_FLAG_DONT_VERIFY, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::{GUID, Interface, PCWSTR, w};

use crate::Registry;

// System.AppUserModel.ID, as defined in the Windows property system.
const APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};

pub(crate) fn wide(value: impl AsRef<OsStr>) -> io::Result<Vec<u16>> {
    let mut units: Vec<_> = value.as_ref().encode_wide().collect();
    if units.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "embedded NUL"));
    }
    units.push(0);
    Ok(units)
}

pub(crate) fn win32(status: WIN32_ERROR) -> io::Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status.0 as i32))
    }
}

pub(crate) fn com_error(error: windows::core::Error) -> io::Error {
    io::Error::other(error)
}

pub fn random_id() -> io::Result<String> {
    let mut bytes = [0; 16];
    // BCrypt writes exactly the length of the supplied buffer.
    let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.0 < 0 {
        return Err(io::Error::other(format!(
            "BCryptGenRandom failed: {:#x}",
            status.0
        )));
    }
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

pub(crate) fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    lanterna_kit::util::known_folder(id, KF_FLAG_DONT_VERIFY).map_err(com_error)
}

pub(crate) fn notify_associations(registry: &Registry) {
    if registry.is_production() {
        // This notification has no item pointers.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
}

/// Tells the programs that are open that the environment variables changed, so a terminal
/// started from them from now on has the new `PATH`.
pub(crate) fn notify_environment(registry: &Registry) {
    if !registry.is_production() {
        return;
    }
    let name = w!("Environment");
    // SAFETY: the message carries a pointer to a static NUL-terminated text, and no result is
    // asked for. A hung window is skipped, a busy one is waited for one second at most.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(name.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
    }
}

/// The COM apartment of the calling thread (see [`ComApartment`]), with the error as an I/O error.
pub(crate) struct Apartment(#[allow(dead_code, reason = "held for its drop")] ComApartment);

impl Apartment {
    pub(crate) fn enter() -> io::Result<Self> {
        ComApartment::enter(COINIT_APARTMENTTHREADED)
            .map(Self)
            .map_err(com_error)
    }
}

pub(crate) fn save_shortcut(path: &Path, install_dir: &Path) -> io::Result<()> {
    let dest = wide(path)?;
    let target = wide(install_dir.join("lanterna.exe"))?;
    let work_dir = wide(install_dir)?;
    let _apartment = Apartment::enter()?;
    // The shell link and its interfaces stay in this apartment. All path buffers are NUL-terminated.
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(com_error)?;
        link.SetPath(PCWSTR(target.as_ptr())).map_err(com_error)?;
        link.SetWorkingDirectory(PCWSTR(work_dir.as_ptr()))
            .map_err(com_error)?;
        let store: IPropertyStore = link.cast().map_err(com_error)?;
        // The PROPVARIANT owns its string and frees it on drop. SetValue copies it.
        let value = PROPVARIANT::from("Lanterna.Player");
        store
            .SetValue(&APP_USER_MODEL_ID, &value)
            .map_err(com_error)?;
        store.Commit().map_err(com_error)?;
        let persist: IPersistFile = link.cast().map_err(com_error)?;
        persist.Save(PCWSTR(dest.as_ptr()), true).map_err(com_error)
    }
}
