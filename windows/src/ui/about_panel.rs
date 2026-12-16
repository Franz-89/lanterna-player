//! The "About" panel: version, credits and the third-party licences, on the right edge of the window
//! with the same glass look, size and animation as the settings panel. Like it, the panel knows
//! nothing about windows: the application feeds it the data and performs what it asks for.

use windows_numerics::Matrix3x2;

use super::empty;
use super::gfx::{Align, Canvas, Result};
use super::widgets::glyph;
use crate::strings;
use crate::theme;
use crate::util::Rect;

/// A bundled library as listed in `licenses\README.txt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub name: String,
    pub version: String,
    pub licence: String,
}

impl Component {
    /// The second line of a list entry: version and licence.
    pub fn detail(&self) -> String {
        match (self.version.is_empty(), self.licence.is_empty()) {
            (false, false) => format!("{} \u{b7} {}", self.version, self.licence),
            (false, true) => self.version.clone(),
            (true, false) => self.licence.clone(),
            (true, true) => String::new(),
        }
    }

    /// Everything on one line, for assistive technology.
    pub fn spoken(&self) -> String {
        let detail = self.detail().replace(" \u{b7} ", ", ");
        if detail.is_empty() { self.name.clone() } else { format!("{}, {detail}", self.name) }
    }
}

/// Reads the component lines of `licenses\README.txt`: `name version (licence)  source-url`. Lines
/// without a URL (the introduction, the table header) are ignored.
pub fn parse_components(readme: &str) -> Vec<Component> {
    readme.lines().filter_map(parse_line).collect()
}

fn parse_line(line: &str) -> Option<Component> {
    let line = line.trim();
    let url_at = line.find("http://").or_else(|| line.find("https://"))?;
    let head = line[..url_at].trim_end();
    let open = head.find(" (")?;
    let close = head.rfind(')')?;
    if close <= open {
        return None;
    }
    let (before, inside) = (head[..open].trim(), &head[open + 2..close]);
    let (name, version) = match before.rsplit_once(char::is_whitespace) {
        Some((n, v)) => (n.trim(), v.trim()),
        None => (before, ""),
    };
    if name.is_empty() {
        return None;
    }
    // A commit id is too long to read: keep its start.
    let version = if version.len() >= 20 && version.chars().all(|c| c.is_ascii_hexdigit()) { &version[..7] } else { version };
    // "MIT; Rust crates ..." and "LGPL-2.1-or-later, -Dgpl=false" are long: the first licence says enough.
    let licence = inside.split([',', ';']).next().unwrap_or(inside).trim();
    Some(Component { name: name.to_string(), version: version.to_string(), licence: licence.to_string() })
}

/// A clickable part of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Close,
    Licences,
    Notices,
}

/// What the panel asks the application to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    None,
    Close,
    OpenLicences,
    OpenNotices,
}

/// Keys the panel reacts to besides the focus keys of the settings panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    Line(i32),
    Page(i32),
    Home,
    End,
}

const ITEM_H: f32 = 44.0;
const LINE: f32 = 48.0;
const BUTTON_H: f32 = 40.0;
const BUTTON_GAP: f32 = 8.0;
const LANTERN_K: f32 = 0.62;

pub struct AboutPanel {
    pub version: String,
    pub components: Vec<Component>,
    /// The licences folder exists: the "open" button is offered.
    pub has_licences: bool,
    /// `THIRD-PARTY-NOTICES.txt` exists: its button is offered.
    pub has_notices: bool,
    pub scroll: f32,
    pub height: f32,
    pub hot: Option<Part>,
    pub pressed: Option<Part>,
    pub focus: Part,
    pub focus_visible: bool,
}

/// Panel-local positions of everything below the header, unscrolled.
struct Layout {
    licences: Option<Rect>,
    notices: Option<Rect>,
    separator_y: f32,
    heading_y: f32,
    list_y: f32,
}

impl AboutPanel {
    pub fn new(components: Vec<Component>, has_licences: bool, has_notices: bool, height: f32) -> AboutPanel {
        let mut p = AboutPanel {
            version: env!("CARGO_PKG_VERSION").to_string(),
            components, has_licences, has_notices, scroll: 0.0, height, hot: None, pressed: None,
            focus: Part::Close, focus_visible: false,
        };
        p.focus = p.stops()[1.min(p.stops().len() - 1)];
        p
    }

    fn inner_w() -> f32 {
        theme::SETTINGS_W - 2.0 * theme::SETTINGS_PAD
    }

    pub fn close_rect() -> Rect {
        Rect::new(theme::SETTINGS_W - theme::SETTINGS_PAD - 36.0, 18.0, 36.0, 36.0)
    }

    fn layout(&self) -> Layout {
        let x = theme::SETTINGS_PAD;
        let mut y = 250.0;
        let mut button = |present: bool| {
            present.then(|| {
                let r = Rect::new(x, y, Self::inner_w(), BUTTON_H);
                y += BUTTON_H + BUTTON_GAP;
                r
            })
        };
        let licences = button(self.has_licences);
        let notices = button(self.has_notices);
        let separator_y = y + 6.0;
        Layout { licences, notices, separator_y, heading_y: separator_y + 14.0, list_y: separator_y + 14.0 + 30.0 }
    }

    /// The text lines of the list: one per component, or the fallback when there are none.
    pub fn item_texts(&self) -> Vec<String> {
        if self.components.is_empty() {
            vec![strings::ABOUT_NO_LICENSES.to_string()]
        } else {
            self.components.iter().map(Component::spoken).collect()
        }
    }

    fn item_h(&self) -> f32 {
        if self.components.is_empty() { 30.0 } else { ITEM_H }
    }

    pub fn content_height(&self) -> f32 {
        self.layout().list_y + self.item_texts().len() as f32 * self.item_h() + 16.0
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.height).max(0.0)
    }

    pub fn set_height(&mut self, height: f32) {
        self.height = height;
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll = (self.scroll + delta).clamp(0.0, self.max_scroll());
    }

    pub fn scroll_key(&mut self, s: Scroll) {
        let view = (self.height - theme::SETTINGS_HEADER_H - 8.0).max(0.0);
        match s {
            Scroll::Line(d) => self.scroll_by(d as f32 * LINE),
            Scroll::Page(d) => self.scroll_by(d as f32 * (view - LINE).max(LINE)),
            Scroll::Home => self.scroll = 0.0,
            Scroll::End => self.scroll = self.max_scroll(),
        }
    }

    /// Rectangle of a part, scrolled (the close button is fixed).
    pub fn part_rect(&self, part: Part) -> Option<Rect> {
        let l = self.layout();
        let shift = |r: Option<Rect>| r.map(|r| Rect { y: r.y - self.scroll, ..r });
        match part {
            Part::Close => Some(Self::close_rect()),
            Part::Licences => shift(l.licences),
            Part::Notices => shift(l.notices),
        }
    }

    /// Rectangle of the version line (scrolled).
    pub fn version_rect(&self) -> Rect {
        Rect::new(theme::SETTINGS_PAD, 186.0 - self.scroll, Self::inner_w(), 22.0)
    }

    /// Rectangle of list entry `i` (scrolled).
    pub fn item_rect(&self, i: usize) -> Rect {
        Rect::new(theme::SETTINGS_PAD, self.layout().list_y + i as f32 * self.item_h() - self.scroll, Self::inner_w(), self.item_h())
    }

    /// True when a scrolled rectangle shows at least partly under the header.
    pub fn is_visible(&self, r: Rect) -> bool {
        r.bottom() > theme::SETTINGS_HEADER_H && r.y < self.height - 8.0
    }

    pub fn parts(&self) -> Vec<(Part, Rect)> {
        [Part::Close, Part::Licences, Part::Notices].into_iter().filter_map(|p| self.part_rect(p).map(|r| (p, r))).collect()
    }

    /// The part under a panel-local point; controls scrolled under the header are not clickable there.
    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        let in_rows = y >= theme::SETTINGS_HEADER_H && y < self.height - 8.0;
        self.parts().into_iter().find(|(p, r)| r.contains(x, y) && (*p == Part::Close || in_rows)).map(|(p, _)| p)
    }

    pub fn stops(&self) -> Vec<Part> {
        self.parts().into_iter().map(|(p, _)| p).collect()
    }

    fn move_focus(&mut self, delta: i32) {
        let stops = self.stops();
        let at = stops.iter().position(|s| *s == self.focus).unwrap_or(0) as i32;
        self.focus = stops[(at + delta).rem_euclid(stops.len() as i32) as usize];
        self.focus_visible = true;
        self.scroll_to_focus();
    }

    fn scroll_to_focus(&mut self) {
        let Some(r) = self.part_rect(self.focus).filter(|_| self.focus != Part::Close) else { return };
        let (top, h) = (r.y + self.scroll, r.h);
        if top - self.scroll < theme::SETTINGS_HEADER_H {
            self.scroll = top - theme::SETTINGS_HEADER_H - 10.0;
        } else if top + h - self.scroll > self.height - 8.0 {
            self.scroll = top + h - self.height + 8.0;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn activate(part: Part) -> Outcome {
        match part {
            Part::Close => Outcome::Close,
            Part::Licences => Outcome::OpenLicences,
            Part::Notices => Outcome::OpenNotices,
        }
    }

    /// Activates a part with the pointer.
    pub fn click(&mut self, part: Part) -> Outcome {
        self.focus_visible = false;
        self.focus = part;
        Self::activate(part)
    }

    /// Handles a focus or activation key (arrows scroll the list).
    pub fn key(&mut self, key: super::settings_panel::PanelKey) -> Outcome {
        use super::settings_panel::PanelKey;
        match key {
            PanelKey::Tab { backwards } => self.move_focus(if backwards { -1 } else { 1 }),
            PanelKey::Left => self.move_focus(-1),
            PanelKey::Right => self.move_focus(1),
            PanelKey::Up => self.scroll_key(Scroll::Line(-1)),
            PanelKey::Down => self.scroll_key(Scroll::Line(1)),
            PanelKey::Activate => {
                self.focus_visible = true;
                return Self::activate(self.focus);
            }
        }
        Outcome::None
    }

    // ------------------------------------------------------------------ drawing

    fn highlight(&self, part: Part) -> Option<theme::Color> {
        if self.pressed == Some(part) {
            Some(theme::PRESSED_BG)
        } else if self.hot == Some(part) {
            Some(theme::HOVER_BG)
        } else {
            None
        }
    }

    pub fn draw(&self, c: &Canvas) -> Result<()> {
        let w = theme::SETTINGS_W;
        let x = theme::SETTINGS_PAD;
        let head = theme::SETTINGS_HEADER_H;
        c.text(strings::MENU_ABOUT, Rect::new(x, 18.0, w - 2.0 * x - 44.0, 36.0), &c.fonts.title, theme::TEXT);
        let close = Self::close_rect();
        c.fill_rrect(close, close.h / 2.0, self.highlight(Part::Close).unwrap_or(theme::BUTTON_BG));
        c.stroke_rrect(close, close.h / 2.0, c.hairline(), theme::BUTTON_BORDER);
        c.icon(glyph::CLOSE, close, theme::CHEVRON_SIZE, theme::ICON);
        if self.focus_visible && self.focus == Part::Close {
            c.focus(close, close.h / 2.0);
        }
        c.fill_rrect(Rect::new(x, head - 10.0, Self::inner_w(), c.hairline()), 0.0, theme::BUTTON_BORDER);

        let viewport = (self.height - head - 8.0).max(0.0);
        c.push_clip(Rect::new(0.0, head, w, viewport));
        let result = self.draw_content(c);
        c.pop_clip();
        if self.max_scroll() > 0.0 {
            let h = viewport * viewport / (viewport + self.max_scroll());
            let y = head + (viewport - h) * self.scroll / self.max_scroll();
            c.fill_rrect(Rect::new(w - 9.0, y, 3.0, h), 1.5, theme::SLIDER_BUFFERED);
        }
        result
    }

    fn draw_content(&self, c: &Canvas) -> Result<()> {
        let x = theme::SETTINGS_PAD;
        let iw = Self::inner_w();
        let sy = self.scroll;
        let l = self.layout();

        // The lantern of the empty state, scaled down, centred on the panel.
        let mut base = Matrix3x2::default();
        // SAFETY: plain query of the device context's transform, inside BeginDraw/EndDraw.
        unsafe { c.dc.GetTransform(&mut base) };
        let k = LANTERN_K;
        let tx = theme::SETTINGS_W / 2.0 - theme::LANTERN_SIZE / 2.0 * k;
        let ty = 84.0 - sy - theme::LANTERN_TOP * k;
        let scaled = Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: base.m31 + base.m11 * tx, m32: base.m32 + base.m22 * ty };
        // SAFETY: the transform is restored below, also when the drawing fails.
        unsafe { c.dc.SetTransform(&scaled) };
        let lantern = empty::lantern(c);
        // SAFETY: as above.
        unsafe { c.dc.SetTransform(&base) };
        lantern?;

        c.text(strings::APP_NAME, Rect::new(x, 140.0 - sy, iw, 44.0), &c.fonts.empty_name, theme::TEXT);
        c.text(&format!("{} {}", strings::ABOUT_VERSION, self.version), self.version_rect(), &c.fonts.empty_hint, theme::TEXT_DIM);
        c.text(strings::ABOUT_TAGLINE, Rect::new(x, 212.0 - sy, iw, 24.0), &c.fonts.empty_hint, theme::TEXT);

        let radius = theme::CONTROL_RADIUS;
        for (part, label) in [(Part::Licences, strings::ABOUT_OPEN_LICENSES), (Part::Notices, strings::ABOUT_OPEN_NOTICES)] {
            let Some(r) = self.part_rect(part) else { continue };
            c.fill_rrect(r, radius, self.highlight(part).unwrap_or(theme::BUTTON_BG));
            c.stroke_rrect(r, radius, c.hairline(), theme::BUTTON_BORDER);
            c.stroke_rrect(r.inflate(-1.0, -1.0), radius - 1.0, 1.0, theme::Color::black(0.15));
            c.label(label, r, Align::Center, theme::TEXT);
            if self.focus_visible && self.focus == part {
                c.focus(r, radius);
            }
        }

        c.fill_rrect(Rect::new(x, l.separator_y - sy, iw, c.hairline()), 0.0, theme::BUTTON_BORDER);
        c.text(strings::ABOUT_COMPONENTS, Rect::new(x, l.heading_y - sy, iw, 22.0), &c.fonts.body, theme::TEXT);

        if self.components.is_empty() {
            c.text(strings::ABOUT_NO_LICENSES, self.item_rect(0), &c.fonts.note, theme::TEXT_DIM);
            return Ok(());
        }
        for (i, comp) in self.components.iter().enumerate() {
            let r = self.item_rect(i);
            if !self.is_visible(r) {
                continue;
            }
            c.text(&comp.name, Rect::new(r.x, r.y + 3.0, r.w, 20.0), &c.fonts.body, theme::TEXT);
            c.text(&comp.detail(), Rect::new(r.x, r.y + 22.0, r.w, 18.0), &c.fonts.note, theme::TEXT_DIM);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::settings_panel::PanelKey;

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
        assert_eq!(c[0], Component { name: "mpv".into(), version: "0.42.0".into(), licence: "LGPL-2.1-or-later".into() });
        assert_eq!(c[2].version, "d1af466", "commit ids are shortened");
        assert_eq!(c[3].licence, "MPL-1.1 / GPL-2.0+ / LGPL-2.1+");
        assert_eq!(c[4].licence, "MIT");
        assert_eq!(c[1].detail(), "0.17.5 \u{b7} ISC");
        assert_eq!(c[1].spoken(), "libass, 0.17.5, ISC");
        assert!(parse_components("").is_empty());
    }

    #[test]
    fn the_real_readme_parses_when_present() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../vendor/libmpv/licenses/README.txt");
        if let Ok(text) = std::fs::read_to_string(path) {
            let c = parse_components(&text);
            assert!(c.iter().any(|c| c.name == "mpv" && c.licence.starts_with("LGPL")), "{c:?}");
            assert!(c.len() > 15);
        }
    }

    #[test]
    fn buttons_follow_what_is_available() {
        let both = AboutPanel::new(comps(), true, true, 700.0);
        assert_eq!(both.stops(), vec![Part::Close, Part::Licences, Part::Notices]);
        assert_eq!(both.focus, Part::Licences, "the first button has the focus");
        let none = AboutPanel::new(Vec::new(), false, false, 700.0);
        assert_eq!(none.stops(), vec![Part::Close]);
        assert_eq!(none.item_texts(), vec![strings::ABOUT_NO_LICENSES.to_string()]);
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
        assert!(r.y >= theme::SETTINGS_HEADER_H && r.bottom() <= 300.0, "{r:?}");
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
}
