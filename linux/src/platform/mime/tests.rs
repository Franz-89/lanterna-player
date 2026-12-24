use std::collections::BTreeSet;

use lanterna_core::media::formats::{
    AUDIO_EXTENSIONS, IMAGE_EXTENSIONS, MODEL_EXTENSIONS, VIDEO_EXTENSIONS,
};

use super::*;

const DESKTOP: &str = include_str!("../../../data/io.github.franz_89.lanterna-player.desktop");
const PACKAGE: &str = include_str!("../../../data/io.github.franz_89.lanterna-player.xml");
const METAINFO: &str =
    include_str!("../../../data/io.github.franz_89.lanterna-player.metainfo.xml");

fn table_types() -> BTreeSet<&'static str> {
    MIME_BY_EXTENSION
        .iter()
        .flat_map(|(_, types)| types.iter().copied())
        .collect()
}

fn desktop_types() -> BTreeSet<&'static str> {
    DESKTOP
        .lines()
        .find_map(|l| l.strip_prefix("MimeType="))
        .expect("the desktop file has a MimeType line")
        .split(';')
        .filter(|t| !t.is_empty())
        .collect()
}

fn metainfo_types() -> BTreeSet<&'static str> {
    METAINFO
        .lines()
        .filter_map(|l| {
            l.trim()
                .strip_prefix("<mediatype>")?
                .strip_suffix("</mediatype>")
        })
        .collect()
}

#[test]
fn every_extension_of_the_core_has_a_type_or_is_named_without_one() {
    for ext in VIDEO_EXTENSIONS
        .iter()
        .chain(AUDIO_EXTENSIONS)
        .chain(IMAGE_EXTENSIONS)
        .chain(MODEL_EXTENSIONS)
    {
        let mapped = MIME_BY_EXTENSION.iter().filter(|(e, _)| e == ext).count();
        let unmapped = NO_MIME_TYPE.contains(ext);
        assert!(
            (mapped == 1) != unmapped,
            "{ext}: mapped {mapped} times, listed without a type: {unmapped}"
        );
    }
}

#[test]
fn the_table_names_only_extensions_the_core_plays() {
    let known: BTreeSet<&str> = VIDEO_EXTENSIONS
        .iter()
        .chain(AUDIO_EXTENSIONS)
        .chain(IMAGE_EXTENSIONS)
        .chain(MODEL_EXTENSIONS)
        .copied()
        .collect();
    for (ext, types) in MIME_BY_EXTENSION {
        assert!(known.contains(ext), "{ext} is not an extension of the core");
        assert!(!types.is_empty(), "{ext} has no type");
    }
    for ext in NO_MIME_TYPE {
        assert!(known.contains(ext), "{ext} is not an extension of the core");
    }
}

#[test]
fn types_are_well_formed() {
    for t in table_types() {
        let (kind, sub) = t.split_once('/').expect(t);
        assert!(
            ["video", "audio", "application", "image", "model"].contains(&kind),
            "{t}"
        );
        assert!(!sub.is_empty() && !t.contains([';', ' ']), "{t}");
    }
}

#[test]
fn the_desktop_file_claims_exactly_the_types_of_the_table() {
    let (table, desktop) = (table_types(), desktop_types());
    let missing: Vec<_> = table.difference(&desktop).collect();
    let extra: Vec<_> = desktop.difference(&table).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "desktop file lacks {missing:?} and has {extra:?} that no extension maps to"
    );
}

#[test]
fn the_store_metadata_provides_the_same_types() {
    assert_eq!(metainfo_types(), desktop_types());
}

#[test]
fn the_desktop_file_lists_each_type_once() {
    let line = DESKTOP
        .lines()
        .find_map(|l| l.strip_prefix("MimeType="))
        .unwrap();
    let all: Vec<_> = line.split(';').filter(|t| !t.is_empty()).collect();
    assert_eq!(all.len(), desktop_types().len());
    assert!(line.ends_with(';'), "a list ends with its separator");
}

#[test]
fn the_desktop_file_only_offers_lanterna() {
    // A MimeType entry makes Lanterna a candidate in "Open with"; the default handler is the
    // user's choice, so the file declares no default and no mimeapps.list is shipped.
    assert!(!DESKTOP.contains("x-scheme-handler"));
    assert!(!DESKTOP.contains("DefaultApplication"));
    for ext in ["insp", "jxl", "avif", "heic", "cr2", "dng"] {
        assert!(MIME_BY_EXTENSION.iter().any(|(e, _)| *e == ext), "{ext}");
    }
}

/// The quoted value after `key` on each line of the package file that has it.
fn package_values(key: &str) -> impl Iterator<Item = &'static str> {
    PACKAGE
        .lines()
        .filter_map(move |l| l.trim().strip_prefix(key)?.split('"').next())
}

#[test]
fn the_types_the_app_declares_are_the_ones_its_extensions_map_to() {
    let declared: Vec<_> = package_values("<mime-type type=\"").collect();
    let patterns: Vec<_> = package_values("<glob pattern=\"*.").collect();
    assert_eq!(declared.len(), patterns.len(), "one pattern for each type");
    for (name, ext) in declared.iter().zip(patterns) {
        let types = MIME_BY_EXTENSION.iter().find(|(e, _)| *e == ext);
        assert_eq!(types.map(|(_, t)| t[0]), Some(*name), "{ext}");
    }
}

#[test]
fn the_360_types_name_their_icon_as_the_generic_one_too() {
    let icons: Vec<_> = package_values("<icon name=\"").collect();
    assert_eq!(icons.len(), 2);
    let generic = package_values("<generic-icon name=\"");
    assert_eq!(generic.filter(|g| icons.contains(g)).count(), 2);
}
