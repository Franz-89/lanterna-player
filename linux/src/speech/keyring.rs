//! The one-time removal of the API keys that older versions kept in the system keyring for the
//! online translation services (OpenAI, Gemini, Claude, Ollama, LM Studio, other). Translation is
//! local only now, so no key is read or written any more; this only deletes what is left.

use std::collections::HashMap;

/// The schema the old keys were stored under (one item per service and host). It keeps the app
/// ID those versions had, `io.github.franz_89.Lanterna`, since renamed to `...lanterna-player`.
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
mod tests;
