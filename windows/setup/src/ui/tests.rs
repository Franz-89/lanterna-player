use super::*;

#[test]
fn setup_and_uninstall_share_the_app_language_precedence() {
    let windows = ["ja-JP".into()];
    assert_eq!(
        interface_language(Some("ru"), Some("italian"), Some("de"), &windows),
        Lang::Ru
    );
    assert_eq!(
        interface_language(Some("invalid"), Some("italian"), Some("de"), &windows),
        Lang::It
    );
    assert_eq!(
        interface_language(None, None, Some("de"), &windows),
        Lang::De
    );
    assert_eq!(interface_language(None, None, None, &windows), Lang::Ja);
    assert_eq!(interface_language(None, None, None, &[]), Lang::En);
}
