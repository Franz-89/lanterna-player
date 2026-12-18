//! The API keys of the online translation services, kept in the macOS Keychain (login keychain,
//! generic passwords). One entry for each service and address, so that a key is never offered to
//! another service or address. Never in the settings file, never in the log.
//!
//! An entry is named `Lanterna/translation/<service>/<host>`, the same identity as the target name of
//! the Windows app.

use lanterna_core::speech::http::parse_url;
use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};

/// The Keychain account of every entry.
const ACCOUNT: &str = "Lanterna";
/// `errSecItemNotFound`.
const NOT_FOUND: i32 = -25300;

/// The service and host that identify the key for `service` at `address`; `None` when the address has
/// no host. Service and host are lowercased and the port is kept only when it is not the default of
/// the scheme.
pub fn identity_for(service: &str, address: &str) -> Option<(String, String)> {
    let url = parse_url(address)?;
    let default_port = if url.https { 443 } else { 80 };
    let host = url.host.to_ascii_lowercase();
    let host = if url.port == default_port { host } else { format!("{host}:{}", url.port) };
    Some((service.trim().to_ascii_lowercase(), host))
}

/// What the Keychain lists the entry as.
pub fn label_for(service: &str, address: &str) -> Option<String> {
    let (service, host) = identity_for(service, address)?;
    Some(format!("Lanterna/translation/{service}/{host}"))
}

/// Stores `key` for the service at the address (replacing the earlier one).
pub fn save(service: &str, address: &str, key: &str) -> Result<(), String> {
    let label = label_for(service, address).ok_or("the address has no host")?;
    set_generic_password(&label, ACCOUNT, key.as_bytes()).map_err(|e| format!("cannot store the key in the Keychain: {e}"))
}

/// The key stored for the service at the address, if there is one and the Keychain can be read.
pub fn load(service: &str, address: &str) -> Option<String> {
    let label = label_for(service, address)?;
    match get_generic_password(&label, ACCOUNT) {
        Ok(bytes) => String::from_utf8(bytes).ok(),
        Err(e) if e.code() == NOT_FOUND => None,
        Err(e) => {
            log::warn!("translate: cannot read the Keychain: {e}");
            None
        }
    }
}

/// Removes the key of the service at the address; there being none is not an error.
pub fn delete(service: &str, address: &str) -> Result<(), String> {
    let Some(label) = label_for(service, address) else {
        return Ok(());
    };
    match delete_generic_password(&label, ACCOUNT) {
        Ok(()) => Ok(()),
        Err(e) if e.code() == NOT_FOUND => Ok(()),
        Err(e) => Err(format!("cannot remove the key from the Keychain: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_service_and_address_has_its_own_entry() {
        let openai = identity_for("openai", "https://api.openai.com/v1").unwrap();
        assert_eq!(openai, ("openai".into(), "api.openai.com".into()));
        assert_eq!(label_for("openai", "https://api.openai.com/v1").as_deref(), Some("Lanterna/translation/openai/api.openai.com"));
        // Case, a trailing slash and the default port do not make another entry.
        assert_eq!(identity_for("OpenAI", "https://API.openai.com:443/v1/").unwrap(), openai);
        assert_ne!(identity_for("other", "https://api.openai.com/v1").unwrap(), openai);
        assert_ne!(identity_for("openai", "https://example.com/v1").unwrap(), openai);
        assert_eq!(identity_for("other", "http://127.0.0.1:1234/v1").unwrap().1, "127.0.0.1:1234");
        assert_ne!(identity_for("other", "http://127.0.0.1:1234/v1"), identity_for("other", "http://127.0.0.1:1235/v1"));
        assert_eq!(identity_for("other", "nonsense"), None);
    }
}
