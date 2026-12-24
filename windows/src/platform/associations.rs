//! File-association registry values: the display strings follow the interface language.

use crate::platform::util::wide;
use crate::strings::{self, Key, Lang};
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SAM_FLAGS, REG_SZ, RegCloseKey,
    RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::PCWSTR;

const VIDEO_CLASS: &str = "Software\\Classes\\Lanterna.VideoFile";

const AUDIO_CLASS: &str = "Software\\Classes\\Lanterna.AudioFile";

const VIDEO_360_CLASS: &str = "Software\\Classes\\Lanterna.Video360File";
const IMAGE_CLASS: &str = "Software\\Classes\\Lanterna.ImageFile";

const IMAGE_360_CLASS: &str = "Software\\Classes\\Lanterna.Image360File";

const MODEL_CLASS: &str = "Software\\Classes\\Lanterna.ModelFile";

const CAPABILITIES_KEY: &str = "Software\\Lanterna\\Capabilities";

struct RegistryKey(HKEY);

impl RegistryKey {
    fn open(path: &str, access: REG_SAM_FLAGS) -> Result<Self, WIN32_ERROR> {
        let path = wide(path);
        let mut key = HKEY::default();
        // SAFETY: path is NUL-terminated and key receives a handle to an existing subkey.
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(path.as_ptr()),
                None,
                access,
                &mut key,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(Self(key))
        } else {
            Err(status)
        }
    }

    fn set(&self, path: &str, name: &str, value: &str) {
        let name_wide = wide(name);
        let data: Vec<u8> = value
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        // SAFETY: the handle is valid, and the name and value are NUL-terminated UTF-16.
        let status = unsafe {
            RegSetValueExW(
                self.0,
                PCWSTR(name_wide.as_ptr()),
                None,
                REG_SZ,
                Some(&data),
            )
        };
        if status != ERROR_SUCCESS {
            log::warn!("cannot write HKCU\\{path} value {name:?}: {status:?}");
        }
    }
}

impl Drop for RegistryKey {
    fn drop(&mut self) {
        // SAFETY: this is an owned handle from RegOpenKeyExW.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// Registry values rewritten for the effective language. `HKCU\\Software\\Lanterna\\Language` is not among them:
/// it belongs to the installer, so Automatic always falls back to the installer's choice, then Windows.
fn association_values(lang: Lang) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let video = strings::text_in(lang, Key::FileTypeVideo);
    let audio = strings::text_in(lang, Key::FileTypeAudio);
    let video_360 = strings::text_in(lang, Key::FileTypeVideo360);
    let image = strings::text_in(lang, Key::FileTypeImage);
    let image_360 = strings::text_in(lang, Key::FileTypeImage360);
    let model = strings::text_in(lang, Key::FileTypeModel);
    let description = strings::text_in(lang, Key::AppDescription);
    vec![
        (VIDEO_CLASS, vec![("", video), ("FriendlyTypeName", video)]),
        (AUDIO_CLASS, vec![("", audio), ("FriendlyTypeName", audio)]),
        (IMAGE_CLASS, vec![("", image), ("FriendlyTypeName", image)]),
        (
            IMAGE_360_CLASS,
            vec![("", image_360), ("FriendlyTypeName", image_360)],
        ),
        (MODEL_CLASS, vec![("", model), ("FriendlyTypeName", model)]),
        (
            VIDEO_360_CLASS,
            vec![("", video_360), ("FriendlyTypeName", video_360)],
        ),
        (
            CAPABILITIES_KEY,
            vec![("ApplicationDescription", description)],
        ),
    ]
}

pub(crate) fn update_associations(lang: Lang) {
    match RegistryKey::open(VIDEO_CLASS, KEY_QUERY_VALUE) {
        Ok(_) => {}
        Err(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => return,
        Err(e) => {
            log::warn!("cannot check whether Lanterna is installed: {e:?}");
            return;
        }
    }

    for (path, values) in association_values(lang) {
        match RegistryKey::open(path, KEY_SET_VALUE) {
            Ok(key) => {
                for (name, value) in values {
                    key.set(path, name, value);
                }
            }
            // A class added by a later version is absent from an older install.
            Err(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => {}
            Err(e) => log::warn!("cannot open HKCU\\{path} for language update: {e:?}"),
        }
    }
    // SAFETY: an association change is global and has no item pointers.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

#[cfg(test)]
mod tests;
