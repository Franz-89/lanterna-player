//! The user's preferred interface languages from Windows and the installer.

/// The user's preferred UI languages in order (`["it-IT", "en-US"]`). Empty when Windows
/// reports nothing.
pub fn os_languages() -> Vec<String> {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let mut count = 0u32;
    let mut len = 0u32;
    // SAFETY: the first call only asks for the buffer size.
    let sized =
        unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len) }
            .is_ok();
    if sized && len > 1 {
        let mut buf = vec![0u16; len as usize];
        // SAFETY: `buf` holds `len` units as reported by the first call.
        if unsafe {
            GetUserPreferredUILanguages(
                MUI_LANGUAGE_NAME,
                &mut count,
                Some(windows::core::PWSTR(buf.as_mut_ptr())),
                &mut len,
            )
        }
        .is_ok()
        {
            // A double-NUL-terminated list of NUL-terminated names.
            return buf
                .split(|u| *u == 0)
                .take_while(|f| !f.is_empty())
                .map(String::from_utf16_lossy)
                .collect();
        }
    }
    Vec::new()
}

/// Reads `HKCU\Software\Lanterna\Language` (REG_SZ, written by the installer). `None` if missing,
/// empty or unreadable.
pub fn read_registry_language() -> Option<String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::w;
    let mut buf = [0u16; 64];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: reading a string value from HKCU into a stack buffer whose byte size is passed along.
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Lanterna"),
            w!("Language"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if err != ERROR_SUCCESS {
        return None;
    }
    let units = (size as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..units]);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Resolves the preferred interface language using the current Windows settings.
pub fn interface_language(
    setting: Option<&str>,
) -> (crate::strings::Lang, crate::strings::LanguageSource) {
    crate::strings::choose_language(
        setting,
        read_registry_language().as_deref(),
        &os_languages(),
    )
}
