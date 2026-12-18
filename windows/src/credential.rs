//! The API keys of the online translation services, kept in the Windows Credential Manager under
//! `Lanterna/translation/<service>/<host>`: one entry for each service and address, so that a key is
//! never offered to another service or address. Never in the settings file, never in the log.

use windows::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME, WIN32_ERROR};
use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW, CredFree,
    CredReadW, CredWriteW,
};
use windows::core::{PCWSTR, PWSTR};

use crate::util::wide;

/// The single entry the first version used for whatever service was set up.
pub const LEGACY_TARGET: &str = "Lanterna/translation";

/// Prefix of the legacy online translation entries in Windows Credential Manager.
/// In debug builds, `LANTERNA_DEBUG_CREDENTIAL_PREFIX` overrides it so tests never touch real keys.
#[allow(dead_code)]
pub fn legacy_prefix() -> String {
    legacy_prefix_for(cfg!(debug_assertions), |key| std::env::var(key).ok())
}

fn legacy_prefix_for<F>(debug: bool, mut get: F) -> String
where
    F: FnMut(&str) -> Option<String>,
{
    if debug
        && let Some(overridden) = get("LANTERNA_DEBUG_CREDENTIAL_PREFIX")
        && !overridden.trim().is_empty()
    {
        return overridden.trim().to_string();
    }
    LEGACY_TARGET.to_string()
}

/// Removes the exact generic credential `prefix` and every generic credential under `<prefix>/*`.
/// Missing entries count as zero deleted; returns `Err(win32_error)` if enumeration or any deletion
/// fails so the caller can retry on the next start.
#[allow(dead_code)]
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
        return if e.code() == ERROR_NOT_FOUND.to_hresult() { Ok(Vec::new()) } else { Err(win32_code(&e)) };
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

/// The Credential Manager entry of the key for `service` at `address`; `None` when the address has no host.
pub fn target_for(service: &str, address: &str) -> Option<String> {
    let url = lanterna_core::speech::http::parse_url(address)?;
    let default_port = if url.https { 443 } else { 80 };
    let host = url.host.to_ascii_lowercase();
    let host = if url.port == default_port { host } else { format!("{host}:{}", url.port) };
    Some(format!("{LEGACY_TARGET}/{}/{host}", service.trim().to_ascii_lowercase()))
}

/// Stores `key` for the service at the address (replacing the earlier one).
pub fn save(service: &str, address: &str, key: &str) -> Result<(), String> {
    save_to(&target_for(service, address).ok_or("the address has no host")?, key)
}

/// The stored key of the service at the address, if there is one.
pub fn load(service: &str, address: &str) -> Option<String> {
    load_from(&target_for(service, address)?)
}

/// Removes the stored key of the service at the address. A missing one is not an error.
pub fn delete(service: &str, address: &str) -> Result<(), String> {
    match target_for(service, address) {
        Some(target) => delete_from(&target),
        None => Ok(()),
    }
}

/// The first version kept one key for whatever service was set up. If there still is one, it goes to the
/// entry of the service that is set up now (unless that has a key already) and the old entry is removed.
pub fn migrate_legacy(service: &str, address: &str) {
    if let Some(target) = target_for(service, address)
        && let Err(e) = migrate_between(LEGACY_TARGET, &target)
    {
        log::warn!("credentials: {e}");
    }
}

fn migrate_between(old: &str, new: &str) -> Result<(), String> {
    let Some(key) = load_from(old) else { return Ok(()) };
    if load_from(new).is_none() {
        save_to(new, &key)?;
    }
    delete_from(old)
}

fn save_to(target: &str, key: &str) -> Result<(), String> {
    let mut name = wide(target);
    let mut user = wide("Lanterna");
    let mut blob = key.as_bytes().to_vec();
    let credential = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        Comment: PWSTR::null(),
        LastWritten: FILETIME::default(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: PWSTR::null(),
        UserName: PWSTR(user.as_mut_ptr()),
    };
    // SAFETY: the structure points into buffers that outlive the call.
    let written = unsafe { CredWriteW(&credential, 0) };
    blob.fill(0);
    written.map_err(|e| format!("cannot store the key: {e}"))
}

fn load_from(target: &str) -> Option<String> {
    let name = wide(target);
    let mut found = std::ptr::null_mut::<CREDENTIALW>();
    // SAFETY: reads an entry into memory the system allocates and that is freed below.
    unsafe {
        CredReadW(windows::core::PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let credential = &*found;
        let bytes = std::slice::from_raw_parts(credential.CredentialBlob, credential.CredentialBlobSize as usize);
        let key = String::from_utf8(bytes.to_vec()).ok();
        CredFree(found.cast());
        key.filter(|k| !k.is_empty())
    }
}

fn delete_from(target: &str) -> Result<(), String> {
    let name = wide(target);
    // SAFETY: NUL-terminated name that outlives the call.
    match unsafe { CredDeleteW(windows::core::PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        Err(e) => Err(format!("cannot remove the key: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses targets of its own: the user's real keys must never be touched by a test.
    #[test]
    fn a_key_is_stored_replaced_read_and_removed() {
        let target = format!("Lanterna/test-{}", std::process::id());
        assert_eq!(load_from(&target), None);
        save_to(&target, "sk-first").unwrap();
        assert_eq!(load_from(&target).as_deref(), Some("sk-first"));
        save_to(&target, "sk-second-\u{e9}").unwrap();
        assert_eq!(load_from(&target).as_deref(), Some("sk-second-\u{e9}"));
        delete_from(&target).unwrap();
        assert_eq!(load_from(&target), None);
        delete_from(&target).unwrap();
        assert!(!target.starts_with(LEGACY_TARGET));
    }

    #[test]
    fn each_service_and_address_has_its_own_entry() {
        let openai = target_for("openai", "https://api.openai.com/v1").unwrap();
        assert_eq!(openai, "Lanterna/translation/openai/api.openai.com");
        assert_eq!(target_for("OpenAI", "https://API.openai.com/v1/").as_deref(), Some(openai.as_str()));
        assert_ne!(Some(openai.clone()), target_for("other", "https://api.openai.com/v1"));
        assert_ne!(Some(openai), target_for("openai", "https://example.com/v1"));
        assert_eq!(target_for("other", "http://127.0.0.1:1234/v1").as_deref(), Some("Lanterna/translation/other/127.0.0.1:1234"));
        assert_ne!(target_for("other", "http://127.0.0.1:1234/v1"), target_for("other", "http://127.0.0.1:1235/v1"));
        assert_eq!(target_for("other", "nonsense"), None);
    }

    #[test]
    fn the_old_single_entry_moves_to_the_service_that_is_set_up() {
        let old = format!("Lanterna/test-old-{}", std::process::id());
        let new = format!("Lanterna/test-new-{}", std::process::id());
        assert_eq!(migrate_between(&old, &new), Ok(()));
        assert_eq!(load_from(&new), None);
        save_to(&old, "sk-old").unwrap();
        migrate_between(&old, &new).unwrap();
        assert_eq!((load_from(&old), load_from(&new).as_deref()), (None, Some("sk-old")));
        // A key that is there already is not replaced by the old one.
        save_to(&old, "sk-older").unwrap();
        migrate_between(&old, &new).unwrap();
        assert_eq!((load_from(&old), load_from(&new).as_deref()), (None, Some("sk-old")));
        delete_from(&new).unwrap();
    }

    struct CleanupGuard(Vec<String>);

    impl Drop for CleanupGuard {
        fn drop(&mut self) {
            for target in &self.0 {
                let _ = delete_from(target);
            }
        }
    }

    #[test]
    fn credentials_cleanup_deletes_only_the_exact_target_and_children() {
        let pid = std::process::id();
        let prefix = format!("Lanterna/test-cleanup-{pid}");
        let child_openai = format!("{prefix}/openai/api.openai.com");
        let child_gemini = format!("{prefix}/gemini/generativelanguage.googleapis.com");
        let sibling = format!("{prefix}-other");
        let other_prefix = format!("Lanterna/test-unrelated-{pid}/openai/api.openai.com");

        for target in [&prefix, &child_openai, &child_gemini, &sibling, &other_prefix] {
            assert!(!target.starts_with(LEGACY_TARGET));
        }

        let _guard = CleanupGuard(vec![
            prefix.clone(),
            child_openai.clone(),
            child_gemini.clone(),
            sibling.clone(),
            other_prefix.clone(),
        ]);

        save_to(&prefix, "sk-legacy").unwrap();
        save_to(&child_openai, "sk-openai").unwrap();
        save_to(&child_gemini, "sk-gemini").unwrap();
        save_to(&sibling, "sk-sibling").unwrap();
        save_to(&other_prefix, "sk-other").unwrap();

        assert_eq!(delete_legacy_credentials(&prefix), Ok(3));
        assert_eq!(load_from(&prefix), None);
        assert_eq!(load_from(&child_openai), None);
        assert_eq!(load_from(&child_gemini), None);
        assert_eq!(load_from(&sibling).as_deref(), Some("sk-sibling"));
        assert_eq!(load_from(&other_prefix).as_deref(), Some("sk-other"));

        // Running again when nothing matches returns Ok(0) (ERROR_NOT_FOUND is not an error).
        assert_eq!(delete_legacy_credentials(&prefix), Ok(0));
    }

    #[test]
    fn credentials_cleanup_reports_a_failed_deletion() {
        let prefix = "Lanterna/test-fake";
        let mut seen_filter = String::new();
        let result = delete_legacy_with(
            prefix,
            |filter| {
                seen_filter = filter.to_string();
                Ok(vec![
                    format!("{prefix}/openai/api.openai.com"),
                    format!("{prefix}/gemini/generativelanguage.googleapis.com"),
                ])
            },
            |target| {
                if target.ends_with("api.openai.com") {
                    Err(5)
                } else {
                    Ok(true)
                }
            },
        );
        assert_eq!(seen_filter, "Lanterna/test-fake/*");
        assert_eq!(result, Err(5));

        // Failure on the exact target also returns Err.
        let exact_fail = delete_legacy_with(
            prefix,
            |_| Ok(vec![format!("{prefix}/openai/api.openai.com")]),
            |target| if target == prefix { Err(5) } else { Ok(true) },
        );
        assert_eq!(exact_fail, Err(5));

        // Failure during enumeration also returns Err.
        let enum_fail = delete_legacy_with(prefix, |_| Err(5), |_| Ok(false));
        assert_eq!(enum_fail, Err(5));
    }

    #[test]
    fn the_real_prefix_is_used_in_release() {
        let env = |key: &str| match key {
            "LANTERNA_DEBUG_CREDENTIAL_PREFIX" => Some("Lanterna/test-override".into()),
            _ => None,
        };
        assert_eq!(legacy_prefix_for(false, env), LEGACY_TARGET);
        assert_eq!(legacy_prefix_for(true, env), "Lanterna/test-override");
        assert_eq!(legacy_prefix_for(true, |_| None), LEGACY_TARGET);
        assert_eq!(legacy_prefix_for(true, |_| Some("   ".into())), LEGACY_TARGET);

        let expected = legacy_prefix_for(cfg!(debug_assertions), |key| std::env::var(key).ok());
        assert_eq!(legacy_prefix(), expected);
    }
}
