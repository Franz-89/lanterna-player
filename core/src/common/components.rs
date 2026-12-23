//! The list of bundled libraries in the licence README that ships with the app, as shown in the About panel.

use crate::common::text::{TemplateMode, format_template};
use crate::input::Texts;

/// A bundled library as listed in the licence README.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub name: String,
    pub version: String,
    pub licence: String,
}

impl Component {
    /// The second line of a list entry: version and licence.
    pub fn detail(&self, text: Texts) -> String {
        match (self.version.is_empty(), self.licence.is_empty()) {
            (false, false) => format_template(
                text("about_component_detail"),
                &[
                    ("version", &self.version),
                    ("separator", text("about_component_separator")),
                    ("licence", &self.licence),
                ],
                TemplateMode::SinglePass,
            ),
            (false, true) => self.version.clone(),
            (true, _) => self.licence.clone(),
        }
    }

    /// Everything on one line, for assistive technology.
    pub fn spoken(&self, text: Texts) -> String {
        let parts: Vec<&str> = [self.version.as_str(), self.licence.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        if parts.is_empty() {
            return self.name.clone();
        }
        format_template(
            text("about_component_spoken"),
            &[
                ("name", &self.name),
                ("detail", &parts.join(text("about_spoken_separator"))),
            ],
            TemplateMode::SinglePass,
        )
    }
}

/// Reads the component lines of the licence README: `name version (licence)  source-url`. Lines
/// without a URL (the introduction, the table header) are ignored. A commit id used as version is
/// shortened to seven characters and only the first licence of a list is kept.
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
    let version = if version.len() >= 20 && version.chars().all(|c| c.is_ascii_hexdigit()) {
        &version[..7]
    } else {
        version
    };
    // "MIT; Rust crates ..." and "LGPL-2.1-or-later, -Dgpl=false" are long: the first licence says enough.
    let licence = inside.split([',', ';']).next().unwrap_or(inside).trim();
    Some(Component {
        name: name.to_string(),
        version: version.to_string(),
        licence: licence.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const README: &str = "libmpv-2.dll for Lanterna (Windows x64), built from unmodified source releases\n\
Component (licence)                                      Source\n\
mpv 0.42.0 (LGPL-2.1-or-later, -Dgpl=false)           https://github.com/mpv-player/mpv/archive/v0.42.0.tar.gz\n\
libass 0.17.5 (ISC)                                https://github.com/libass/libass/x.tar.xz\n\
  glslang d1af4663be4afac702c852479b233a93272165b9 (BSD-3-Clause, Apache-2.0, MIT parts)  https://github.com/KhronosGroup/glslang/x.tar.gz\n\
uchardet 0.0.8 (MPL-1.1 / GPL-2.0+ / LGPL-2.1+, used under LGPL-2.1+)  https://www.freedesktop.org/x.tar.xz\n\
libdovi 3.4.0 (MIT; Rust crates dolby_vision, bitvec ... MIT/Apache-2.0)  https://github.com/quietvoid/x.tar.gz\n";

    #[test]
    fn the_readme_lines_become_components() {
        let c = parse_components(README);
        assert_eq!(c.len(), 5, "intro and header lines are skipped");
        assert_eq!(
            c[0],
            Component {
                name: "mpv".into(),
                version: "0.42.0".into(),
                licence: "LGPL-2.1-or-later".into()
            }
        );
        assert_eq!(
            c[1],
            Component {
                name: "libass".into(),
                version: "0.17.5".into(),
                licence: "ISC".into()
            }
        );
        assert_eq!(c[2].version, "d1af466", "commit ids are shortened");
        assert_eq!(c[3].licence, "MPL-1.1 / GPL-2.0+ / LGPL-2.1+");
        assert_eq!(c[4].licence, "MIT");
        assert!(parse_components("").is_empty());
    }

    #[test]
    fn lines_that_are_not_components_are_skipped() {
        for line in [
            "no url (MIT)",
            "name 1.0 MIT https://x",
            "name 1.0 )MIT( https://x",
            " (MIT) https://x",
            "https://x",
        ] {
            assert!(parse_components(line).is_empty(), "{line}");
        }
    }

    #[test]
    fn a_name_without_a_version_keeps_an_empty_version() {
        let c = parse_components("zlib (Zlib) https://zlib.net/x.tar.gz");
        assert_eq!(
            c,
            [Component {
                name: "zlib".into(),
                version: String::new(),
                licence: "Zlib".into()
            }]
        );
    }

    #[test]
    fn only_long_hexadecimal_versions_are_shortened() {
        let c = parse_components(
            "a 0123456789abcdef0123 (MIT) https://x\nb 0123456789abcdef012 (MIT) https://x\nc 0123456789abcdef0123g (MIT) https://x",
        );
        assert_eq!(c[0].version, "0123456");
        assert_eq!(c[1].version, "0123456789abcdef012");
        assert_eq!(c[2].version, "0123456789abcdef0123g");
    }
}
