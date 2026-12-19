//! One-time cleanup of legacy online translation keys stored in Windows Credential Manager
//! under `Lanterna/translation` and `Lanterna/translation/*`.

use windows::Win32::Foundation::{ERROR_NOT_FOUND, WIN32_ERROR};
use windows::Win32::Security::Credentials::{
    CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW, CredFree,
};
use windows::core::PCWSTR;

use crate::platform::util::wide;

/// The single entry the first version used for whatever service was set up.
pub const LEGACY_TARGET: &str = "Lanterna/translation";

/// A debug override must live under this root, so a typo can never point the cleanup at real keys.
const TEST_PREFIX_ROOT: &str = "Lanterna/test";

/// Prefix of the legacy online translation entries in Windows Credential Manager.
/// In debug builds, `LANTERNA_DEBUG_CREDENTIAL_PREFIX` overrides it so tests never touch real keys;
/// without the override a debug build cleans nothing (empty prefix), so running a development build
/// never deletes the developer's own saved keys.
pub fn legacy_prefix() -> String {
    legacy_prefix_for(cfg!(debug_assertions), |key| std::env::var(key).ok())
}

fn legacy_prefix_for<F>(debug: bool, mut get: F) -> String
where
    F: FnMut(&str) -> Option<String>,
{
    if debug
        && let Some(overridden) = get("LANTERNA_DEBUG_CREDENTIAL_PREFIX")
        && overridden.trim().starts_with(TEST_PREFIX_ROOT)
    {
        return overridden.trim().to_string();
    }
    if debug {
        return String::new();
    }
    LEGACY_TARGET.to_string()
}

/// Removes the exact generic credential `prefix` and every generic credential under `<prefix>/*`.
/// Missing entries count as zero deleted; returns `Err(win32_error)` if enumeration or any deletion
/// fails so the caller can retry on the next start.
pub fn delete_legacy_credentials(prefix: &str) -> Result<usize, u32> {
    delete_legacy_with(prefix, enumerate_generic_children, delete_generic_one)
}

fn delete_legacy_with<E, D>(prefix: &str, enumerate: E, mut delete_one: D) -> Result<usize, u32>
where
    E: FnOnce(&str) -> Result<Vec<String>, u32>,
    D: FnMut(&str) -> Result<bool, u32>,
{
    if prefix.is_empty() {
        return Ok(0);
    }
    let mut deleted = 0usize;
    let mut first_err = None;
    match delete_one(prefix) {
        Ok(true) => deleted += 1,
        Ok(false) => {}
        Err(code) => first_err = Some(code),
    }
    let filter = format!("{prefix}/*");
    let children = match enumerate(&filter) {
        Ok(children) => children,
        Err(code) => return Err(first_err.unwrap_or(code)),
    };
    for target in children {
        match delete_one(&target) {
            Ok(true) => deleted += 1,
            Ok(false) => {}
            Err(code) => {
                first_err.get_or_insert(code);
            }
        }
    }
    match first_err {
        Some(code) => Err(code),
        None => Ok(deleted),
    }
}

fn win32_code(err: &windows::core::Error) -> u32 {
    WIN32_ERROR::from_error(err).map_or(err.code().0 as u32, |w| w.0)
}

fn enumerate_generic_children(filter: &str) -> Result<Vec<String>, u32> {
    let wide_filter = wide(filter);
    let mut count = 0u32;
    let mut creds = std::ptr::null_mut::<*mut CREDENTIALW>();
    // SAFETY: `wide_filter` is NUL-terminated and outlives the call; `creds` is freed below.
    let res = unsafe { CredEnumerateW(PCWSTR(wide_filter.as_ptr()), None, &mut count, &mut creds) };
    if let Err(e) = res {
        return if e.code() == ERROR_NOT_FOUND.to_hresult() {
            Ok(Vec::new())
        } else {
            Err(win32_code(&e))
        };
    }
    let mut targets = Vec::new();
    if !creds.is_null() {
        // SAFETY: `CredEnumerateW` succeeded and returned `count` entries in one `CredFree`-owned buffer.
        unsafe {
            let slice = std::slice::from_raw_parts(creds, count as usize);
            for &ptr in slice {
                if ptr.is_null() {
                    continue;
                }
                let cred = &*ptr;
                if cred.Type == CRED_TYPE_GENERIC && !cred.TargetName.is_null() {
                    targets.push(String::from_utf16_lossy(cred.TargetName.as_wide()));
                }
            }
            CredFree(creds.cast());
        }
    }
    Ok(targets)
}

fn delete_generic_one(target: &str) -> Result<bool, u32> {
    let name = wide(target);
    // SAFETY: `name` is NUL-terminated and outlives the call.
    match unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(true),
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(false),
        Err(e) => Err(win32_code(&e)),
    }
}

#[cfg(test)]
mod tests;
