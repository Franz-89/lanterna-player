//! The one-time removal of the API keys that older versions kept in the system keyring for the
//! online translation services (OpenAI, Gemini, Claude, Ollama, LM Studio, other). Translation is
//! local only now, so no key is read or written any more; this only deletes what is left.

use std::collections::HashMap;

/// The schema the old keys were stored under (one item per service and host).
pub const LEGACY_SCHEMA: &str = "io.github.franz_89.Lanterna.TranslationKey";

/// The schema to clean: always the real one in a release build; a debug build cleans a test schema
/// when `LANTERNA_DEBUG_LEGACY_KEY_SCHEMA` names one that starts with the real name and a dot-free
/// `.Test` suffix, and nothing otherwise, so that testing never touches the real keys.
pub fn schema_to_clean() -> Option<String> {
    schema_for(cfg!(debug_assertions), |key| std::env::var(key).ok())
}

fn schema_for(debug: bool, mut get: impl FnMut(&str) -> Option<String>) -> Option<String> {
    if !debug {
        return Some(LEGACY_SCHEMA.to_string());
    }
    let name = get("LANTERNA_DEBUG_LEGACY_KEY_SCHEMA")?;
    let name = name.trim();
    let test_prefix = format!("{LEGACY_SCHEMA}Test");
    (name.starts_with(&test_prefix) && !name[test_prefix.len()..].contains(['.', ' ', '/']))
        .then(|| name.to_string())
}

/// Whether `schema` is the real one: only a cleanup of that is remembered.
pub fn is_real(schema: &str) -> bool {
    schema == LEGACY_SCHEMA
}

fn schema(name: &str) -> libsecret::Schema {
    libsecret::Schema::new(
        name,
        libsecret::SchemaFlags::NONE,
        HashMap::from([
            ("service", libsecret::SchemaAttributeType::String),
            ("host", libsecret::SchemaAttributeType::String),
        ]),
    )
}

/// Removes every item stored under `schema_name` (nothing to remove is not an error); an error when
/// the keyring could not be reached (the cleanup is then tried again at the next start).
pub fn clear_all(schema_name: &str) -> Result<(), String> {
    libsecret::password_clear_sync(
        Some(&schema(schema_name)),
        HashMap::new(),
        gtk::gio::Cancellable::NONE,
    )
    .map_err(|e| format!("cannot clear the keyring: {}", e.message()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_build_always_cleans_the_real_schema() {
        assert_eq!(
            schema_for(false, |_| Some("anything".into())).as_deref(),
            Some(LEGACY_SCHEMA)
        );
        assert!(is_real(LEGACY_SCHEMA));
    }

    #[test]
    fn a_debug_build_cleans_only_a_test_schema() {
        let test = format!("{LEGACY_SCHEMA}Test42");
        assert_eq!(
            schema_for(true, |_| Some(test.clone())).as_deref(),
            Some(test.as_str())
        );
        assert!(!is_real(&test));
        assert_eq!(schema_for(true, |_| None), None);
        assert_eq!(schema_for(true, |_| Some("  ".into())), None);
        assert_eq!(schema_for(true, |_| Some(LEGACY_SCHEMA.into())), None);
        assert_eq!(
            schema_for(true, |_| Some(format!("{LEGACY_SCHEMA}Test.x"))),
            None
        );
        assert_eq!(schema_for(true, |_| Some("org.example.Other".into())), None);
    }

    /// Needs a keyring that is running and unlocked (a desktop session), so it is run by hand:
    /// `cargo test keyring -- --ignored` inside the session. Uses a test schema, never the real one.
    #[test]
    #[ignore = "needs a running, unlocked keyring"]
    fn every_item_of_the_schema_is_removed_and_nothing_to_remove_is_not_an_error() {
        let name = format!("{LEGACY_SCHEMA}Test{}", std::process::id());
        let attrs = |service: &'static str, host: &'static str| {
            HashMap::from([("service", service), ("host", host)])
        };
        for (service, host) in [("openai", "api.openai.com"), ("other", "127.0.0.1:1234")] {
            libsecret::password_store_sync(
                Some(&schema(&name)),
                attrs(service, host),
                Some(libsecret::COLLECTION_DEFAULT),
                "Lanterna test key",
                "not-a-real-key",
                gtk::gio::Cancellable::NONE,
            )
            .unwrap();
        }
        let found = |service, host| {
            libsecret::password_lookup_sync(
                Some(&schema(&name)),
                attrs(service, host),
                gtk::gio::Cancellable::NONE,
            )
            .unwrap()
            .is_some()
        };
        assert!(found("openai", "api.openai.com") && found("other", "127.0.0.1:1234"));
        clear_all(&name).unwrap();
        assert!(!found("openai", "api.openai.com") && !found("other", "127.0.0.1:1234"));
        clear_all(&name).unwrap();
    }

    #[test]
    #[ignore = "needs a keyring service on the session bus"]
    fn clearing_a_schema_with_no_items_is_not_an_error() {
        let name = format!("{LEGACY_SCHEMA}Test{}", std::process::id());
        clear_all(&name).unwrap();
    }
}
