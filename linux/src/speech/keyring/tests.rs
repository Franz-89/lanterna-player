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
