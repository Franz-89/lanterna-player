//! The notice of a Blender file shown without what only Blender can compute.

use crate::model3d::Warning;

/// How many modifier names the notice lists.
const NAMES_SHOWN: usize = 5;

/// Why the modifiers of a Blender file are not applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeReason {
    /// Blender is not installed.
    NoBlender,
    /// Lanterna cannot start programs of the system, so whether Blender is there does not count.
    Unreachable,
    /// Blender is installed but could not make the model.
    BlenderFailed,
    /// The file names network addresses, so Blender was not given it.
    NetworkPaths,
}

/// What the notice of a Blender file says, when something of it is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModifierNotice {
    /// The modifiers that are not applied, at most five, as written in the notice ("Subdivision, Mirror").
    pub names: String,
    pub reason: NoticeReason,
}

/// The notice for the warnings of a loaded model, or `None` when nothing of the file is left out.
pub fn modifier_notice(warnings: &[Warning]) -> Option<ModifierNotice> {
    let names = warnings.iter().find_map(|w| match w {
        Warning::MissingModifiers { names, .. } => Some(names),
        _ => None,
    })?;
    let mut shown: Vec<&str> = Vec::new();
    for name in names {
        if !shown.contains(&name.as_str()) {
            shown.push(name);
        }
    }
    let more = shown.len() > NAMES_SHOWN;
    shown.truncate(NAMES_SHOWN);
    let mut text = shown.join(", ");
    if more || text.is_empty() {
        text.push('…');
    }
    let has = |wanted: fn(&Warning) -> bool| warnings.iter().any(wanted);
    let reason = if has(|w| matches!(w, Warning::BlendNetworkPaths)) {
        NoticeReason::NetworkPaths
    } else if has(|w| matches!(w, Warning::BlenderFailed)) {
        NoticeReason::BlenderFailed
    } else if has(|w| matches!(w, Warning::BlenderUnreachable)) {
        NoticeReason::Unreachable
    } else {
        NoticeReason::NoBlender
    };
    Some(ModifierNotice {
        names: text,
        reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missing(names: &[&str]) -> Warning {
        Warning::MissingModifiers {
            objects: 2,
            names: names.iter().map(|n| (*n).to_string()).collect(),
        }
    }

    #[test]
    fn no_missing_modifiers_gives_no_notice() {
        assert_eq!(modifier_notice(&[]), None);
        assert_eq!(modifier_notice(&[Warning::BlenderFailed]), None);
    }

    #[test]
    fn at_most_five_distinct_names_are_listed() {
        let n = modifier_notice(&[missing(&["Subdivision", "Mirror", "Subdivision"])]).unwrap();
        assert_eq!(n.names, "Subdivision, Mirror");
        assert_eq!(n.reason, NoticeReason::NoBlender);
        let n = modifier_notice(&[missing(&["A", "B", "C", "D", "E"])]).unwrap();
        assert_eq!(n.names, "A, B, C, D, E");
        let n = modifier_notice(&[missing(&["A", "B", "C", "D", "E", "F"])]).unwrap();
        assert_eq!(n.names, "A, B, C, D, E…");
        assert_eq!(modifier_notice(&[missing(&[])]).unwrap().names, "…");
    }

    #[test]
    fn a_failed_blender_and_a_file_with_network_paths_are_told_apart() {
        let n = modifier_notice(&[Warning::BlenderFailed, missing(&["Bevel"])]).unwrap();
        assert_eq!(n.reason, NoticeReason::BlenderFailed);
        let n = modifier_notice(&[Warning::BlendNetworkPaths, missing(&["Bevel"])]).unwrap();
        assert_eq!(n.reason, NoticeReason::NetworkPaths);
        assert_eq!(modifier_notice(&[Warning::BlendNetworkPaths]), None);
        let n = modifier_notice(&[Warning::BlenderUnreachable, missing(&["Bevel"])]).unwrap();
        assert_eq!(n.reason, NoticeReason::Unreachable);
        assert_eq!(modifier_notice(&[Warning::BlenderUnreachable]), None);
    }
}
