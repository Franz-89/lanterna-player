use super::*;

fn plan(position: f64, duration: f64, covered: &[(f64, f64)]) -> Option<(f64, f64)> {
    next_chunk(&PlanRequest {
        complete_whole_file: false,
        ..PlanRequest::new(position, duration, covered)
    })
}

#[test]
fn starts_at_the_position_with_a_two_second_backtrack() {
    assert_eq!(plan(0.0, 600.0, &[]), Some((0.0, 30.0)));
    assert_eq!(plan(100.0, 600.0, &[]), Some((98.0, 128.0)));
}

#[test]
fn continues_after_what_is_covered() {
    assert_eq!(plan(0.0, 600.0, &[(0.0, 30.0)]), Some((30.0, 60.0)));
    assert_eq!(plan(100.0, 600.0, &[(90.0, 130.0)]), Some((130.0, 160.0)));
}

#[test]
fn chunk_ends_where_the_next_covered_range_starts() {
    assert_eq!(
        plan(0.0, 600.0, &[(0.0, 10.0), (25.0, 40.0)]),
        Some((10.0, 25.0))
    );
}

#[test]
fn a_seek_into_an_uncovered_area_restarts_there() {
    let covered = [(0.0, 300.0)];
    assert_eq!(plan(1000.0, 3600.0, &covered), Some((998.0, 1028.0)));
}

#[test]
fn stops_when_the_lookahead_is_covered() {
    assert_eq!(plan(0.0, 3600.0, &[(0.0, 300.0)]), None);
    assert_eq!(plan(0.0, 3600.0, &[(0.0, 299.0)]), Some((299.0, 329.0)));
}

#[test]
fn stops_at_the_end_and_takes_the_last_scrap() {
    assert_eq!(plan(0.0, 100.0, &[(0.0, 100.0)]), None);
    assert_eq!(plan(0.0, 100.0, &[(0.0, 99.9)]), None);
    assert_eq!(plan(0.0, 30.5, &[]), Some((0.0, 30.5)));
    assert_eq!(plan(90.0, 100.0, &[]), Some((88.0, 100.0)));
}

#[test]
fn in_flight_is_not_planned_twice() {
    let req = PlanRequest {
        in_flight: Some((0.0, 30.0)),
        complete_whole_file: false,
        ..PlanRequest::new(0.0, 600.0, &[])
    };
    assert_eq!(next_chunk(&req), Some((30.0, 60.0)));
}

#[test]
fn completes_the_file_from_the_start_only_when_asked() {
    let covered = [(98.0, 600.0)];
    let mut req = PlanRequest::new(100.0, 600.0, &covered);
    assert_eq!(next_chunk(&req), Some((0.0, 30.0)));
    req.complete_whole_file = false;
    assert_eq!(next_chunk(&req), None);
    // The two seconds before a covered start are still cut as a short chunk.
    let covered = [(100.0, 600.0)];
    assert_eq!(plan(100.0, 600.0, &covered), Some((98.0, 100.0)));
    let covered = [(0.0, 600.0)];
    assert_eq!(next_chunk(&PlanRequest::new(100.0, 600.0, &covered)), None);
}

#[test]
fn bad_input_gives_nothing() {
    assert_eq!(plan(0.0, 0.0, &[]), None);
    assert_eq!(plan(0.0, f64::NAN, &[]), None);
    assert_eq!(plan(f64::NAN, 100.0, &[]), Some((0.0, 30.0)));
    assert_eq!(plan(500.0, 100.0, &[]), Some((98.0, 100.0)));
    let req = PlanRequest {
        chunk_len: 0.0,
        ..PlanRequest::new(0.0, 100.0, &[])
    };
    assert_eq!(next_chunk(&req), None);
}

#[test]
fn merge_ranges_joins_overlaps_and_near_neighbours() {
    let merged = merge_ranges(
        vec![
            (10.0, 20.0),
            (0.0, 5.0),
            (5.1, 8.0),
            (19.0, 25.0),
            (f64::NAN, 1.0),
            (3.0, 3.0),
        ],
        0.25,
    );
    assert_eq!(merged, vec![(0.0, 8.0), (10.0, 25.0)]);
}

#[test]
fn clip_shifts_and_cuts_at_the_chunk_edges() {
    let segments = vec![
        Cue::new(-0.5, 2.0, "a"),
        Cue::new(28.0, 33.0, "b"),
        Cue::new(31.0, 32.0, "c"),
        Cue::new(29.99, 30.5, "d"),
    ];
    let cues = clip_to_chunk(segments, 60.0, 90.0);
    let got: Vec<_> = cues
        .iter()
        .map(|c| (c.start, c.end, c.text.as_str()))
        .collect();
    assert_eq!(got, [(60.0, 62.0, "a"), (88.0, 90.0, "b")]);
}

#[test]
fn a_chunk_is_done_except_for_the_lines_that_could_not_be_translated() {
    assert_eq!(done_ranges((0.0, 30.0), &[]), [(0.0, 30.0)]);
    assert_eq!(
        done_ranges((0.0, 30.0), &[(10.0, 12.0)]),
        [(0.0, 10.0), (12.0, 30.0)]
    );
    assert_eq!(
        done_ranges((0.0, 30.0), &[(20.0, 22.0), (3.0, 4.0), (21.0, 24.0)]),
        [(0.0, 3.0), (4.0, 20.0), (24.0, 30.0)]
    );
    // A line that sticks out of the chunk, or fills it, leaves nothing or only the rest.
    assert_eq!(
        done_ranges((10.0, 20.0), &[(8.0, 12.0), (19.0, 25.0)]),
        [(12.0, 19.0)]
    );
    assert!(done_ranges((10.0, 12.0), &[(10.0, 12.0)]).is_empty());
}

#[test]
fn coverage_percent_counts_the_covered_seconds() {
    assert_eq!(coverage_percent(&[], 600.0), 0);
    assert_eq!(coverage_percent(&[(0.0, 30.0), (100.0, 160.0)], 600.0), 15);
    assert_eq!(coverage_percent(&[(0.0, 600.0)], 600.0), 100);
    assert_eq!(
        coverage_percent(&[(590.0, 700.0)], 600.0),
        1,
        "the part beyond the end does not count"
    );
    assert_eq!(coverage_percent(&[(0.0, 10.0)], 0.0), 0);
    assert_eq!(coverage_percent(&[(0.0, 10.0)], f64::NAN), 0);
    assert_eq!(
        coverage_percent(&[(0.0, 299.9)], 600.0),
        49,
        "rounded down: 100 means done"
    );
}

#[test]
fn the_realtime_factor_ignores_short_chunks() {
    assert_eq!(realtime_factor(30.0, 3.0), Some(10.0));
    assert_eq!(realtime_factor(5.0, 1.0), None);
    assert_eq!(realtime_factor(30.0, 0.0), None);
}

#[test]
fn gaps_are_what_is_not_covered() {
    assert_eq!(gaps(&[], 100.0), [(0.0, 100.0)]);
    assert_eq!(
        gaps(&[(0.0, 30.0), (60.0, 90.0)], 100.0),
        [(30.0, 60.0), (90.0, 100.0)]
    );
    assert!(gaps(&[(0.0, 100.0)], 100.0).is_empty());
}
