//! One-time cleanup of the API keys that earlier versions kept in the macOS Keychain for the online
//! translation services (which are gone: the translation never leaves this Mac now).
//!
//! Those keys were generic passwords of the login keychain, account `Lanterna`, whose service was
//! `Lanterna/translation` or `Lanterna/translation/<service>/<host>` (the same names as the target names
//! of the Windows app). Everything under that name is deleted, once; the settings flag
//! `credentials_cleaned` records that it ran, and a failed run is tried again at the next start.

use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
use security_framework::passwords::delete_generic_password;

/// The single entry the first version used for whatever service was set up, and the root of the others.
pub const LEGACY_SERVICE: &str = "Lanterna/translation";

/// The Keychain account of every entry.
const ACCOUNT: &str = "Lanterna";

/// A debug override must live under this root, so that a typo can never point the cleanup at real keys.
const TEST_PREFIX_ROOT: &str = "Lanterna/test";

/// `errSecItemNotFound`.
const NOT_FOUND: i32 = -25300;

/// The service name the cleanup removes. In a debug build `LANTERNA_DEBUG_KEYCHAIN_PREFIX` can replace it
/// (only with a name under `Lanterna/test`), and without it a debug build cleans nothing (empty), so
/// running a development build never deletes the developer's own saved keys.
pub fn legacy_prefix() -> String {
    legacy_prefix_for(cfg!(debug_assertions), |key| std::env::var(key).ok())
}

fn legacy_prefix_for(debug: bool, mut get: impl FnMut(&str) -> Option<String>) -> String {
    if !debug {
        return LEGACY_SERVICE.to_string();
    }
    match get("LANTERNA_DEBUG_KEYCHAIN_PREFIX") {
        Some(overridden) if overridden.trim().starts_with(TEST_PREFIX_ROOT) => overridden.trim().to_string(),
        _ => String::new(),
    }
}

/// Whether the Keychain service name `service` is `prefix` itself or one of its children (`prefix/...`).
fn is_under(prefix: &str, service: &str) -> bool {
    service == prefix || service.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/'))
}

/// Removes every entry of `prefix` and below. An empty prefix removes nothing. `list` gives the service
/// names stored for the account, `delete` removes one (`Ok(false)` when it was already gone). Returns
/// how many were removed, or the first error after trying them all, so that the next start tries again.
fn clean_with<L, D>(prefix: &str, list: L, mut delete: D) -> Result<usize, String>
where
    L: FnOnce() -> Result<Vec<String>, String>,
    D: FnMut(&str) -> Result<bool, String>,
{
    if prefix.is_empty() {
        return Ok(0);
    }
    let mut removed = 0;
    let mut first_error = None;
    for service in list()?.into_iter().filter(|s| is_under(prefix, s)) {
        match delete(&service) {
            Ok(true) => removed += 1,
            Ok(false) => {}
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    first_error.map_or(Ok(removed), Err)
}

fn list_services() -> Result<Vec<String>, String> {
    match ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .account(ACCOUNT)
        .load_attributes(true)
        .limit(Limit::All)
        .search()
    {
        Ok(found) => Ok(found.iter().filter_map(|r| r.simplify_dict()).filter_map(|mut d| d.remove("svce")).collect()),
        Err(e) if e.code() == NOT_FOUND => Ok(Vec::new()),
        Err(e) => Err(format!("cannot list the Keychain entries: {e}")),
    }
}

fn delete_service(service: &str) -> Result<bool, String> {
    match delete_generic_password(service, ACCOUNT) {
        Ok(()) => Ok(true),
        Err(e) if e.code() == NOT_FOUND => Ok(false),
        Err(e) => Err(format!("cannot remove a Keychain entry: {e}")),
    }
}

/// Deletes the saved keys of the online translation services under `prefix` (see [`legacy_prefix`]).
/// Blocks on the Keychain: call it off the main thread.
pub fn delete_legacy_keys(prefix: &str) -> Result<usize, String> {
    clean_with(prefix, list_services, delete_service)
}

#[cfg(test)]
mod tests {
    use super::*;
    use security_framework::passwords::{get_generic_password, set_generic_password};
    use std::cell::RefCell;

    #[test]
    fn only_the_prefix_and_its_children_are_under_it() {
        assert!(is_under("Lanterna/translation", "Lanterna/translation"));
        assert!(is_under("Lanterna/translation", "Lanterna/translation/openai/api.openai.com"));
        assert!(!is_under("Lanterna/translation", "Lanterna/translations"));
        assert!(!is_under("Lanterna/translation", "Lanterna"));
        assert!(!is_under("Lanterna/translation", "Other/Lanterna/translation"));
    }

    #[test]
    fn a_release_build_cleans_the_real_name_and_a_debug_build_only_a_test_one() {
        assert_eq!(legacy_prefix_for(false, |_| Some("Lanterna/test/x".into())), LEGACY_SERVICE);
        assert_eq!(legacy_prefix_for(true, |_| None), "");
        assert_eq!(legacy_prefix_for(true, |_| Some("Lanterna/translation".into())), "");
        assert_eq!(legacy_prefix_for(true, |_| Some(" Lanterna/test/run1 ".into())), "Lanterna/test/run1");
    }

    #[test]
    fn the_cleanup_deletes_the_exact_name_and_the_children_and_nothing_else() {
        let stored = vec![
            "Lanterna/translation".to_string(),
            "Lanterna/translation/openai/api.openai.com".to_string(),
            "Lanterna/translation/other/127.0.0.1:1234".to_string(),
            "Lanterna/translations".to_string(),
            "Another app".to_string(),
        ];
        let deleted = RefCell::new(Vec::new());
        let count = clean_with(
            "Lanterna/translation",
            || Ok(stored.clone()),
            |s| {
                deleted.borrow_mut().push(s.to_string());
                Ok(true)
            },
        );
        assert_eq!(count, Ok(3));
        assert_eq!(
            deleted.into_inner(),
            ["Lanterna/translation", "Lanterna/translation/openai/api.openai.com", "Lanterna/translation/other/127.0.0.1:1234"]
        );
    }

    #[test]
    fn an_empty_prefix_cleans_nothing_and_does_not_even_look() {
        let result = clean_with("", || panic!("must not list"), |_| panic!("must not delete"));
        assert_eq!(result, Ok(0));
    }

    #[test]
    fn a_failed_deletion_is_reported_after_the_others_were_tried() {
        let tried = RefCell::new(0);
        let result = clean_with(
            "Lanterna/test/a",
            || Ok(vec!["Lanterna/test/a/one".into(), "Lanterna/test/a/two".into(), "Lanterna/test/a/three".into()]),
            |s| {
                *tried.borrow_mut() += 1;
                if s.ends_with("two") { Err("denied".into()) } else { Ok(true) }
            },
        );
        assert_eq!(result, Err("denied".to_string()));
        assert_eq!(*tried.borrow(), 3);
        assert_eq!(clean_with("Lanterna/test/a", || Err("no keychain".into()), |_| Ok(true)), Err("no keychain".to_string()));
    }

    #[test]
    fn missing_entries_count_as_zero() {
        assert_eq!(clean_with("Lanterna/test/a", || Ok(vec!["Lanterna/test/a".into()]), |_| Ok(false)), Ok(0));
    }

    /// Touches the real login Keychain, with names under `Lanterna/test/` only.
    #[test]
    #[ignore = "uses the login Keychain; run by hand"]
    fn the_real_keychain_entries_under_a_test_prefix_are_removed() {
        let prefix = format!("Lanterna/test/keychain-{}", std::process::id());
        let child = format!("{prefix}/svc/host");
        let other = format!("{prefix}-kept");
        set_generic_password(&prefix, ACCOUNT, b"one").unwrap();
        set_generic_password(&child, ACCOUNT, b"two").unwrap();
        set_generic_password(&other, ACCOUNT, b"three").unwrap();
        assert_eq!(delete_legacy_keys(&prefix), Ok(2));
        assert!(get_generic_password(&prefix, ACCOUNT).is_err());
        assert!(get_generic_password(&child, ACCOUNT).is_err());
        assert_eq!(get_generic_password(&other, ACCOUNT).unwrap(), b"three");
        assert_eq!(delete_legacy_keys(&prefix), Ok(0));
        delete_generic_password(&other, ACCOUNT).unwrap();
    }
}
