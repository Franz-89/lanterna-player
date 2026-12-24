use super::*;

#[test]
fn a_debug_profile_keeps_the_folders_inside_it() {
    let data = Path::new("C:/profile");
    let normal = resolve_dirs(data, false, None);
    assert_eq!(normal.models, lanterna_core::speech::default_models_dir());
    assert_eq!(
        normal.subtitles,
        lanterna_core::speech::default_subtitles_dir()
    );
    let profile = resolve_dirs(data, true, None);
    assert_eq!(
        (profile.models, profile.subtitles),
        (data.join("models"), data.join("subtitles"))
    );
    let custom = resolve_dirs(data, true, Some("D:/models".into()));
    assert_eq!(custom.models, Path::new("D:/models"));
    assert_eq!(custom.subtitles, data.join("subtitles"));
}
