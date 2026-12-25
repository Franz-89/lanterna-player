use super::*;

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

#[test]
fn requests_inside_the_window_grow_the_selection_in_natural_order() {
    let t0 = Instant::now();
    let mut burst = OpenBurst::default();
    let w = OPEN_BURST_WINDOW;
    assert_eq!(
        plan_open(&mut burst, Some(t0), w, paths(&["v/ep10.mkv"])),
        OpenPlan::Replace(paths(&["v/ep10.mkv"]))
    );
    let plan = plan_open(
        &mut burst,
        Some(t0 + Duration::from_millis(300)),
        w,
        paths(&["v/ep2.mkv"]),
    );
    assert_eq!(plan, OpenPlan::Merge(paths(&["v/ep2.mkv", "v/ep10.mkv"])));
    // The window restarts at every request: a slow chain of arrivals is still one burst.
    let plan = plan_open(
        &mut burst,
        Some(t0 + Duration::from_millis(1700)),
        w,
        paths(&["v/ep1.mkv", "V/EP2.MKV"]),
    );
    assert_eq!(
        plan,
        OpenPlan::Merge(paths(&["v/ep1.mkv", "v/ep2.mkv", "v/ep10.mkv"]))
    );
}

#[test]
fn a_late_or_manual_request_replaces_the_playlist() {
    let t0 = Instant::now();
    let mut burst = OpenBurst::default();
    let w = OPEN_BURST_WINDOW;
    plan_open(&mut burst, Some(t0), w, paths(&["a.mkv"]));
    assert_eq!(
        plan_open(
            &mut burst,
            Some(t0 + w + Duration::from_millis(1)),
            w,
            paths(&["b.mkv"])
        ),
        OpenPlan::Replace(paths(&["b.mkv"]))
    );
    assert_eq!(
        plan_open(&mut burst, Some(t0 + w), w, paths(&["c.mkv"])),
        OpenPlan::Merge(paths(&["b.mkv", "c.mkv"])),
        "inside the window of the last one"
    );
    assert_eq!(
        plan_open(&mut burst, None, w, paths(&["d.mkv"])),
        OpenPlan::Replace(paths(&["d.mkv"]))
    );
    assert_eq!(
        plan_open(&mut burst, Some(t0 + w), w, paths(&["e.mkv"])),
        OpenPlan::Replace(paths(&["e.mkv"])),
        "a manual open ends the burst"
    );
}

#[test]
fn a_request_stamped_before_the_previous_one_still_joins() {
    let t0 = Instant::now();
    let mut burst = OpenBurst::default();
    plan_open(
        &mut burst,
        Some(t0 + Duration::from_millis(400)),
        OPEN_BURST_WINDOW,
        paths(&["a.mkv"]),
    );
    let plan = plan_open(&mut burst, Some(t0), OPEN_BURST_WINDOW, paths(&["b.mkv"]));
    assert_eq!(plan, OpenPlan::Merge(paths(&["a.mkv", "b.mkv"])));
}

#[test]
fn a_refused_open_is_not_reported_as_a_lost_file() {
    use lanterna_core::CoreError;
    assert!(matches!(
        open_failure(&CoreError::OpenRefused("not a file: d".into())),
        CoreEvent::OpenRefused(OpenFailure::Refused, _)
    ));
    assert!(matches!(
        open_failure(&CoreError::UnsupportedRaw {
            maker: "RED".into()
        }),
        CoreEvent::OpenRefused(OpenFailure::UnsupportedRaw { maker }, _) if maker == "RED"
    ));
    assert!(matches!(
        open_failure(&CoreError::InvalidModel("x".into())),
        CoreEvent::OpenRefused(OpenFailure::InvalidModel, _)
    ));
    assert!(matches!(
        open_failure(&CoreError::Io("disk".into())),
        CoreEvent::Error(_)
    ));
}

#[test]
fn a_left_out_part_of_a_request_only_informs() {
    use lanterna_core::library::playlist::OpenNotice;
    let event = open_notice_event(OpenNotice::AddressWithFiles);
    assert!(
        matches!(&event, CoreEvent::OpenNotice(text) if text == "cannot open an address together with files"),
        "a notice must not be an error: that would drop the file that plays"
    );
}

#[test]
fn a_step_that_loads_nothing_tells_the_shell_to_stop_waiting() {
    assert!(step_outcome(&Ok(true)).is_none());
    assert!(matches!(
        step_outcome(&Ok(false)),
        Some(CoreEvent::NotOpened)
    ));
    assert!(matches!(
        step_outcome(&Err(lanterna_core::CoreError::OpenRefused("x".into()))),
        Some(CoreEvent::NotOpened)
    ));
}
