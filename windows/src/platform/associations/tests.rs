use super::*;

#[test]
fn never_writes_the_installer_language_value() {
    for &lang in Lang::ALL {
        for (path, values) in association_values(lang) {
            assert_ne!(
                path, "Software\\Lanterna",
                "the app key must stay untouched"
            );
            assert!(values.iter().all(|(name, _)| *name != "Language"));
        }
    }
}
