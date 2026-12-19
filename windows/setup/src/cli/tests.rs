use super::*;

#[test]
fn test_root_is_found_before_parsing() {
    let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
    assert_eq!(
        scan_test_root(&args(&["/DIR=", "--test-root", r"C:\sb"])),
        Some(PathBuf::from(r"C:\sb"))
    );
    assert_eq!(
        scan_test_root(&args(&[r"--test-root=C:\sb", "/BAD"])),
        Some(PathBuf::from(r"C:\sb"))
    );
    assert_eq!(scan_test_root(&args(&["/VERYSILENT"])), None);
}

#[test]
fn forwarded_arguments_are_absolute() {
    let args = parse(
        [
            "--test-root",
            r".\sb",
            r"/DIR=.\app",
            "/LOG=u.log",
            "/VERYSILENT",
        ]
        .map(OsString::from),
    )
    .unwrap();
    let forwarded = args.forwarded().unwrap();
    let cwd = std::env::current_dir().unwrap();
    assert_eq!(forwarded[1], cwd.join("sb").into_os_string());
    assert!(
        forwarded
            .iter()
            .any(|arg| *arg == OsString::from(format!("/DIR={}", cwd.join("app").display())))
    );
    assert!(
        forwarded
            .iter()
            .any(|arg| *arg == OsString::from(format!("/LOG={}", cwd.join("u.log").display())))
    );
}

#[test]
fn a_missing_test_root_value_is_a_parse_error() {
    assert!(parse(["--test-root"].map(OsString::from)).is_err());
    assert!(parse(["--test-root", r"C:\sb", "--test-root"].map(OsString::from)).is_err());
}

#[test]
fn log_outside_the_test_root_is_ignored() {
    let root = std::env::temp_dir().join(format!("LanternaSetupTest-log-{}", std::process::id()));
    let outside = std::env::temp_dir().join(format!(
        "LanternaSetupTest-outside-{}.log",
        std::process::id()
    ));
    let _ = open_log(Some(outside.as_os_str()), Some(&root));
    assert!(!outside.exists());
    assert!(root.join("Lanterna-Setup.log").exists());
    let log = std::fs::read(root.join("Lanterna-Setup.log")).unwrap();
    assert!(
        log.starts_with(b"\xEF\xBB\xBF"),
        "a new log must start with a UTF-8 BOM"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn allow_downgrade_is_a_switch_and_off_by_default() {
    let parse_args = |list: &[&str]| parse(list.iter().map(OsString::from)).unwrap();
    assert!(!parse_args(&["/VERYSILENT"]).allow_downgrade);
    assert!(parse_args(&["/VERYSILENT", "/allow-downgrade"]).allow_downgrade);
    assert!(parse_args(&["/ALLOW-DOWNGRADE"]).allow_downgrade);
}
