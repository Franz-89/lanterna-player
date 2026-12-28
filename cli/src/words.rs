//! The words of the app, in English: the same reasons and notices as its panels.

use std::sync::OnceLock;

/// The text named `id` in the catalog of the app, or the name itself when there is none.
pub fn text(id: &str) -> String {
    static CATALOG: OnceLock<toml::Table> = OnceLock::new();
    CATALOG
        .get_or_init(|| {
            include_str!("../../shared/i18n/en.toml")
                .parse()
                .unwrap_or_default()
        })
        .get(id)
        .and_then(toml::Value::as_str)
        .unwrap_or(id)
        .to_owned()
}

/// The text named `id` with `count` in its place.
pub fn count(id: &str, count: usize) -> String {
    text(id).replace("{count}", &count.to_string())
}

/// The text named `id` said of one file: without the place a count would take.
pub fn of_one_file(id: &str) -> String {
    let text = text(id);
    match text.strip_suffix(": {count}") {
        Some(words) => words.to_owned(),
        None => text,
    }
}

#[cfg(test)]
mod tests;
