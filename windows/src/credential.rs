//! One-time cleanup of legacy online translation keys stored in Windows Credential Manager
//! under `Lanterna/translation` and `Lanterna/translation/*`.

use windows::Win32::Foundation::{ERROR_NOT_FOUND, WIN32_ERROR};
use windows::Win32::Security::Credentials::{
    CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW, CredFree,
};
use windows::core::PCWSTR;

use crate::util::wide;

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

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::Security::Credentials::{
        CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CredReadW, CredWriteW,
    };
    use windows::core::PWSTR;

    use super::*;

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
            CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &mut found).ok()?;
            let credential = &*found;
            let bytes = std::slice::from_raw_parts(credential.CredentialBlob, credential.CredentialBlobSize as usize);
            let key = String::from_utf8(bytes.to_vec()).ok();
            CredFree(found.cast());
            key.filter(|k| !k.is_empty())
        }
    }

    struct CleanupGuard(Vec<String>);

    impl Drop for CleanupGuard {
        fn drop(&mut self) {
            for target in &self.0 {
                let _ = delete_generic_one(target);
            }
        }
    }

    #[test]
    fn credentials_cleanup_deletes_only_the_exact_target_and_children() {
        let pid = std::process::id();
        let prefix = format!("Lanterna/test-cleanup-{pid}");
        let child_one = format!("{prefix}/service-a/api.example.com");
        let child_two = format!("{prefix}/service-b/translate.example.org");
        let sibling = format!("{prefix}-other");
        let other_prefix = format!("Lanterna/test-unrelated-{pid}/service-a/api.example.com");

        for target in [&prefix, &child_one, &child_two, &sibling, &other_prefix] {
            assert!(!target.starts_with(LEGACY_TARGET));
        }

        let _guard = CleanupGuard(vec![
            prefix.clone(),
            child_one.clone(),
            child_two.clone(),
            sibling.clone(),
            other_prefix.clone(),
        ]);

        save_to(&prefix, "sk-legacy").unwrap();
        save_to(&child_one, "sk-one").unwrap();
        save_to(&child_two, "sk-two").unwrap();
        save_to(&sibling, "sk-sibling").unwrap();
        save_to(&other_prefix, "sk-other").unwrap();

        assert_eq!(delete_legacy_credentials(&prefix), Ok(3));
        assert_eq!(load_from(&prefix), None);
        assert_eq!(load_from(&child_one), None);
        assert_eq!(load_from(&child_two), None);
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
                    format!("{prefix}/service-a/api.example.com"),
                    format!("{prefix}/service-b/translate.example.org"),
                ])
            },
            |target| {
                if target.ends_with("api.example.com") {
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
            |_| Ok(vec![format!("{prefix}/service-a/api.example.com")]),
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
        assert_eq!(legacy_prefix_for(true, |_| None), "", "a debug build without the override cleans nothing");
        assert_eq!(legacy_prefix_for(true, |_| Some("   ".into())), "");
        assert_eq!(legacy_prefix_for(true, |_| Some("Lanterna/translation".into())), "", "only a test root is accepted");

        let expected = legacy_prefix_for(cfg!(debug_assertions), |key| std::env::var(key).ok());
        assert_eq!(legacy_prefix(), expected);
    }
}
