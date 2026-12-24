use super::*;

#[test]
fn the_engine_of_the_models_folder_is_used_and_downloaded_when_it_is_missing_or_old() {
    let dir = tempfile::tempdir().unwrap();
    let component = super::super::catalog::whisper_runtime().unwrap();
    let resolve = || resolve_runtime_here(dir.path(), RuntimeKind::Whisper);
    assert_eq!(resolve(), Resolution::Download(component));
    let exe = component.main_file(dir.path());
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, b"exe").unwrap();
    let found = Resolution::Found(Engine { exe, gpu: true });
    assert_eq!(resolve(), found);
    // Found once, it has the record of its archive; the engine of another archive is out of date.
    let stamp = component
        .install_dir(dir.path())
        .join(Component::STAMP_FILE);
    assert_eq!(std::fs::read_to_string(&stamp).unwrap(), component.sha256);
    std::fs::write(&stamp, "another").unwrap();
    assert_eq!(resolve(), Resolution::Download(component));
}
