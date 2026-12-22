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

#[test]
fn every_file_class_is_refreshed_with_the_language() {
    for &lang in Lang::ALL {
        let values = association_values(lang);
        for class in [VIDEO_CLASS, AUDIO_CLASS, IMAGE_CLASS, MODEL_CLASS] {
            let (_, names) = values.iter().find(|(path, _)| *path == class).unwrap();
            assert!(names.iter().any(|(name, _)| *name == "FriendlyTypeName"));
        }
    }
}
