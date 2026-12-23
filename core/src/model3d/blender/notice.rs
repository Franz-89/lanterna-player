//! The notice of a Blender file shown without what only Blender can compute.

use crate::model3d::Warning;

/// How many modifier names the notice lists.
const NAMES_SHOWN: usize = 3;

/// What the notice of a Blender file says, when something of it is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModifierNotice {
    /// The modifiers that are not applied, at most three, as written in the notice ("Subdivision, Mirror").
    pub names: String,
    /// Blender is installed but could not make the model (otherwise it is not installed).
    pub blender_failed: bool,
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
    Some(ModifierNotice {
        names: text,
        blender_failed: warnings.iter().any(|w| matches!(w, Warning::BlenderFailed)),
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
    fn at_most_three_distinct_names_are_listed() {
        let n = modifier_notice(&[missing(&["Subdivision", "Mirror", "Subdivision"])]).unwrap();
        assert_eq!(n.names, "Subdivision, Mirror");
        assert!(!n.blender_failed);
        let n = modifier_notice(&[missing(&["A", "B", "C", "D"])]).unwrap();
        assert_eq!(n.names, "A, B, C…");
        assert_eq!(modifier_notice(&[missing(&[])]).unwrap().names, "…");
    }

    #[test]
    fn a_failed_blender_is_told_apart() {
        let n = modifier_notice(&[Warning::BlenderFailed, missing(&["Bevel"])]).unwrap();
        assert!(n.blender_failed);
    }
}
