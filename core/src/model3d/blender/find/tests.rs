use super::*;

#[test]
fn a_command_line_gives_the_program_it_starts() {
    assert_eq!(
        program_of_command(
            r#""C:\Program Files\Blender Foundation\Blender 5.3\blender-launcher.exe" "%1""#
        ),
        Some(PathBuf::from(
            r"C:\Program Files\Blender Foundation\Blender 5.3\blender-launcher.exe"
        ))
    );
    assert_eq!(
        program_of_command(r"C:\blender\blender.exe %1"),
        Some(PathBuf::from(r"C:\blender\blender.exe"))
    );
    assert_eq!(program_of_command("   "), None);
    assert_eq!(program_of_command(r#""" x"#), None);
}

#[test]
fn installed_versions_are_listed_from_the_highest() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "Blender 4.2",
        "Blender 5.3",
        "Blender 4.10",
        "Other",
        "Blender x",
    ] {
        std::fs::create_dir(dir.path().join(name)).unwrap();
    }
    let found = highest_first(dir.path());
    let names: Vec<String> = found
        .iter()
        .map(|p| {
            p.parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(names, ["Blender 5.3", "Blender 4.10", "Blender 4.2"]);
    assert!(highest_first(&dir.path().join("none")).is_empty());
}

#[test]
fn the_version_is_read_from_the_folder_beside_the_program() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("5.3")).unwrap();
    std::fs::create_dir(dir.path().join("4.2")).unwrap();
    std::fs::create_dir(dir.path().join("config")).unwrap();
    let program = dir.path().join("blender.exe");
    std::fs::write(&program, b"x").unwrap();
    assert_eq!(version_of(&program), Some((5, 3)));
}

#[test]
fn the_version_is_read_from_the_resources_of_a_macos_bundle() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Contents/MacOS")).unwrap();
    std::fs::create_dir_all(dir.path().join("Contents/Resources/4.5")).unwrap();
    let program = dir.path().join("Contents/MacOS/Blender");
    std::fs::write(&program, b"x").unwrap();
    assert_eq!(version_of(&program), Some((4, 5)));
}

#[test]
fn the_user_folders_are_all_inside_the_given_one() {
    let home = Path::new("home");
    let folders = user_folders(home);
    assert!(folders.len() >= 4);
    for (name, folder) in folders {
        assert!(name.to_string_lossy().starts_with("BLENDER_USER_"));
        assert!(folder.starts_with(home));
    }
}

#[test]
fn only_applications_of_the_applications_folders_are_started() {
    let home = Path::new("/Users/me");
    for ok in [
        "/Applications/Blender.app",
        "/Applications/Blender/Blender.app",
        "/Users/me/Applications/Blender.app",
        "/Users/me/Applications/3D/Blender 4.2.app",
    ] {
        assert!(in_applications_folder(Path::new(ok), Some(home)), "{ok}");
    }
    for bad in [
        "/Applications",
        "/Applications/a/b/Blender.app",
        "/Users/me/Downloads/Blender.app",
        "/Users/me/Downloads/models/Blender.app",
        "/Users/other/Applications/Blender.app",
        "/Volumes/Disk/Applications/Blender.app",
        "/Applications/../tmp/Blender.app",
        "/tmp/Applications/Blender.app",
        "Applications/Blender.app",
    ] {
        assert!(!in_applications_folder(Path::new(bad), Some(home)), "{bad}");
    }
    assert!(!in_applications_folder(
        Path::new("/Users/me/Applications/Blender.app"),
        None
    ));
}
