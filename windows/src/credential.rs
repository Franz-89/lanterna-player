//! The API keys of the online translation services, kept in the Windows Credential Manager under
//! `Lanterna/translation/<service>/<host>`: one entry for each service and address, so that a key is
//! never offered to another service or address. Never in the settings file, never in the log.

use windows::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME};
use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
};
use windows::core::PWSTR;

use crate::util::wide;

/// The single entry the first version used for whatever service was set up.
pub const LEGACY_TARGET: &str = "Lanterna/translation";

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
}
