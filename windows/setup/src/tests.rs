use super::fs_ops::Scratch;
use super::options::PreviousChoices;
use super::options::choose_silent;
use super::ownership::Owned;
use super::registry::INNO_KEY;
use super::registry::PRODUCT_KEY;
use super::registry::Removal;
use super::registry::UNINSTALL_KEY;
use super::registry::Value;
use lanterna_core::media::formats::{
    AUDIO_EXTENSIONS, IMAGE_EXTENSIONS, MODEL_EXTENSIONS, VIDEO_EXTENSIONS,
};
use lanterna_kit::strings::{Key, Lang, text_in};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use windows::Win32::System::Registry::{REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE};

use super::*;
use crate::registry::Entry;
use std::path::PathBuf;

const INNO: &str = include_str!("../testdata/inno-registry.txt");
const FIXTURE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/fixture.payload"));

#[test]
fn cancelling_at_finishing_is_too_late_for_the_file_swap() {
    let scratch = Scratch::new(&std::env::temp_dir(), "LanternaSetupTest-finishing-").unwrap();
    let engine = Engine::for_environment(Some(scratch.path()), None).unwrap();
    let cancel = engine.cancel_handle();
    let result = engine.install_with_progress(FIXTURE, &InstallOptions::default(), &mut |event| {
        if event == Progress::Finishing {
            assert!(
                !cancel.request(),
                "a cancellation after the commit must be refused"
            );
        }
    });
    // Finishing is announced after the last cancellation check: the swap runs to the end.
    assert!(result.is_ok(), "{result:?}");
    assert!(engine.paths().install_dir.exists());
    // The sandbox registry subtree must not outlive the test.
    engine.registry.clear_sandbox().unwrap();
    // The installation moved the process into the sandbox, and Windows keeps the folder it is in.
    std::env::set_current_dir(std::env::temp_dir()).unwrap();
    fs::remove_dir_all(scratch.path()).unwrap();
}

#[test]
fn a_cancellation_and_the_commit_exclude_each_other() {
    let handle = CancelHandle::default();
    assert!(handle.request());
    assert!(
        handle.request(),
        "asking again keeps the accepted cancellation"
    );
    let committed = CancelHandle::default();
    assert!(committed.commit());
    assert!(!committed.request(), "too late once committed");
    assert!(committed.is_committed());
    assert!(
        !handle.commit(),
        "a commit after an accepted cancellation fails"
    );
    assert!(!handle.is_committed());
}
#[test]
fn command_line_accepts_inno_flags() {
    let parse = |args: &[&str]| cli::parse(args.iter().map(OsString::from));
    let args = parse(&[
        "/vErYsIlEnT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/SP-",
        "/LANG=pt-BR",
        r"/LOG=C:\some folder\install.log",
        r"/DIR=C:\some folder\Lanterna",
        "/UNKNOWN",
        "/UNRECOGNIZED=anything",
    ])
    .unwrap();
    assert!(args.silent);
    assert_eq!(args.language.as_deref(), Some("pt-BR"));
    assert_eq!(
        args.log.as_deref(),
        Some(Path::new(r"C:\some folder\install.log"))
    );
    assert_eq!(
        args.dir.as_deref(),
        Some(Path::new(r"C:\some folder\Lanterna"))
    );
    assert!(parse(&["/SILENT", "/LOG"]).unwrap().silent);
    assert_eq!(parse(&["/LOG"]).unwrap().log, None);
    assert_eq!(parse(&[]).unwrap(), cli::Args::default());
    assert!(parse(&["/DIR="]).is_err());
    assert!(parse(&["/LANG"]).is_err());
}

#[test]
fn test_root_switches_every_location_to_the_sandbox() {
    let parse = |args: &[&str]| cli::parse(args.iter().map(OsString::from)).unwrap();
    assert_eq!(
        parse(&["--test-root", r"C:\sandbox", "/VERYSILENT"])
            .test_root
            .as_deref(),
        Some(Path::new(r"C:\sandbox"))
    );
    assert_eq!(
        parse(&[r"--test-root=C:\sandbox"]).test_root.as_deref(),
        Some(Path::new(r"C:\sandbox"))
    );
    assert!(parse(&["/VERYSILENT"]).test_root.is_none());
    assert!(cli::parse(["--test-root"].map(OsString::from)).is_err());

    let scratch = Scratch::new(&std::env::temp_dir(), "LanternaSetupTest-env-").unwrap();
    let env = Environment::test(scratch.path()).unwrap();
    let root = std::path::absolute(scratch.path()).unwrap();
    let paths = &env.paths;
    for dir in [
        &paths.install_dir,
        &paths.start_menu_dir,
        &paths.desktop_dir,
        &paths.roaming_data_dir,
        &paths.local_data_dir,
        &paths.settings_dir,
        &paths.temp_dir,
    ] {
        assert!(
            dir.starts_with(&root),
            "{} escapes the test root",
            dir.display()
        );
    }
    assert!(!env.registry.is_production());
    // The same root reuses its registry sandbox, so a later uninstall run finds the install.
    let again = Environment::test(scratch.path()).unwrap();
    env.registry
        .set(&Entry {
            key: "Software\\Probe".into(),
            name: "x".into(),
            value: Value::Dword(7),
        })
        .unwrap();
    assert_eq!(
        again.registry.get("Software\\Probe", "x").unwrap(),
        Some(Value::Dword(7))
    );
    env.registry.clear_sandbox().unwrap();
    assert!(
        Environment::test(scratch.path())
            .unwrap()
            .with_install_dir(Some(std::env::temp_dir().join("elsewhere")))
            .is_err()
    );
}

#[test]
fn silent_defaults_and_preservation() {
    let windows = |codes: &[&str]| codes.iter().map(ToString::to_string).collect::<Vec<_>>();
    for (tags, expected) in [
        (&["it-IT"][..], "it"),
        (&["pt-PT"], "pt-BR"),
        (&["zh-CN"], "zh-Hans"),
        (&["nl-NL", "fr-CA"], "fr"),
        (&["zh-Hant-HK"], "en"),
        (&[], "en"),
    ] {
        let options = choose_silent(PreviousChoices::default(), None, &windows(tags));
        assert_eq!(options.install.language, expected);
        assert_eq!(options.association_language, expected);
        assert!(options.install.auto_update);
        assert!(!options.install.desktop_shortcut);
    }
    let previous = PreviousChoices {
        desktop: true,
        auto_update: Some(false),
        registry_language: Some("it".into()),
        app_language: Some("zh-Hans-CN".into()),
    };
    let options = choose_silent(previous, Some("english"), &windows(&["fr-FR"]));
    assert!(!options.install.auto_update);
    assert!(options.install.desktop_shortcut);
    assert_eq!(options.install.language, "it");
    assert_eq!(options.association_language, "zh-Hans");
    let previous = PreviousChoices {
        app_language: Some("xx".into()),
        registry_language: Some("es".into()),
        ..PreviousChoices::default()
    };
    assert_eq!(
        choose_silent(previous, None, &windows(&["de-DE"])).association_language,
        "es"
    );
    let previous = PreviousChoices {
        registry_language: Some("zz".into()),
        ..PreviousChoices::default()
    };
    let options = choose_silent(previous, None, &windows(&["ja-JP"]));
    assert_eq!(options.install.language, "zz");
    assert_eq!(options.association_language, "ja");
    assert_eq!(
        choose_silent(PreviousChoices::default(), Some("italian"), &[])
            .install
            .language,
        "it"
    );
}

#[test]
fn pack_round_trip_and_reject_corruption() {
    let scratch = Scratch::new(&std::env::temp_dir(), "LanternaSetupTest-payload-").unwrap();
    let source = scratch.path().join("input");
    let nested = source.join("licenses").join("más");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("license.txt"), b"abc").unwrap();
    fs::write(source.join("empty.dat"), b"").unwrap();
    fs::write(source.join("ffmpeg.exe"), b"future payload file").unwrap();
    let out = scratch.path().join("test.payload");
    let manifest = payload::pack(&source, &out, "1.2.3").unwrap();
    assert_eq!(manifest.files.len(), 3);
    let known = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(manifest.files[2].sha256, known);
    let bytes = fs::read(&out).unwrap();
    let stage = Scratch::new(scratch.path(), "extract-").unwrap();
    assert_eq!(
        payload::extract(bytes.as_slice(), stage.path()).unwrap(),
        manifest
    );
    for entry in &manifest.files {
        assert_eq!(
            fs::read(source.join(&entry.path)).unwrap(),
            fs::read(stage.path().join(&entry.path)).unwrap()
        );
    }
    let mut bad_hash = bytes.clone();
    let index = bad_hash
        .windows(known.len())
        .position(|slice| slice == known.as_bytes())
        .unwrap();
    bad_hash[index] = b'0';
    assert!(extract_error(scratch.path(), &bad_hash).contains("SHA-256 mismatch"));
    assert!(!extract_error(scratch.path(), &bytes[..bytes.len() - 3]).is_empty());
    let mut trailing = bytes;
    trailing.push(0);
    assert!(extract_error(scratch.path(), &trailing).contains("trailing data"));
}

#[test]
fn payload_rejects_windows_aliases_and_traversal() {
    let scratch = Scratch::new(&std::env::temp_dir(), "LanternaSetupTest-paths-").unwrap();
    let old = b"lanterna.exe";
    let at = FIXTURE
        .windows(old.len())
        .position(|bytes| bytes == old)
        .unwrap();
    for path in [
        b"../test1.exe",
        b"COM1.abc.exe",
        b"test:abc.exe",
        b"test.exe    ",
        b"/foo/bar.exe",
    ] {
        let mut bytes = FIXTURE.to_vec();
        bytes[at..at + path.len()].copy_from_slice(path);
        assert!(extract_error(scratch.path(), &bytes).contains("invalid payload path"));
    }
    assert!(!scratch.path().join("test1.exe").exists());
}

fn extract_error(root: &Path, bytes: &[u8]) -> String {
    let stage = Scratch::new(root, "bad-").unwrap();
    payload::extract(bytes, stage.path())
        .unwrap_err()
        .to_string()
}

fn inno_registry() -> impl Iterator<Item = &'static str> {
    INNO.lines()
        .skip_while(|line| *line != "[Registry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| line.starts_with("Root: HKA;"))
}

fn field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (_, part) = line.split_once(&format!("{name}: "))?;
    let text = part.split(';').next().unwrap();
    Some(
        text.strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .unwrap_or(text),
    )
}

fn expand(text: &str, dir: &Path, options: &InstallOptions) -> String {
    text.replace("\"\"", "\"")
        .replace("{#ProgID}", "Lanterna.VideoFile")
        .replace("{#AudioProgID}", "Lanterna.AudioFile")
        .replace("{#AppExe}", "lanterna.exe")
        .replace("{#AppName}", "Lanterna")
        .replace("{app}", &dir.display().to_string())
        .replace("{cm:FileTypeName}", &options.file_type_video)
        .replace("{cm:AudioFileTypeName}", &options.file_type_audio)
        .replace("{cm:AppDescription}", &options.app_description)
}

#[test]
fn registry_plan_matches_inno_and_uninstall_metadata() {
    let dir = Path::new(r"C:\Users\Test with spaces\Lanterna");
    let options = InstallOptions {
        auto_update: false,
        language: "ja".into(),
        file_type_video: "Video".into(),
        file_type_audio: "Audio".into(),
        file_type_image: "Image".into(),
        file_type_image_360: "Image 360".into(),
        file_type_model: "Model".into(),
        app_description: "Player".into(),
        ..InstallOptions::default()
    };
    let mut expected = BTreeSet::new();
    for line in inno_registry() {
        let Some(name) = field(line, "ValueName") else {
            continue;
        };
        if field(line, "Tasks") == Some("autoupdate") {
            continue;
        }
        let key = expand(field(line, "Subkey").unwrap(), dir, &options);
        let mut data = expand(field(line, "ValueData").unwrap(), dir, &options);
        if key.ends_with(r"\DefaultIcon") {
            // The new engine quotes icon paths as specified for paths that may contain commas.
            let (exe, index) = data.rsplit_once(',').unwrap();
            data = format!(r#""{exe}",{index}"#);
            // File types have their own icons, by resource id in lanterna.exe.
            let id = if key.contains("Lanterna.VideoFile") {
                "-2"
            } else if key.contains("Lanterna.AudioFile") {
                "-3"
            } else {
                "0"
            };
            data = format!("{},{id}", data.rsplit_once(',').unwrap().0);
        }
        let value = match field(line, "ValueType").unwrap() {
            "string" => Value::String(data),
            "dword" => Value::Dword(data.parse().unwrap()),
            kind => panic!("unexpected Inno registry type {kind}"),
        };
        assert!(expected.insert(Entry {
            key,
            name: expand(name, dir, &options),
            value
        }));
    }
    expected.insert(Entry {
        key: PRODUCT_KEY.into(),
        name: "Language".into(),
        value: Value::String("ja".into()),
    });
    // The 360 containers have their own ProgID, with the video ProgID's open command and verbs.
    let video_class = r"Software\Classes\Lanterna.VideoFile";
    let class_360 = r"Software\Classes\Lanterna.Video360File";
    let mut moved = BTreeSet::new();
    for entry in expected.clone() {
        let is_360_ext = |ext: &str| {
            entry.key == format!(r"Software\Classes\{ext}\OpenWithProgids")
                || (entry.key == r"Software\Lanterna\Capabilities\FileAssociations"
                    && entry.name == ext)
        };
        if entry.key.starts_with(video_class) {
            let mut copy = entry.clone();
            copy.key = copy.key.replace(video_class, class_360);
            if copy.key.ends_with(r"\DefaultIcon") {
                copy.value = Value::String(format!(r#""{}\lanterna.exe",-4"#, dir.display()));
            } else if copy.key == class_360 {
                copy.value = Value::String(options.file_type_video_360.clone());
            }
            moved.insert((entry, copy));
        } else if is_360_ext(".insv") || is_360_ext(".osv") {
            let mut copy = entry.clone();
            if entry.name == "Lanterna.VideoFile" {
                copy.name = "Lanterna.Video360File".into();
            } else {
                copy.value = Value::String("Lanterna.Video360File".into());
            }
            moved.insert((entry, copy));
        }
    }
    for (old, new) in moved {
        let is_class = old.key.starts_with(video_class);
        if !is_class {
            expected.remove(&old);
        }
        expected.insert(new);
    }
    // The picture and 3D model classes are newer than the frozen Inno script, so its entries are listed here.
    let string = |key: String, name: &str, data: &str| Entry {
        key,
        name: name.into(),
        value: Value::String(data.into()),
    };
    let command = format!(r#""{}\lanterna.exe" "%1""#, dir.display());
    let pictures: Vec<&str> = IMAGE_EXTENSIONS
        .iter()
        .copied()
        .filter(|ext| *ext != "insp")
        .collect();
    let newer = [
        ("Lanterna.ImageFile", "Image", &pictures[..], 5),
        ("Lanterna.Image360File", "Image 360", &["insp"][..], 7),
        ("Lanterna.ModelFile", "Model", MODEL_EXTENSIONS, 6),
    ];
    for (id, label, extensions, icon_id) in newer {
        let icon = format!(r#""{}\lanterna.exe",-{icon_id}"#, dir.display());
        let class = &format!(r"Software\Classes\{id}");
        for (key, name, data) in [
            (class, "", label),
            (class, "FriendlyTypeName", label),
            (&format!(r"{class}\DefaultIcon"), "", &icon),
            (
                &format!(r"{class}\shell\open"),
                "FriendlyAppName",
                "Lanterna",
            ),
            (&format!(r"{class}\shell\open\command"), "", &command),
        ] {
            assert!(expected.insert(string(key.into(), name, data)));
        }
        for ext in extensions {
            let open_with = format!(r"Software\Classes\.{ext}\OpenWithProgids");
            let supported = r"Software\Classes\Applications\lanterna.exe\SupportedTypes";
            let associations = r"Software\Lanterna\Capabilities\FileAssociations";
            assert!(expected.insert(string(open_with, id, "")));
            assert!(expected.insert(string(supported.into(), &format!(".{ext}"), "")));
            // Files another program edits (pictures, Blender files) are only in "Open with", not on the Default apps page.
            if !registry::OPEN_WITH_ONLY_EXTENSIONS.contains(ext) {
                let entry = string(associations.into(), &format!(".{ext}"), id);
                assert!(expected.insert(entry));
            }
        }
    }
    let uninstall = format!(r#""{}\lanterna-uninstall.exe""#, dir.display());
    for (name, value) in [
        ("DisplayName", Value::String("Lanterna".into())),
        ("DisplayVersion", Value::String("1.2.3".into())),
        ("Publisher", Value::String("Lanterna".into())),
        (
            "DisplayIcon",
            Value::String(format!(r#""{}\lanterna.exe",0"#, dir.display())),
        ),
        ("InstallLocation", Value::String(dir.display().to_string())),
        ("UninstallString", Value::String(uninstall.clone())),
        (
            "QuietUninstallString",
            Value::String(format!("{uninstall} /VERYSILENT")),
        ),
        ("EstimatedSize", Value::Dword(43)),
        ("NoModify", Value::Dword(1)),
        ("NoRepair", Value::Dword(1)),
    ] {
        expected.insert(Entry {
            key: UNINSTALL_KEY.into(),
            name: name.into(),
            value,
        });
    }
    let actual = registry::install_plan(dir, &options, "1.2.3", 43);
    assert_eq!(actual.len(), expected.len());
    let actual = actual.into_iter().collect::<BTreeSet<_>>();
    assert_eq!(
        actual.difference(&expected).collect::<Vec<_>>(),
        Vec::<&Entry>::new(),
        "extra"
    );
    assert_eq!(
        expected.difference(&actual).collect::<Vec<_>>(),
        Vec::<&Entry>::new(),
        "missing"
    );
}

#[test]
fn the_360_containers_move_from_the_video_progid_to_their_own() {
    let dir = Path::new(r"C:\Test\Lanterna");
    let plan = registry::install_plan(dir, &InstallOptions::default(), "1.0.0", 1);
    for ext in ["insv", "osv"] {
        let key = format!(r"Software\Classes\.{ext}\OpenWithProgids");
        let names: Vec<_> = plan
            .iter()
            .filter(|e| e.key == key)
            .map(|e| &*e.name)
            .collect();
        assert_eq!(names, ["Lanterna.Video360File"]);
        assert!(
            registry::stale_values().contains(&Removal::Value(key, "Lanterna.VideoFile".into()))
        );
    }
    let icon = |class: &str| {
        plan.iter()
            .find(|e| e.key == format!(r"Software\Classes\{class}\DefaultIcon"))
            .map(|e| e.value.clone())
    };
    let exe = dir.join("lanterna.exe").display().to_string();
    assert_eq!(
        icon("Lanterna.VideoFile"),
        Some(Value::String(format!(r#""{exe}",-2"#)))
    );
    assert_eq!(
        icon("Lanterna.AudioFile"),
        Some(Value::String(format!(r#""{exe}",-3"#)))
    );
    assert_eq!(
        icon("Lanterna.Video360File"),
        Some(Value::String(format!(r#""{exe}",-4"#)))
    );
    assert_eq!(
        icon("Lanterna.ImageFile"),
        Some(Value::String(format!(r#""{exe}",-5"#)))
    );
    assert_eq!(
        icon("Lanterna.ModelFile"),
        Some(Value::String(format!(r#""{exe}",-6"#)))
    );
    assert_eq!(
        icon("Lanterna.Image360File"),
        Some(Value::String(format!(r#""{exe}",-7"#)))
    );
    let insp = r"Software\Classes\.insp\OpenWithProgids";
    let names: Vec<_> = plan
        .iter()
        .filter(|e| e.key == insp)
        .map(|e| &*e.name)
        .collect();
    assert_eq!(names, ["Lanterna.Image360File"]);
    assert!(
        registry::stale_values()
            .contains(&Removal::Value(insp.into(), "Lanterna.ImageFile".into()))
    );
}

#[test]
fn uninstall_plan_matches_inno_ownership_flags() {
    let options = InstallOptions::default();
    let dir = Path::new(r"C:\Test\Lanterna");
    let mut expected = BTreeSet::new();
    for line in inno_registry() {
        let key = expand(field(line, "Subkey").unwrap(), dir, &options);
        let removal = match field(line, "Flags") {
            Some("uninsdeletevalue") => Removal::Value(
                key,
                expand(field(line, "ValueName").unwrap(), dir, &options),
            ),
            Some("uninsdeletekey") => Removal::Tree(key),
            Some("uninsdeletekeyifempty") => Removal::EmptyKey(key),
            _ => continue,
        };
        expected.insert(removal);
    }
    // The 360 containers list their own ProgID instead of the video one.
    for ext in ["insv", "osv"] {
        let key = format!(r"Software\Classes\.{ext}\OpenWithProgids");
        assert!(expected.remove(&Removal::Value(key.clone(), "Lanterna.VideoFile".into())));
        expected.insert(Removal::Value(key, "Lanterna.Video360File".into()));
    }
    expected.insert(Removal::Tree(
        r"Software\Classes\Lanterna.Video360File".into(),
    ));
    expected.insert(Removal::Value(PRODUCT_KEY.into(), "Language".into()));
    expected.insert(Removal::Tree(UNINSTALL_KEY.into()));
    let pictures: Vec<&str> = IMAGE_EXTENSIONS
        .iter()
        .copied()
        .filter(|ext| *ext != "insp")
        .collect();
    for (id, extensions) in [
        ("Lanterna.ImageFile", &pictures[..]),
        ("Lanterna.Image360File", &["insp"][..]),
        ("Lanterna.ModelFile", MODEL_EXTENSIONS),
    ] {
        expected.insert(Removal::Tree(format!(r"Software\Classes\{id}")));
        for ext in extensions {
            expected.insert(Removal::Value(
                format!(r"Software\Classes\.{ext}\OpenWithProgids"),
                id.into(),
            ));
        }
    }
    let mut actual = registry::uninstall_plan();
    // Beyond Inno's rules: the empty extension keys install may have created are removed too.
    let is_extension_key = |op: &Removal| {
        matches!(op, Removal::EmptyKey(key)
            if key.starts_with(r"Software\Classes\.") && !key.contains("Lanterna."))
    };
    let extension_keys = actual.iter().filter(|op| is_extension_key(op)).count();
    assert!(extension_keys >= 2 && extension_keys % 2 == 0);
    actual.retain(|op| !is_extension_key(op));
    assert_eq!(actual.len(), expected.len());
    assert_eq!(actual.iter().cloned().collect::<BTreeSet<_>>(), expected);
    let empty = actual
        .iter()
        .position(|op| *op == Removal::EmptyKey(PRODUCT_KEY.into()))
        .unwrap();
    assert!(actual[..empty].contains(&Removal::Value(PRODUCT_KEY.into(), "Language".into())));
    assert!(actual[..empty].contains(&Removal::Tree(r"Software\Lanterna\Capabilities".into())));
}

#[test]
fn file_classes_never_share_an_extension_and_open_with_only_formats_are_pictures() {
    let mut seen = BTreeSet::new();
    for ext in VIDEO_EXTENSIONS
        .iter()
        .chain(AUDIO_EXTENSIONS)
        .chain(IMAGE_EXTENSIONS)
        .chain(MODEL_EXTENSIONS)
    {
        assert!(seen.insert(*ext), "{ext} is listed in two classes");
    }
    for ext in registry::OPEN_WITH_ONLY_EXTENSIONS {
        assert!(IMAGE_EXTENSIONS.contains(ext) || MODEL_EXTENSIONS.contains(ext));
    }
}

#[test]
fn picture_and_model_registration_only_offers_lanterna() {
    let plan = registry::install_plan(
        Path::new(r"C:\Test\Lanterna"),
        &InstallOptions::default(),
        "1.0.0",
        1,
    );
    // An "Open with" entry is a value of OpenWithProgids; nothing writes UserChoice or a default value of an extension key.
    assert!(plan.iter().all(|entry| !entry.key.contains("UserChoice")));
    assert!(plan.iter().all(|entry| {
        !(entry.key.starts_with(r"Software\Classes\.")
            && !entry.key.contains(r"\")
            && entry.name.is_empty())
    }));
    let associations = |name: &str| {
        plan.iter().any(|entry| {
            entry.key == r"Software\Lanterna\Capabilities\FileAssociations" && entry.name == name
        })
    };
    assert!(associations(".jpg"));
    assert!(associations(".heic"));
    assert!(associations(".obj"));
    assert!(associations(".glb"));
    assert!(associations(".fbx"));
    assert!(associations(".3mf"));
    assert!(!associations(".blend"));
    assert!(!associations(".svg"));
    assert!(!associations(".psd"));
    assert!(plan.iter().any(|entry| entry.name == ".svg"));
    assert!(plan.iter().any(|entry| entry.name == ".blend"));
}

#[test]
fn verbatim_and_device_paths_are_normalised() {
    let plain = path_key(Path::new(r"C:\Users\Alice\AppData\Roaming\Lanterna")).unwrap();
    assert_eq!(
        path_key(Path::new(r"\\?\C:\Users\Alice\AppData\Roaming\Lanterna")).unwrap(),
        plain
    );
    assert_eq!(
        path_key(Path::new(
            r"\\?\c:\users\alice\..\alice\appdata\roaming\lanterna"
        ))
        .unwrap(),
        plain
    );
    assert_eq!(
        path_key(Path::new(r"\\?\UNC\server\share\x")).unwrap(),
        path_key(Path::new(r"\\server\share\x")).unwrap()
    );
    assert!(path_key(Path::new(r"\\.\C:\Users")).is_err());
    assert!(path_key(Path::new(r"\\?\GLOBALROOT\Device\x")).is_err());
    assert!(path_key(Path::new(r"\\?\Volume{1234}\x")).is_err());
    for bypass in [
        r"\\?\UNC\?\C:\Users\Alice\AppData\Roaming\Lanterna",
        r"\\?\UNC\.\C:\Users",
        r"\\?\UNC\?\UNC\server\share",
        r"\\?\\?\C:\x",
    ] {
        assert!(normalize(Path::new(bypass)).is_err(), "{bypass}");
    }

    // A verbatim /DIR cannot slip past the protected-directory checks.
    let mut paths = Paths::sandbox(Path::new(r"C:\Users\Alice\Sandbox"));
    paths.install_dir = PathBuf::from(r"\\?\C:\Users\Alice\Sandbox\AppData\Lanterna");
    let error = Engine::new(paths.clone(), Registry::current_user())
        .err()
        .unwrap();
    assert!(error.to_string().contains("protected"), "{error}");
    paths.install_dir = PathBuf::from(r"\\?\C:\Users\Alice\Sandbox\AppData\Lanterna\inside");
    let error = Engine::new(paths.clone(), Registry::current_user())
        .err()
        .unwrap();
    assert!(error.to_string().contains("overlaps"), "{error}");
    paths.install_dir = PathBuf::from(r"\\?\C:\Users\Alice\Sandbox");
    assert!(Engine::new(paths.clone(), Registry::current_user()).is_err());
    paths.install_dir = PathBuf::from(r"\\.\C:\Users\Alice\Sandbox\Programs\Lanterna");
    assert!(Engine::new(paths, Registry::current_user()).is_err());
}

#[test]
fn test_mode_refuses_registered_folders_outside_the_root() {
    let scratch = Scratch::new(&std::env::temp_dir(), "LanternaSetupTest-registered-").unwrap();
    let env = Environment::test(scratch.path()).unwrap();
    let outside = std::env::temp_dir().join("LanternaSetupTest-not-the-root");
    for key in [UNINSTALL_KEY, INNO_KEY] {
        env.registry
            .set(&Entry {
                key: key.into(),
                name: "InstallLocation".into(),
                value: Value::String(outside.display().to_string()),
            })
            .unwrap();
        let error = Engine::for_environment(Some(scratch.path()), None)
            .err()
            .unwrap();
        assert!(
            error.to_string().contains("inside the test root"),
            "{error}"
        );
        env.registry.remove(&Removal::Tree(key.into())).unwrap();
    }
    // A registered folder inside the root is followed.
    let inside = scratch.path().join("Elsewhere").join("Lanterna");
    env.registry
        .set(&Entry {
            key: UNINSTALL_KEY.into(),
            name: "InstallLocation".into(),
            value: Value::String(inside.display().to_string()),
        })
        .unwrap();
    let engine = Engine::for_environment(Some(scratch.path()), None).unwrap();
    assert_eq!(
        path_key(&engine.paths().install_dir).unwrap(),
        path_key(&inside).unwrap()
    );
    env.registry.clear_sandbox().unwrap();
}

#[test]
fn registry_texts_follow_the_association_language() {
    let italian = choose_silent(PreviousChoices::default(), Some("it"), &[]);
    assert_eq!(
        italian.install.file_type_video,
        text_in(Lang::It, Key::FileTypeVideo)
    );
    assert_eq!(
        italian.install.app_description,
        text_in(Lang::It, Key::AppDescription)
    );
    let english = InstallOptions::default();
    assert_eq!(english.language, "en");
    assert_eq!(
        english.file_type_audio,
        text_in(Lang::En, Key::FileTypeAudio)
    );
    assert_eq!(
        english.file_type_image,
        text_in(Lang::En, Key::FileTypeImage)
    );
    assert_eq!(
        english.file_type_model,
        text_in(Lang::En, Key::FileTypeModel)
    );
    assert_ne!(english.app_description, italian.install.app_description);
    // The saved installer language stays as it was while the app language decides the texts.
    let previous = PreviousChoices {
        registry_language: Some("it".into()),
        app_language: Some("de".into()),
        ..PreviousChoices::default()
    };
    let options = choose_silent(previous, None, &[]);
    assert_eq!(options.install.language, "it");
    assert_eq!(
        options.install.file_type_video,
        text_in(Lang::De, Key::FileTypeVideo)
    );
}

#[test]
fn ownership_tells_our_files_from_others() {
    let scratch = Scratch::new(&std::env::temp_dir(), "LanternaSetupTest-owned-").unwrap();
    let dir = scratch.path();
    fs::create_dir_all(dir.join("licenses")).unwrap();
    for file in [
        "lanterna.exe",
        "licenses/a.txt",
        "unins000.exe",
        "UNINS000.DAT",
    ] {
        fs::write(dir.join(file), "x").unwrap();
    }
    let inno = Owned::Inno(
        ownership::inno_uninstaller(&format!("\"{}\"", dir.join("unins000.exe").display()), dir)
            .unwrap(),
    );
    let scan = ownership::scan(dir, &inno).unwrap();
    assert!(!scan.foreign);
    assert_eq!(scan.known.len(), 4);
    fs::write(dir.join("keep.txt"), "mine").unwrap();
    assert!(ownership::scan(dir, &inno).unwrap().foreign);
    assert!(ownership::scan(dir, &Owned::Nothing).unwrap().foreign);
    fs::remove_file(dir.join("keep.txt")).unwrap();
    fs::create_dir(dir.join("empty")).unwrap();
    assert!(ownership::scan(dir, &inno).unwrap().foreign);
}

#[test]
fn only_a_lanterna_manifest_claims_files() {
    let scratch = Scratch::new(&std::env::temp_dir(), "LanternaSetupTest-manifest-").unwrap();
    let dir = scratch.path();
    let manifest = |text: &str| fs::write(dir.join(ownership::MANIFEST_FILE), text).unwrap();
    manifest("not json");
    assert!(Owned::from_manifest(dir).is_none());
    manifest(r#"{"files":["a.txt"]}"#);
    assert!(Owned::from_manifest(dir).is_none());
    manifest(r#"{"product":"Other","schema":1,"version":"1.0.0","files":["a.txt"]}"#);
    assert!(Owned::from_manifest(dir).is_none());
    manifest(r#"{"product":"Lanterna","schema":1,"version":"1.0.0","files":["A.txt"]}"#);
    let owned = Owned::from_manifest(dir).unwrap();
    assert!(owned.contains("a.txt") && owned.contains("lanterna-uninstall.exe"));
    assert!(!owned.contains("unins000.exe") && !owned.contains("licenses/x.txt"));
    // Without a manifest, a plain Lanterna folder owns only the payload's names.
    let names = Owned::names(&["Extra.dll".into()]);
    assert!(
        names.contains("lanterna.exe")
            && names.contains("extra.dll")
            && names.contains("lanterna-uninstall.exe")
    );
    assert!(
        !names.contains("unins000.exe")
            && !names.contains("licenses/x.txt")
            && !names.contains(ownership::MANIFEST_FILE)
    );
}

#[test]
fn reparse_point_ancestors_are_refused() {
    let scratch = Scratch::new(&std::env::temp_dir(), "LanternaSetupTest-junction-").unwrap();
    let dir = scratch.path().join("app");
    let outside = scratch.path().join("outside");
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(&outside).unwrap();
    assert!(ownership::check_ancestors(&dir, &dir.join("licenses").join("a.txt")).is_ok());
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(dir.join("licenses"))
        .arg(&outside)
        .output()
        .unwrap()
        .status;
    assert!(status.success());
    assert!(ownership::check_ancestors(&dir, &dir.join("licenses").join("a.txt")).is_err());
    fs::write(dir.join("plain"), "x").unwrap();
    assert!(ownership::check_ancestors(&dir, &dir.join("plain").join("a.txt")).is_err());
    fs::remove_dir(dir.join("licenses")).unwrap();
}

#[test]
fn inno_uninstaller_comes_from_the_uninstall_string() {
    let dir = Path::new(r"C:\Apps\Lanterna");
    let names = |text: &str| {
        ownership::inno_uninstaller(text, dir).map(|set| set.into_iter().collect::<Vec<_>>())
    };
    assert_eq!(
        names(r#""C:\Apps\Lanterna\unins001.exe""#).unwrap(),
        ["unins001.dat", "unins001.exe", "unins001.msg"]
    );
    assert!(names(r"c:\apps\LANTERNA\UNINS000.EXE /SILENT").is_some());
    assert!(names(r#""C:\Apps\Other\unins000.exe""#).is_none());
    assert!(names(r#""C:\Apps\Lanterna\evil.exe""#).is_none());
    assert!(names(r#""C:\Apps\Lanterna\sub\unins000.exe""#).is_none());
    assert!(names(r"unins000.exe").is_none());
    assert!(names("").is_none());
}

#[test]
fn only_a_strictly_older_readable_version_is_a_downgrade() {
    assert!(is_downgrade("0.2.1", "0.2.2"));
    assert!(is_downgrade("0.9.9", "0.10.0"));
    assert!(is_downgrade("1.0.0", "1.0.1-rc1"));
    assert!(!is_downgrade("0.2.2", "0.2.2"));
    assert!(!is_downgrade("0.3.0", "0.2.2"));
    assert!(!is_downgrade("unknown", "0.2.2"));
    assert!(!is_downgrade("0.2.1", ""));
}

/// A PC without the Visual C++ runtime cannot start a program that asks for it: Windows shows an
/// error and the setup never runs. `.cargo/config.toml` links the runtime into every program.
#[test]
fn the_programs_do_not_need_the_visual_cpp_runtime() {
    let program = fs::read(std::env::current_exe().unwrap()).unwrap();
    // Written in small letters, so that this test does not find its own text.
    let library = "vcruntime140".to_ascii_uppercase();
    let found = program
        .windows(library.len())
        .any(|bytes| bytes == library.as_bytes());
    assert!(!found, "this program needs {library}.dll");
}

#[test]
fn the_command_folder_joins_the_user_path_without_touching_the_rest() {
    let dir = Path::new(r"C:\Apps\Lanterna\bin");
    let with = |current: &str| registry::path_with(current, dir);
    assert_eq!(with("").as_deref(), Some(r"C:\Apps\Lanterna\bin"));
    assert_eq!(
        with(r"C:\one;C:\two").as_deref(),
        Some(r"C:\one;C:\two;C:\Apps\Lanterna\bin")
    );
    // One that ends in a separator keeps ending in one.
    assert_eq!(
        with(r"C:\one;").as_deref(),
        Some(r"C:\one;C:\Apps\Lanterna\bin;")
    );
    assert_eq!(
        with(r"%USERPROFILE%\go\bin; C:\a b ;;C:\日本").as_deref(),
        Some(r"%USERPROFILE%\go\bin; C:\a b ;;C:\日本;C:\Apps\Lanterna\bin")
    );
    for there in [
        r"C:\Apps\Lanterna\bin",
        r"c:\apps\LANTERNA\Bin",
        r"C:\one;C:\Apps\Lanterna\bin\;C:\two",
        r#""C:\Apps\Lanterna\bin""#,
        "C:/Apps/Lanterna/bin",
    ] {
        assert_eq!(with(there), None, "{there}");
    }
    // A folder that cannot be one entry is not written as two.
    assert_eq!(registry::path_with("", Path::new(r"C:\a;b\bin")), None);
}

#[test]
fn only_the_command_folder_leaves_the_user_path() {
    let dir = Path::new(r"C:\Apps\Lanterna\bin");
    let without = |current: &str| registry::path_without(current, dir);
    assert_eq!(without(""), None);
    assert_eq!(without(r"C:\Apps\Lanterna;C:\Apps\Lanterna\binary"), None);
    assert_eq!(without(r"C:\Apps\Lanterna\bin").as_deref(), Some(""));
    assert_eq!(
        without(r"%USERPROFILE%\x;c:\apps\lanterna\BIN\;;C:\two").as_deref(),
        Some(r"%USERPROFILE%\x;;C:\two")
    );
    // Added and taken away again, a value is what it was, separators included.
    for before in [
        "",
        ";",
        r"C:\one",
        r"C:\one;",
        r"C:\one;;",
        r";C:\one;;C:\two",
    ] {
        let added = registry::path_with(before, dir).unwrap();
        assert_eq!(without(&added).as_deref(), Some(before), "{before}");
    }
}

/// A sandbox with its engine, whose private registry is removed when it goes.
struct PathSandbox {
    engine: Engine,
    root: Scratch,
}

impl PathSandbox {
    fn new() -> Self {
        let root = Scratch::new(&std::env::temp_dir(), "LanternaSetupTest-path-").unwrap();
        let engine = Engine::for_environment(Some(root.path()), None).unwrap();
        Self { engine, root }
    }

    fn command_dir(&self) -> String {
        self.engine
            .paths()
            .install_dir
            .join("bin")
            .display()
            .to_string()
    }

    fn install(&self) {
        self.engine
            .install(FIXTURE, &InstallOptions::default())
            .unwrap();
    }

    fn uninstall(&self) {
        self.engine.uninstall(UninstallOptions::default()).unwrap();
    }

    fn user_path(&self) -> Option<(REG_VALUE_TYPE, String)> {
        self.engine.registry.user_path().unwrap()
    }
}

impl Drop for PathSandbox {
    fn drop(&mut self) {
        let _ = self.engine.registry.clear_sandbox();
        // A setup leaves the process inside its sandbox, which could then not be removed.
        let _ = std::env::set_current_dir(std::env::temp_dir());
    }
}

#[test]
fn install_adds_the_command_to_the_path_once_and_uninstall_removes_it() {
    let sandbox = PathSandbox::new();
    assert_eq!(sandbox.user_path(), None);
    sandbox.install();
    let command = sandbox.command_dir();
    assert!(Path::new(&command).join("lanterna.exe").is_file());
    assert_eq!(sandbox.user_path(), Some((REG_EXPAND_SZ, command.clone())));
    sandbox.install();
    assert_eq!(sandbox.user_path(), Some((REG_EXPAND_SZ, command.clone())));
    sandbox.uninstall();
    assert_eq!(sandbox.user_path(), Some((REG_EXPAND_SZ, String::new())));
    assert!(!Path::new(&command).exists());
}

#[test]
fn the_path_keeps_its_type_and_the_other_entries() {
    let sandbox = PathSandbox::new();
    // Longer than any fixed buffer, with a variable that stays as written.
    let before = format!(r"%USERPROFILE%\tools;C:\{};C:\two;", "long".repeat(2000));
    sandbox
        .engine
        .registry
        .set(&Entry {
            key: "Environment".into(),
            name: "Path".into(),
            value: Value::String(before.clone()),
        })
        .unwrap();
    sandbox.install();
    let after = format!("{before}{};", sandbox.command_dir());
    assert_eq!(sandbox.user_path(), Some((REG_SZ, after)));
    sandbox.uninstall();
    assert_eq!(sandbox.user_path(), Some((REG_SZ, before)));
}

#[test]
fn a_path_of_another_type_is_left_alone() {
    let sandbox = PathSandbox::new();
    let odd = Entry {
        key: "Environment".into(),
        name: "Path".into(),
        value: Value::Dword(5),
    };
    sandbox.engine.registry.set(&odd).unwrap();
    sandbox.install();
    sandbox.uninstall();
    assert_eq!(
        sandbox.engine.registry.get("Environment", "Path").unwrap(),
        Some(Value::Dword(5))
    );
}

#[test]
fn another_install_folder_takes_the_place_of_the_old_one_on_the_path() {
    let sandbox = PathSandbox::new();
    sandbox.install();
    let elsewhere = sandbox.root.path().join("Elsewhere").join("Lanterna");
    let moved =
        Engine::for_environment(Some(sandbox.root.path()), Some(elsewhere.clone())).unwrap();
    moved.install(FIXTURE, &InstallOptions::default()).unwrap();
    let (_, path) = sandbox.user_path().unwrap();
    assert_eq!(Path::new(&path), elsewhere.join("bin"));
}
