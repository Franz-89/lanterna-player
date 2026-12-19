use super::*;
use crate::panels::settings::settings_panel::PanelKey;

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
fn the_readme_lines_become_components() {
    let c = comps();
    assert_eq!(c.len(), 5, "intro and header lines are skipped");
    assert_eq!(
        c[0],
        Component {
            name: "mpv".into(),
            version: "0.42.0".into(),
            licence: "LGPL-2.1-or-later".into()
        }
    );
    assert_eq!(c[2].version, "d1af466", "commit ids are shortened");
    assert_eq!(c[3].licence, "MPL-1.1 / GPL-2.0+ / LGPL-2.1+");
    assert_eq!(c[4].licence, "MIT");
    assert_eq!(c[1].detail(), "0.17.5 \u{b7} ISC");
    assert_eq!(c[1].spoken(), "libass, 0.17.5, ISC");
    assert!(parse_components("").is_empty());
}

#[test]
fn the_real_readme_parses_when_present() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../vendor/libmpv/licenses/README.txt"
    );
    if let Ok(text) = std::fs::read_to_string(path) {
        let c = parse_components(&text);
        assert!(
            c.iter()
                .any(|c| c.name == "mpv" && c.licence.starts_with("LGPL")),
            "{c:?}"
        );
        assert!(c.len() > 15);
    }
}

#[test]
fn buttons_follow_what_is_available() {
    let both = AboutPanel::new(comps(), true, true, 700.0);
    assert_eq!(
        both.stops(),
        vec![Part::Close, Part::Licences, Part::Notices]
    );
    assert_eq!(both.focus, Part::Licences, "the first button has the focus");
    let none = AboutPanel::new(Vec::new(), false, false, 700.0);
    assert_eq!(none.stops(), vec![Part::Close]);
    assert_eq!(
        none.item_texts(),
        vec![strings::about_no_licenses().to_string()]
    );
    let only_notes = AboutPanel::new(comps(), false, true, 700.0);
    assert!(only_notes.part_rect(Part::Licences).is_none());
    assert_eq!(only_notes.part_rect(Part::Notices).unwrap().y, 250.0);
}

#[test]
fn keyboard_moves_focus_activates_and_scrolls() {
    let mut p = AboutPanel::new(comps(), true, true, 300.0);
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
    assert_eq!(p.scroll, LINE);
    p.scroll_key(Scroll::End);
    assert_eq!(p.scroll, p.max_scroll());
    p.scroll_key(Scroll::Home);
    assert_eq!(p.scroll, 0.0);
}

#[test]
fn focusing_a_scrolled_away_button_brings_it_back() {
    let mut p = AboutPanel::new(comps(), true, true, 300.0);
    p.scroll_key(Scroll::End);
    p.focus = Part::Close;
    p.key(PanelKey::Tab { backwards: false });
    let r = p.part_rect(Part::Licences).unwrap();
    assert!(
        r.y >= theme::SETTINGS_HEADER_H && r.bottom() <= 300.0,
        "{r:?}"
    );
}

#[test]
fn hit_testing_follows_the_scroll() {
    let mut p = AboutPanel::new(comps(), true, true, 700.0);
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
