use super::*;

#[test]
fn keeps_all_media_arguments_in_order() {
    let args = Args::parse(
        ["z.mp4", "--dpi", "192", "a file.mkv", "b.flac"]
            .map(Into::into)
            .into_iter(),
    );
    assert_eq!(
        args.files,
        ["z.mp4", "a file.mkv", "b.flac"].map(PathBuf::from)
    );
    assert_eq!(args.dpi, Some(192));
}

#[test]
fn credential_cleanup_sends_event_only_on_success() {
    let events = Events::new();
    run_credential_cleanup(&events, true, || Err(5));
    assert!(events.drain().is_empty());

    run_credential_cleanup(&events, true, || Ok(2));
    assert!(matches!(
        events.drain().as_slice(),
        [CoreEvent::CredentialsCleaned]
    ));

    run_credential_cleanup(&events, false, || Ok(1));
    assert!(
        events.drain().is_empty(),
        "a test-prefix cleanup is never remembered"
    );
}
