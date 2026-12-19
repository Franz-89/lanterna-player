//! The bundled libraries listed in the licence README, for the About panel.

use lanterna_core::common::components as core;

/// A bundled library as listed in the licence README.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LicenceComponent {
    pub name: String,
    pub version: String,
    pub licence: String,
}

/// Reads the component lines of the licence README (`name version (licence)  source-url`); lines without a
/// URL are ignored.
#[uniffi::export]
pub fn parse_licence_components(readme: String) -> Vec<LicenceComponent> {
    core::parse_components(&readme)
        .into_iter()
        .map(|c| LicenceComponent {
            name: c.name,
            version: c.version,
            licence: c.licence,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readme_lines_become_components() {
        let c = parse_licence_components(
            "intro\nmpv 0.42.0 (LGPL-2.1-or-later, x)  https://example.org/a.tar.gz\n".into(),
        );
        assert_eq!(
            c,
            [LicenceComponent {
                name: "mpv".into(),
                version: "0.42.0".into(),
                licence: "LGPL-2.1-or-later".into()
            }]
        );
    }
}
