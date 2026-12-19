use super::*;

const INSTALL: Mode = Mode::Install {
    data: &[],
    fixture: false,
};

#[test]
fn install_choices_drive_progress_and_finish() {
    let mut setup = Setup::new(
        INSTALL,
        Lang::It,
        Page::welcome("0.3.0".into(), None, true, Some(false)),
    );
    assert!(matches!(
        setup.page,
        Page::Welcome {
            desktop: false,
            auto_update: true,
            ..
        }
    ));
    setup.toggle(Choice::Desktop);
    setup.step_language(1);
    let Some(Operation::Install(options)) = setup.begin() else {
        panic!("expected install")
    };
    assert_eq!(options.language, "en");
    assert!(options.desktop_shortcut && options.auto_update);
    assert!(setup.begin().is_none());
    setup.progress(Progress::Extract {
        done: 16,
        total: 64,
    });
    setup.progress(Progress::ClosingApp);
    let Page::Progress(activity) = setup.page else {
        panic!("expected progress")
    };
    assert_eq!(activity.fraction(), Some(0.25));
    assert_eq!(setup.status(activity), Key::SetupClosingApp);
    setup.completed(Ok(Some("0.3.0".into())), false);
    assert!(matches!(
        setup.page,
        Page::Finish {
            launch: true,
            default_player: true,
            ..
        }
    ));
    setup.toggle(Choice::Launch);
    assert!(matches!(setup.page, Page::Finish { launch: false, .. }));
}

#[test]
fn update_keeps_choices_and_reports_a_rolled_back_error() {
    let page = Page::welcome(
        "0.3.0".into(),
        Some(Some("0.2.0".into())),
        true,
        Some(false),
    );
    let mut setup = Setup::new(INSTALL, Lang::De, page);
    assert!(setup.updating);
    let Some(Operation::Install(options)) = setup.begin() else {
        panic!("expected update")
    };
    assert!(options.desktop_shortcut && !options.auto_update);
    setup.completed(Err(io::Error::other("write failed")), true);
    assert!(matches!(
        setup.page,
        Page::Error {
            unchanged: true,
            ..
        }
    ));
}

#[test]
fn uninstall_keeps_user_data_by_default_and_can_remove_it() {
    let mut setup = Setup::new(
        Mode::Uninstall,
        Lang::Ru,
        Page::Confirm { remove_data: false },
    );
    assert!(matches!(setup.page, Page::Confirm { remove_data: false }));
    setup.toggle(Choice::RemoveData);
    let Some(Operation::Uninstall(options)) = setup.begin() else {
        panic!("expected uninstall")
    };
    assert!(options.remove_user_data);
    setup.progress(Progress::Finishing);
    setup.completed(Ok(None), false);
    assert!(matches!(setup.page, Page::Done));
}

#[test]
fn an_older_setup_over_a_newer_install_asks_before_installing() {
    let welcome = |version: &str, installed: &str| {
        Setup::new(
            INSTALL,
            Lang::En,
            Page::welcome(
                version.into(),
                Some(Some(installed.into())),
                false,
                Some(true),
            ),
        )
    };
    assert_eq!(welcome("0.2.1", "0.2.2").downgrade_from(), Some("0.2.2"));
    assert_eq!(welcome("0.2.2", "0.2.2").downgrade_from(), None);
    assert_eq!(welcome("0.3.0", "0.2.2").downgrade_from(), None);
    let fresh = Setup::new(
        INSTALL,
        Lang::En,
        Page::welcome("0.2.1".into(), None, false, None),
    );
    assert_eq!(fresh.downgrade_from(), None);
    // What the window starts after the user said yes carries the permission.
    let mut setup = welcome("0.2.1", "0.2.2");
    let Some(Operation::Install(options)) = setup.begin() else {
        panic!("expected install")
    };
    assert!(options.allow_downgrade);
}
