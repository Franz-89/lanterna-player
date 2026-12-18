//! The API keys of the online translation services, kept in the system keyring (GNOME Keyring or
//! any other Secret Service; inside the Flatpak libsecret asks the Secret portal, which needs no
//! extra permission). One entry for each service and address, so that a key is never offered to
//! another service or address. Never in the settings file, never in the log.
//!
//! An entry is found by its attributes: `service` and `host`, the same identity as the target name
//! `Lanterna/translation/<service>/<host>` of the Windows app.

use std::collections::HashMap;

use lanterna_core::speech::http::parse_url;

/// The schema name: the keyring files the entries under it.
pub const SCHEMA_NAME: &str = "io.github.franz_89.Lanterna.TranslationKey";

/// The attributes of the entry of the key for `service` at `address`; `None` when the address has
/// no host. Service and host are lowercased and the port is kept only when it is not the default
/// of the scheme.
pub fn attributes_for(service: &str, address: &str) -> Option<[(&'static str, String); 2]> {
    let url = parse_url(address)?;
    let default_port = if url.https { 443 } else { 80 };
    let host = url.host.to_ascii_lowercase();
    let host = if url.port == default_port {
        host
    } else {
        format!("{host}:{}", url.port)
    };
    Some([
        ("service", service.trim().to_ascii_lowercase()),
        ("host", host),
    ])
}

/// What the keyring lists the entry as.
pub fn label_for(service: &str, address: &str) -> Option<String> {
    let [(_, service), (_, host)] = attributes_for(service, address)?;
    Some(format!("Lanterna/translation/{service}/{host}"))
}

fn schema() -> libsecret::Schema {
    libsecret::Schema::new(
        SCHEMA_NAME,
        libsecret::SchemaFlags::NONE,
        HashMap::from([
            ("service", libsecret::SchemaAttributeType::String),
            ("host", libsecret::SchemaAttributeType::String),
        ]),
    )
}

fn lookup_table<'a>(attributes: &'a [(&'static str, String); 2]) -> HashMap<&'a str, &'a str> {
    attributes.iter().map(|(k, v)| (*k, v.as_str())).collect()
}

/// Stores `key` for the service at the address (replacing the earlier one).
pub fn save(service: &str, address: &str, key: &str) -> Result<(), String> {
    let attributes = attributes_for(service, address).ok_or("the address has no host")?;
    let label = label_for(service, address).ok_or("the address has no host")?;
    libsecret::password_store_sync(
        Some(&schema()),
        lookup_table(&attributes),
        Some(libsecret::COLLECTION_DEFAULT),
        &label,
        key,
        gtk::gio::Cancellable::NONE,
    )
    .map_err(|e| format!("cannot store the key in the keyring: {}", e.message()))
}

/// The key stored for the service at the address, if there is one and the keyring can be read.
pub fn load(service: &str, address: &str) -> Option<String> {
    let attributes = attributes_for(service, address)?;
    match libsecret::password_lookup_sync(
        Some(&schema()),
        lookup_table(&attributes),
        gtk::gio::Cancellable::NONE,
    ) {
        Ok(key) => key.map(|k| k.to_string()),
        Err(e) => {
            log::warn!("translate: cannot read the keyring: {}", e.message());
            None
        }
    }
}

/// Removes the key of the service at the address; there being none is not an error.
pub fn delete(service: &str, address: &str) -> Result<(), String> {
    let Some(attributes) = attributes_for(service, address) else {
        return Ok(());
    };
    libsecret::password_clear_sync(
        Some(&schema()),
        lookup_table(&attributes),
        gtk::gio::Cancellable::NONE,
    )
    .map(|_| ())
    .map_err(|e| format!("cannot remove the key from the keyring: {}", e.message()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attrs(service: &str, address: &str) -> Option<(String, String)> {
        attributes_for(service, address).map(|[(_, s), (_, h)]| (s, h))
    }

    #[test]
    fn each_service_and_address_has_its_own_entry() {
        let openai = attrs("openai", "https://api.openai.com/v1").unwrap();
        assert_eq!(openai, ("openai".into(), "api.openai.com".into()));
        assert_eq!(
            label_for("openai", "https://api.openai.com/v1").as_deref(),
            Some("Lanterna/translation/openai/api.openai.com")
        );
        // Case, a trailing slash and the default port do not make another entry.
        assert_eq!(
            attrs("OpenAI", "https://API.openai.com:443/v1/").unwrap(),
            openai
        );
        assert_ne!(attrs("other", "https://api.openai.com/v1").unwrap(), openai);
        assert_ne!(attrs("openai", "https://example.com/v1").unwrap(), openai);
        assert_eq!(
            attrs("other", "http://127.0.0.1:1234/v1").unwrap().1,
            "127.0.0.1:1234"
        );
        assert_ne!(
            attrs("other", "http://127.0.0.1:1234/v1"),
            attrs("other", "http://127.0.0.1:1235/v1")
        );
        assert_eq!(attrs("other", "nonsense"), None);
    }

    #[test]
    fn the_schema_names_only_the_two_attributes() {
        let attributes = attributes_for("openai", "https://api.openai.com/v1").unwrap();
        let table = lookup_table(&attributes);
        assert_eq!(table.len(), 2);
        assert!(table.contains_key("service") && table.contains_key("host"));
    }

    /// Uses an entry of its own (the process id in the service): the user's real keys are never touched.
    #[test]
    #[ignore = "needs a Secret Service (GNOME Keyring) on the session bus"]
    fn a_key_round_trips_through_the_real_keyring() {
        let service = format!("test-{}", std::process::id());
        let address = "https://keyring-test.invalid/v1";
        assert_eq!(load(&service, address), None);
        save(&service, address, "first").unwrap();
        assert_eq!(load(&service, address).as_deref(), Some("first"));
        save(&service, address, "second-\u{e9}").unwrap();
        assert_eq!(load(&service, address).as_deref(), Some("second-\u{e9}"));
        // Another address is another entry.
        assert_eq!(load(&service, "https://other.invalid/v1"), None);
        delete(&service, address).unwrap();
        assert_eq!(load(&service, address), None);
        delete(&service, address).unwrap();
    }
}
