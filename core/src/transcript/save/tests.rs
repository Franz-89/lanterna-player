use std::path::Path;

use super::*;

fn lines() -> Vec<Line> {
    vec![
        Line {
            start: 0.0,
            end: 1.5,
            text: "Buongiorno.".into(),
            translation: Some("Good morning.".into()),
        },
        Line {
            start: 2.0,
            end: 3.0,
            text: "Perché?".into(),
            translation: None,
        },
    ]
}

/// The names in `dir`, to see that no temporary file is left.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_extension_picks_the_format() {
    for srt in ["a.srt", "a.SRT", "a.Srt", "dir.txt/a.b.srt"] {
        assert_eq!(format_of(Path::new(srt)), Format::Srt, "{srt}");
    }
    for txt in [
        "a.txt",
        "a",
        "a.srt.txt",
        "a.vtt",
        "srt",
        ".srt",
        "a.srtx",
        "",
    ] {
        assert_eq!(format_of(Path::new(txt)), Format::Txt, "{txt}");
    }
}

#[test]
fn the_suggested_name_is_that_of_the_audio_file() {
    let name = |media: &str, format| suggested_name(Path::new(media), format);
    assert_eq!(name("music/Interview.mp3", Format::Txt), "Interview.txt");
    assert_eq!(name("music/Interview.mp3", Format::Srt), "Interview.srt");
    assert_eq!(name("Part 1.final.m4a", Format::Txt), "Part 1.final.txt");
    assert_eq!(name("Interview", Format::Txt), "Interview.txt");
    let long = "A rather long name of a recorded interview, the second one of that week.flac";
    assert_eq!(name(long, Format::Srt), long.replace(".flac", ".srt"));
}

#[test]
fn the_suggested_name_is_valid_on_every_system() {
    let name = |media: &str| suggested_name(Path::new(media), Format::Txt);
    assert_eq!(name("ab: \"b\" <c>|d?*.mp3"), "ab_ _b_ _c__d__.txt");
    assert_eq!(name("tab\there.mp3"), "tab_here.txt");
    assert_eq!(name(".hidden.mp3"), "hidden.txt");
    assert_eq!(name(" spaced . .mp3"), "spaced.txt");
    // Names Windows keeps for its devices, with or without an extension.
    for reserved in [
        "CON",
        "prn",
        "Aux",
        "NUL",
        "com1",
        "LPT9",
        "con.backup",
        "nul .x",
        "com0",
        "LPT0",
        "com¹",
        "COM²",
        "com³",
        "LPT¹",
        "lpt²",
        "LPT³",
        "conin$",
        "CONOUT$",
    ] {
        assert_eq!(
            name(&format!("{reserved}.mp3")),
            format!("_{reserved}.txt"),
            "{reserved}"
        );
    }
    assert_eq!(name("console.mp3"), "console.txt");
    assert_eq!(name("com10.mp3"), "com10.txt");
    // Nothing to take a name from.
    for none in ["", "/", "..", "music/..", "...mp3"] {
        assert_eq!(name(none), "Lanterna.txt", "{none:?}");
    }
}

#[test]
fn a_very_long_suggested_name_can_still_be_saved() {
    for c in ["a", "è", "語", "🎵"] {
        let media = format!("{}.mp3", c.repeat(300));
        let name = suggested_name(Path::new(&media), Format::Srt);
        assert!(name.starts_with(c) && name.ends_with(".srt"), "{name}");
        // Room for the temporary file of the write within the 255 of the file systems.
        assert!(name.len() <= 204, "{}", name.len());
        let dir = tempfile::tempdir().unwrap();
        save(&dir.path().join(&name), &lines(), false).unwrap();
        assert_eq!(names(dir.path()), [name]);
    }
}

#[test]
fn the_underscore_of_a_device_name_is_inside_the_limit() {
    let media = format!("con.{}.mp3", "a".repeat(300));
    let name = suggested_name(Path::new(&media), Format::Txt);
    assert!(name.starts_with("_con.a"), "{name}");
    assert_eq!(name.len(), 204);
}

#[test]
fn the_file_holds_the_text_of_its_format() {
    let dir = tempfile::tempdir().unwrap();
    for translations in [false, true] {
        let txt = dir.path().join("a.txt");
        save(&txt, &lines(), translations).unwrap();
        // Byte for byte: UTF-8 with no mark at the start.
        assert_eq!(
            std::fs::read(&txt).unwrap(),
            to_txt(&lines(), translations).into_bytes()
        );
        let srt = dir.path().join("a.SRT");
        save(&srt, &lines(), translations).unwrap();
        assert_eq!(
            std::fs::read(&srt).unwrap(),
            to_srt(&lines(), translations).into_bytes()
        );
        std::fs::remove_file(srt).unwrap();
    }
    assert_eq!(names(dir.path()), ["a.txt"]);
}

#[test]
fn saving_replaces_the_old_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(
        &path,
        "an old and much longer text than the new one\n".repeat(20),
    )
    .unwrap();
    save(&path, &lines(), false).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "Buongiorno.\nPerché?\n"
    );
    assert_eq!(names(dir.path()), ["a.txt"]);
}

/// The target cannot be replaced because it is a folder.
#[test]
fn a_save_over_a_folder_fails_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("kept"), "kept").unwrap();
    assert!(save(&path, &lines(), false).is_err());
    assert_eq!(names(dir.path()), ["a.txt"]);
    assert_eq!(names(&path), ["kept"]);
}

/// Another program holds the file without letting it be replaced, or the file is read-only.
#[cfg(windows)]
#[test]
fn a_failed_save_leaves_the_old_file() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "old").unwrap();
    let left_alone = || {
        assert!(save(&path, &lines(), false).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
        assert_eq!(names(dir.path()), ["a.txt"]);
    };
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    // The held file cannot be read back either: only the failure and what is left are seen now.
    assert!(save(&path, &lines(), false).is_err());
    assert_eq!(names(dir.path()), ["a.txt"]);
    drop(held);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");

    let read_only = |on| {
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(on);
        std::fs::set_permissions(&path, permissions).unwrap();
    };
    read_only(true);
    left_alone();
    read_only(false);
}

/// A folder that cannot be written.
#[cfg(unix)]
#[test]
fn a_failed_save_leaves_the_old_file() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "old").unwrap();
    let mode = |mode| {
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o555);
    // The administrator writes anywhere: nothing to check then.
    let protected = std::fs::File::create(dir.path().join("probe")).is_err();
    let saved = save(&path, &lines(), false);
    mode(0o755);
    if protected {
        assert!(saved.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
        assert_eq!(names(dir.path()), ["a.txt"]);
    }
}

#[test]
fn a_save_in_place_writes_the_same_text_and_no_other_file() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.txt", "a.srt"] {
        let (atomic, direct) = (dir.path().join("atomic"), dir.path().join("direct"));
        std::fs::create_dir_all(&atomic).unwrap();
        std::fs::create_dir_all(&direct).unwrap();
        save(&atomic.join(name), &lines(), true).unwrap();
        std::fs::write(
            direct.join(name),
            "older and much longer than what follows ".repeat(20),
        )
        .unwrap();
        save_in_place(&direct.join(name), &lines(), true).unwrap();
        assert_eq!(
            std::fs::read(atomic.join(name)).unwrap(),
            std::fs::read(direct.join(name)).unwrap()
        );
    }
    assert_eq!(names(&dir.path().join("direct")), ["a.srt", "a.txt"]);
}
