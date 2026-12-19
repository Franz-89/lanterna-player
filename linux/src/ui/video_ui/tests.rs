use super::*;

#[test]
fn the_loop_message_names_the_points() {
    strings::set_language(strings::Lang::En);
    assert_eq!(ab_text(AbLoop::Off), "A-B repeat cleared");
    assert_eq!(ab_text(AbLoop::Point(83.0)), "A: 01:23");
    assert_eq!(
        ab_text(AbLoop::Range(83.0, 130.0)),
        "A-B: 01:23 \u{2013} 02:10"
    );
}
