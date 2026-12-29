use super::*;

#[test]
fn parses_versions_and_ignores_prereleases() {
    assert_eq!(parse_version("v0.2.0"), Some((0, 2, 0)));
    assert_eq!(parse_version("0.2.0"), Some((0, 2, 0)));
    assert_eq!(parse_version("1.12.304"), Some((1, 12, 304)));
    assert_eq!(parse_version("v0.2.0-rc1"), None);
    assert_eq!(parse_version("0.2.0-beta.1"), None);
    assert_eq!(parse_version("0.2"), None);
    assert_eq!(parse_version("0.2.0.1"), None);
    assert_eq!(parse_version(""), None);
    assert_eq!(parse_version("v0.2.a"), None);
    assert!(parse_version("v0.2.0").unwrap() > parse_version("0.1.9").unwrap());
}

#[test]
fn parses_github_release_json() {
    let sample = r#"{"tag_name":"v0.2.0","draft":false,"prerelease":false,"assets":[{"name":"Lanterna-Setup-0.2.0-x64.exe","digest":"sha256:d868e816fa2629430fdc011034735855742236f71dadd35262f7a7390ccf63a4","size":4096,"browser_download_url":"https://github.com/Franz-89/lanterna-player/releases/download/v0.2.0/Lanterna-Setup-0.2.0-x64.exe"}]}"#;
    let rel = parse_release(sample).expect("valid release");
    assert_eq!(rel.version, (0, 2, 0));
    assert_eq!(rel.name, "Lanterna-Setup-0.2.0-x64.exe");
    assert_eq!(rel.size, 4096);
    assert_eq!(
        rel.url,
        "https://github.com/Franz-89/lanterna-player/releases/download/v0.2.0/Lanterna-Setup-0.2.0-x64.exe"
    );
    assert_eq!(
        encode_hex(&rel.sha256),
        "d868e816fa2629430fdc011034735855742236f71dadd35262f7a7390ccf63a4"
    );
}

#[test]
fn rejects_prerelease_draft_missing_asset_and_bad_digest() {
    let prerelease = r#"{"tag_name":"v0.2.0","draft":false,"prerelease":true,"assets":[{"name":"Lanterna-Setup-0.2.0-x64.exe","digest":"sha256:d868e816fa2629430fdc011034735855742236f71dadd35262f7a7390ccf63a4","size":4096,"browser_download_url":"https://example.com/a.exe"}]}"#;
    assert_eq!(parse_release(prerelease), None);

    let draft = r#"{"tag_name":"v0.2.0","draft":true,"prerelease":false,"assets":[{"name":"Lanterna-Setup-0.2.0-x64.exe","digest":"sha256:d868e816fa2629430fdc011034735855742236f71dadd35262f7a7390ccf63a4","size":4096,"browser_download_url":"https://example.com/a.exe"}]}"#;
    assert_eq!(parse_release(draft), None);

    let no_asset = r#"{"tag_name":"v0.2.0","draft":false,"prerelease":false,"assets":[{"name":"other.zip","digest":"sha256:d868e816fa2629430fdc011034735855742236f71dadd35262f7a7390ccf63a4","size":4096,"browser_download_url":"https://example.com/other.zip"}]}"#;
    assert_eq!(parse_release(no_asset), None);

    let bad_digest = r#"{"tag_name":"v0.2.0","draft":false,"prerelease":false,"assets":[{"name":"Lanterna-Setup-0.2.0-x64.exe","digest":"sha256:nothex","browser_download_url":"https://example.com/a.exe"}]}"#;
    assert_eq!(parse_release(bad_digest), None);

    let missing_size = r#"{"tag_name":"v0.2.0","draft":false,"prerelease":false,"assets":[{"name":"Lanterna-Setup-0.2.0-x64.exe","digest":"sha256:d868e816fa2629430fdc011034735855742236f71dadd35262f7a7390ccf63a4","browser_download_url":"https://example.com/a.exe"}]}"#;
    assert_eq!(parse_release(missing_size), None);
    let missing_digest = r#"{"tag_name":"v0.2.0","draft":false,"prerelease":false,"assets":[{"name":"Lanterna-Setup-0.2.0-x64.exe","browser_download_url":"https://example.com/a.exe"}]}"#;
    assert_eq!(parse_release(missing_digest), None);
}

#[test]
fn check_due_respects_24_hours() {
    assert!(check_due(1_000_000, None));
    assert!(!check_due(1_000_000, Some(1_000_000)));
    assert!(!check_due(1_000_000, Some(1_000_000 - 86_399)));
    assert!(check_due(1_000_000, Some(1_000_000 - 86_400)));
    // A `last_check` in the future (wrong clock at that check) never blocks the next check.
    assert!(check_due(1_000, Some(5_000_000)));
    assert!(check_due(500, Some(1_000)));
}

#[test]
fn force_skips_the_24_hour_gate() {
    let dir = std::env::temp_dir().join(format!("lanterna-upd-force-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let updates = updates_dir(&dir);
    std::fs::create_dir_all(&updates).unwrap();
    let state = State {
        last_check: Some(unix_now()),
        ..State::default()
    };
    state.save(&updates).unwrap();
    // Not forced: the recent check wins and nothing is fetched.
    assert_eq!(check_and_download(&dir, false), CheckOutcome::Skipped);
    // Forced (debug builds only, where the feed can point at a closed local port): the feed is asked.
    #[cfg(debug_assertions)]
    {
        // SAFETY: no other test reads or writes this variable.
        unsafe { std::env::set_var("LANTERNA_UPDATE_FEED", "http://127.0.0.1:1/") };
        let outcome = check_and_download(&dir, true);
        unsafe { std::env::remove_var("LANTERNA_UPDATE_FEED") };
        assert_eq!(outcome, CheckOutcome::Failed);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn state_toml_roundtrips_and_ignores_unknown_keys() {
    let st = State {
        last_check: Some(1_700_000_000),
        last_version: Some("0.1.0".into()),
        pending: Some("0.2.0".into()),
        pending_sha256: Some("a".repeat(64)),
    };
    let text = st.serialize();
    assert_eq!(State::parse(&text), st);
    let with_extra = format!("# comment\nfuture = 123\n{text}");
    assert_eq!(State::parse(&with_extra), st);
}

#[test]
fn failed_check_retries_in_about_an_hour() {
    let now = 1_000_000;
    assert_eq!(last_check_to_store(now, true), now);
    let stored = last_check_to_store(now, false);
    assert_eq!(stored, now - 23 * 3600);
    assert!(!check_due(now, Some(stored)));
    assert!(check_due(now + 3600, Some(stored)));
    assert_eq!(last_check_to_store(100, false), 0);
}

#[test]
fn download_urls_are_restricted() {
    let good = "https://github.com/Franz-89/lanterna-player/releases/download/v0.2.0/Lanterna-Setup-0.2.0-x64.exe";
    assert!(download_url_allowed(good, false));
    assert!(!download_url_allowed("https://example.com/a.exe", false));
    assert!(!download_url_allowed(
        "https://github.com/Other/repo/releases/download/v1/a.exe",
        false
    ));
    assert!(!download_url_allowed(
        "http://github.com/Franz-89/lanterna-player/releases/download/v1/a.exe",
        false
    ));
    assert!(!download_url_allowed("http://127.0.0.1:8000/a.exe", false));
    assert!(download_url_allowed("http://127.0.0.1:8000/a.exe", true));
    assert!(!download_url_allowed(
        "http://127.0.0.1.evil.com/a.exe",
        true
    ));
}

#[test]
fn effective_auto_update_precedence() {
    assert!(is_enabled(None, None));
    assert!(!is_enabled(None, Some(false)));
    assert!(is_enabled(None, Some(true)));
    assert!(is_enabled(Some(true), Some(false)));
    assert!(!is_enabled(Some(false), Some(true)));
}

#[test]
fn startup_version_records_first_run_and_detects_upgrade() {
    let dir = std::env::temp_dir().join(format!("lanterna-upd-ver-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let updates = updates_dir(&dir);

    // First run: records current version with no notice.
    assert_eq!(check_startup_version(&dir), None);
    assert_eq!(
        State::load(&updates).last_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );

    // Same version: no notice.
    assert_eq!(check_startup_version(&dir), None);

    // Older previous version: emits notice and updates state.
    let mut st = State::load(&updates);
    st.last_version = Some("0.0.1".into());
    st.save(&updates).unwrap();
    assert_eq!(
        check_startup_version(&dir).as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(
        State::load(&updates).last_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn disabling_updates_clears_pending_installer_on_exit() {
    let dir = std::env::temp_dir().join(format!("lanterna-upd-exit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let updates = updates_dir(&dir);
    std::fs::create_dir_all(&updates).unwrap();
    let installer = updates.join("Lanterna-Setup-9.9.9-x64.exe");
    std::fs::write(&installer, b"dummy").unwrap();
    let st = State {
        pending: Some("9.9.9".into()),
        pending_sha256: Some("0".repeat(64)),
        ..State::default()
    };
    st.save(&updates).unwrap();

    install_on_exit(&dir, false);
    assert!(!installer.exists());
    let after = State::load(&updates);
    assert_eq!(after.pending, None);
    assert_eq!(after.pending_sha256, None);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_the_registered_install_may_update() {
    let install = r"C:\Users\Ana\AppData\Local\Programs\Lanterna";
    let exe = Path::new(r"C:\Users\Ana\AppData\Local\Programs\Lanterna\lanterna.exe");
    assert!(updates_allowed_for(false, Some(exe), Some(install)));
    // Case, a trailing separator and a verbatim prefix do not matter.
    assert!(updates_allowed_for(
        false,
        Some(exe),
        Some(r"c:\users\ana\appdata\local\programs\lanterna\")
    ));
    assert!(updates_allowed_for(
        false,
        Some(Path::new(
            r"\\?\C:\Users\Ana\AppData\Local\Programs\Lanterna\lanterna.exe"
        )),
        Some(install)
    ));
    // A portable or developer copy elsewhere.
    assert!(!updates_allowed_for(
        false,
        Some(Path::new(r"D:\tools\lanterna\lanterna.exe")),
        Some(install)
    ));
    // A sub-folder or a sibling with the same prefix is not the install folder.
    assert!(!updates_allowed_for(
        false,
        Some(Path::new(
            r"C:\Users\Ana\AppData\Local\Programs\Lanterna\bin\lanterna.exe"
        )),
        Some(install)
    ));
    assert!(!updates_allowed_for(
        false,
        Some(Path::new(
            r"C:\Users\Ana\AppData\Local\Programs\Lanterna2\lanterna.exe"
        )),
        Some(install)
    ));
    // Not registered at all.
    assert!(!updates_allowed_for(false, Some(exe), None));
    assert!(!updates_allowed_for(false, Some(exe), Some("")));
    // `--profile-dir` switches updates off even for the registered install.
    assert!(!updates_allowed_for(true, Some(exe), Some(install)));
}

#[test]
fn startup_forgets_a_pending_installer_the_running_version_has_caught_up_with() {
    let dir = std::env::temp_dir().join(format!("lanterna-upd-pend-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let updates = updates_dir(&dir);
    std::fs::create_dir_all(&updates).unwrap();
    let done = updates.join("Lanterna-Setup-0.0.1-x64.exe");
    std::fs::write(&done, b"dummy").unwrap();
    State {
        pending: Some("0.0.1".into()),
        pending_sha256: Some("0".repeat(64)),
        ..State::default()
    }
    .save(&updates)
    .unwrap();
    check_startup_version(&dir);
    assert_eq!(State::load(&updates).pending, None);
    assert!(!done.exists());

    // A newer pending installer (the last launch failed) is kept for the next exit.
    let wanted = updates.join("Lanterna-Setup-9.9.9-x64.exe");
    std::fs::write(&wanted, b"dummy").unwrap();
    let mut st = State::load(&updates);
    st.pending = Some("9.9.9".into());
    st.pending_sha256 = Some("0".repeat(64));
    st.save(&updates).unwrap();
    check_startup_version(&dir);
    assert_eq!(State::load(&updates).pending.as_deref(), Some("9.9.9"));
    assert!(wanted.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_held_mutex_is_seen_while_it_is_held() {
    let name = format!("Local\\Lanterna.Test.{}", std::process::id());
    assert!(!mutex_exists(&name));
    let wide_name = wide(&name);
    // SAFETY: the name is NUL terminated and outlives the call.
    let held = unsafe {
        windows::Win32::System::Threading::CreateMutexW(None, false, PCWSTR(wide_name.as_ptr()))
    }
    .unwrap();
    assert!(mutex_exists(&name));
    // SAFETY: the only handle to the mutex, closed once.
    unsafe { CloseHandle(held) }.unwrap();
    assert!(!mutex_exists(&name));
}
