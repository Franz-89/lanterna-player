use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_SUCCESS, PROPERTYKEY, RPC_E_CHANGED_MODE, WIN32_ERROR};
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, KF_FLAG_DONT_VERIFY, SHCNE_ASSOCCHANGED,
    SHCNF_IDLIST, SHChangeNotify, SHGetKnownFolderPath, ShellLink};
use windows::core::{GUID, Interface, PCWSTR, PWSTR};

use crate::Registry;

// System.AppUserModel.ID, as defined in the Windows property system.
const APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5,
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
        return Err(io::Error::other(format!("BCryptGenRandom failed: {:#x}", status.0)));
    }
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

pub(crate) fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    // The returned path is owned by the caller and freed with CoTaskMemFree.
    let path = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None) }.map_err(com_error)?;
    let dir = unsafe { OsString::from_wide(path.as_wide()) };
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    Ok(dir.into())
}

pub(crate) fn windows_languages() -> Vec<String> {
    let (mut count, mut length) = (0, 0);
    // The initial call returns the required buffer length in UTF-16 units.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut length) }.is_err()
        || length <= 1
    {
        return Vec::new();
    }
    let mut buffer = vec![0; length as usize];
    // The second call receives the full sized buffer.
    if unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buffer.as_mut_ptr())), &mut length)
    }.is_err() {
        return Vec::new();
    }
    buffer.split(|unit| *unit == 0).take_while(|part| !part.is_empty())
        .map(String::from_utf16_lossy).collect()
}

pub(crate) fn notify_associations(registry: &Registry) {
    if registry.is_production() {
        // This notification has no item pointers.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
}

pub(crate) struct Apartment {
    initialized: bool,
}

impl Apartment {
    pub(crate) fn enter() -> io::Result<Self> {
        // Every successful initialization, including S_FALSE, is balanced by CoUninitialize.
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result == RPC_E_CHANGED_MODE {
            // The thread already uses another model (MTA). Shell links marshal there, and that
            // initialization is not ours to undo.
            return Ok(Self { initialized: false });
        }
        result.ok().map_err(com_error)?;
        Ok(Self { initialized: true })
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.initialized {
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) fn save_shortcut(path: &Path, install_dir: &Path) -> io::Result<()> {
    let dest = wide(path)?;
    let target = wide(install_dir.join("lanterna.exe"))?;
    let work_dir = wide(install_dir)?;
    let _apartment = Apartment::enter()?;
    // The shell link and its interfaces stay in this apartment. All path buffers are NUL-terminated.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(com_error)?;
        link.SetPath(PCWSTR(target.as_ptr())).map_err(com_error)?;
        link.SetWorkingDirectory(PCWSTR(work_dir.as_ptr())).map_err(com_error)?;
        let store: IPropertyStore = link.cast().map_err(com_error)?;
        // The PROPVARIANT owns its string and frees it on drop. SetValue copies it.
        let value = PROPVARIANT::from("Lanterna.Player");
        store.SetValue(&APP_USER_MODEL_ID, &value).map_err(com_error)?;
        store.Commit().map_err(com_error)?;
        let persist: IPersistFile = link.cast().map_err(com_error)?;
        persist.Save(PCWSTR(dest.as_ptr()), true).map_err(com_error)
    }
}
