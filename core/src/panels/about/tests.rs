use super::*;
use crate::common::components::parse_components;
use crate::panels::tests::t;

const README: &str = "libmpv-2.dll for Lanterna (Windows x64), built from unmodified source releases\n\
Component (licence)                                      Source\n\
mpv 0.42.0 (LGPL-2.1-or-later, -Dgpl=false)           https://github.com/mpv-player/mpv/archive/v0.42.0.tar.gz\n\
libass 0.17.5 (ISC)                                https://github.com/libass/libass/x.tar.xz\n\
  glslang d1af4663be4afac702c852479b233a93272165b9 (BSD-3-Clause, Apache-2.0, MIT parts)  https://github.com/KhronosGroup/glslang/x.tar.gz\n\
uchardet 0.0.8 (MPL-1.1 / GPL-2.0+ / LGPL-2.1+, used under LGPL-2.1+)  https://www.freedesktop.org/x.tar.xz\n\
libdovi 3.4.0 (MIT; Rust crates dolby_vision, bitvec ... MIT/Apache-2.0)  https://github.com/quietvoid/x.tar.gz\n";

fn comps() -> Vec<Component> {
    parse_components(README)
}

#[test]
fn entries_show_version_and_licence() {
    let c = comps();
    assert_eq!(c[1].detail(&t), "0.17.5 \u{b7} ISC");
    assert_eq!(c[1].spoken(&t), "libass, 0.17.5, ISC");
    let component = |version: &str, licence: &str| Component {
        name: "x".into(),
        version: version.into(),
        licence: licence.into(),
    };
    let spoken = |version: &str, licence: &str| component(version, licence).spoken(&t);
    assert_eq!(component("", "").detail(&t), "");
    assert_eq!(spoken("1.3", ""), "x, 1.3");
    assert_eq!(spoken("", "MIT"), "x, MIT");
    assert_eq!(spoken("", ""), "x", "no comma after a bare name");
    // What looks like a separator inside the data stays.
    assert_eq!(spoken("1", "A \u{b7} B"), "x, 1, A \u{b7} B");
}

#[test]
fn buttons_follow_what_is_available() {
    let both = AboutPanel::new("1.0", comps(), true, true, 700.0);
    assert_eq!(
        both.stops(),
        vec![Part::Close, Part::Licences, Part::Notices]
    );
    assert_eq!(both.focus, Part::Licences, "the first button has the focus");
    let none = AboutPanel::new("1.0", Vec::new(), false, false, 700.0);
    assert_eq!(none.stops(), vec![Part::Close]);
    assert_eq!(
        none.item_texts(&t),
        vec![t("about_no_licenses").to_string()]
    );
    let only_notes = AboutPanel::new("1.0", comps(), false, true, 700.0);
    assert!(only_notes.part_rect(Part::Licences).is_none());
    assert_eq!(only_notes.part_rect(Part::Notices).unwrap().y, 250.0);
}

#[test]
fn keyboard_moves_focus_activates_and_scrolls() {
    let mut p = AboutPanel::new("1.0", comps(), true, true, 300.0);
    assert_eq!(p.key(PanelKey::Activate), Outcome::OpenLicences);
    p.key(PanelKey::Tab { backwards: false });
    assert_eq!(p.focus, Part::Notices);
    assert_eq!(p.key(PanelKey::Activate), Outcome::OpenNotices);
    p.key(PanelKey::Tab { backwards: false });
    assert_eq!(p.focus, Part::Close, "the focus wraps");
    assert_eq!(p.key(PanelKey::Activate), Outcome::Close);
    assert!(p.max_scroll() > 0.0);
    p.scroll = 0.0;
    p.key(PanelKey::Down);
    assert_eq!(p.scroll, WHEEL_STEP);
    p.scroll_key(Scroll::End);
    assert_eq!(p.scroll, p.max_scroll());
    p.scroll_key(Scroll::Home);
    assert_eq!(p.scroll, 0.0);
}

#[test]
fn focusing_a_scrolled_away_button_brings_it_back() {
    let mut p = AboutPanel::new("1.0", comps(), true, true, 300.0);
    p.scroll_key(Scroll::End);
    p.focus = Part::Close;
    p.key(PanelKey::Tab { backwards: false });
    let r = p.part_rect(Part::Licences).unwrap();
    assert!(r.y >= SETTINGS_HEADER_H && r.bottom() <= 300.0, "{r:?}");
}

#[test]
fn hit_testing_follows_the_scroll() {
    let mut p = AboutPanel::new("1.0", comps(), true, true, 700.0);
    let (cx, cy) = p.part_rect(Part::Notices).unwrap().center();
    assert_eq!(p.hit(cx, cy), Some(Part::Notices));
    let close = AboutPanel::close_rect();
    assert_eq!(p.hit(close.x + 4.0, close.y + 4.0), Some(Part::Close));
    p.height = 400.0;
    p.scroll_by(1000.0);
    assert_eq!(p.hit(cx, cy), None, "scrolled out of the way");
    p.scroll_by(-1000.0);
    assert_eq!(p.click(Part::Close), Outcome::Close);
    assert!(!p.focus_visible);
}
