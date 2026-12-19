use super::*;
use security_framework::passwords::{get_generic_password, set_generic_password};
use std::cell::RefCell;

#[test]
fn only_the_prefix_and_its_children_are_under_it() {
    assert!(is_under("Lanterna/translation", "Lanterna/translation"));
    assert!(is_under(
        "Lanterna/translation",
        "Lanterna/translation/openai/api.openai.com"
    ));
    assert!(!is_under("Lanterna/translation", "Lanterna/translations"));
    assert!(!is_under("Lanterna/translation", "Lanterna"));
    assert!(!is_under(
        "Lanterna/translation",
        "Other/Lanterna/translation"
    ));
}

#[test]
fn a_release_build_cleans_the_real_name_and_a_debug_build_only_a_test_one() {
    assert_eq!(
        legacy_prefix_for(false, |_| Some("Lanterna/test/x".into())),
        LEGACY_SERVICE
    );
    assert_eq!(legacy_prefix_for(true, |_| None), "");
    assert_eq!(
        legacy_prefix_for(true, |_| Some("Lanterna/translation".into())),
        ""
    );
    assert_eq!(
        legacy_prefix_for(true, |_| Some(" Lanterna/test/run1 ".into())),
        "Lanterna/test/run1"
    );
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
        [
            "Lanterna/translation",
            "Lanterna/translation/openai/api.openai.com",
            "Lanterna/translation/other/127.0.0.1:1234"
        ]
    );
}

#[test]
fn an_empty_prefix_cleans_nothing_and_does_not_even_look() {
    let result = clean_with(
        "",
        || panic!("must not list"),
        |_| panic!("must not delete"),
    );
    assert_eq!(result, Ok(0));
}

#[test]
fn a_failed_deletion_is_reported_after_the_others_were_tried() {
    let tried = RefCell::new(0);
    let result = clean_with(
        "Lanterna/test/a",
        || {
            Ok(vec![
                "Lanterna/test/a/one".into(),
                "Lanterna/test/a/two".into(),
                "Lanterna/test/a/three".into(),
            ])
        },
        |s| {
            *tried.borrow_mut() += 1;
            if s.ends_with("two") {
                Err("denied".into())
            } else {
                Ok(true)
            }
        },
    );
    assert_eq!(result, Err("denied".to_string()));
    assert_eq!(*tried.borrow(), 3);
    assert_eq!(
        clean_with(
            "Lanterna/test/a",
            || Err("no keychain".into()),
            |_| Ok(true)
        ),
        Err("no keychain".to_string())
    );
}

#[test]
fn missing_entries_count_as_zero() {
    assert_eq!(
        clean_with(
            "Lanterna/test/a",
            || Ok(vec!["Lanterna/test/a".into()]),
            |_| Ok(false)
        ),
        Ok(0)
    );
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
