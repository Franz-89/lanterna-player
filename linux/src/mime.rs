//! The MIME types the desktop file claims, by file extension. The player decides what a file is
//! from its tracks, but the file manager offers "Open with Lanterna" only for the types the desktop
//! file lists, so that list must cover the extensions the core knows (`lanterna_core::formats`).
//!
//! The table is the source of truth and the tests keep the three places in step: every extension of
//! the core is either mapped here or named as having no shared MIME type, and the desktop file and
//! the AppStream metadata list exactly the types of the table. Compiled for tests only: the running
//! app reads the desktop file itself (see `mpris`).

/// Extensions with the MIME types that identify them in shared-mime-info (the canonical name first,
/// then the aliases some file managers still use).
pub const MIME_BY_EXTENSION: &[(&str, &[&str])] = &[
    // Video that the desktop file has always claimed.
    ("mkv", &["video/matroska", "video/x-matroska"]),
    ("mk3d", &["video/matroska-3d"]),
    ("mp4", &["video/mp4"]),
    ("m4v", &["video/mp4", "video/x-m4v"]),
    ("f4v", &["video/mp4"]),
    ("lrv", &["video/mp4"]),
    // Insta360 recordings: shared-mime-info has no pattern for them, but they are MP4 files and
    // GIO identifies them by content as video/mp4.
    ("insv", &["video/mp4"]),
    // DJI Osmo 360 recordings: the same, MP4 files without a pattern of their own.
    ("osv", &["video/mp4"]),
    ("mov", &["video/quicktime"]),
    ("qt", &["video/quicktime"]),
    ("3gp", &["video/3gpp"]),
    ("3gpp", &["video/3gpp"]),
    ("3ga", &["video/3gpp"]),
    ("3g2", &["video/3gpp2"]),
    ("3gp2", &["video/3gpp2"]),
    ("avi", &["video/vnd.avi", "video/x-msvideo"]),
    ("divx", &["video/vnd.avi", "video/x-msvideo"]),
    ("webm", &["video/webm"]),
    ("wmv", &["video/x-ms-wmv"]),
    ("asf", &["application/vnd.ms-asf", "video/x-ms-asf"]),
    ("flv", &["video/x-flv"]),
    ("ts", &["video/mp2t"]),
    ("mts", &["video/mp2t"]),
    ("m2ts", &["video/mp2t"]),
    ("m2t", &["video/mp2t"]),
    ("mpg", &["video/mpeg"]),
    ("mpeg", &["video/mpeg"]),
    ("mpe", &["video/mpeg"]),
    ("vob", &["video/mpeg"]),
    ("ogv", &["video/ogg"]),
    ("ogm", &["video/x-ogm+ogg"]),
    ("mxf", &["application/mxf"]),
    ("rm", &["application/vnd.rn-realmedia"]),
    ("rmvb", &["application/vnd.rn-realmedia"]),
    ("dv", &["video/dv"]),
    // Video types added with the audio support.
    ("mj2", &["video/mj2"]),
    ("nsv", &["video/x-nsv"]),
    ("bik", &["video/vnd.radgamettools.bink"]),
    // Audio.
    ("mp3", &["audio/mpeg", "audio/x-mp3"]),
    ("mpga", &["audio/mpeg", "audio/x-mp3"]),
    ("mp2", &["audio/mp2"]),
    ("m4a", &["audio/mp4", "audio/x-m4a"]),
    ("m4b", &["audio/x-m4b"]),
    ("m4r", &["audio/x-m4r"]),
    ("aac", &["audio/aac"]),
    ("flac", &["audio/flac", "audio/x-flac"]),
    ("wav", &["audio/vnd.wave", "audio/x-wav"]),
    ("aif", &["audio/x-aiff"]),
    ("aiff", &["audio/x-aiff"]),
    ("aifc", &["audio/x-aifc"]),
    ("au", &["audio/basic"]),
    ("snd", &["audio/basic"]),
    ("ogg", &["audio/ogg", "audio/x-vorbis+ogg"]),
    ("oga", &["audio/ogg", "audio/x-vorbis+ogg"]),
    ("opus", &["audio/x-opus+ogg"]),
    ("spx", &["audio/x-speex+ogg", "audio/x-speex"]),
    ("wma", &["audio/x-ms-wma"]),
    ("ape", &["audio/x-ape"]),
    ("wv", &["audio/x-wavpack"]),
    ("tta", &["audio/x-tta"]),
    ("tak", &["audio/x-tak"]),
    ("mpc", &["audio/x-musepack"]),
    ("shn", &["application/x-shorten"]),
    ("mka", &["audio/matroska", "audio/x-matroska"]),
    ("ac3", &["audio/ac3"]),
    ("dts", &["audio/vnd.dts"]),
    ("dtshd", &["audio/vnd.dts.hd"]),
    ("amr", &["audio/AMR"]),
    ("awb", &["audio/AMR-WB"]),
    ("ra", &["audio/vnd.rn-realaudio", "audio/x-pn-realaudio"]),
    ("dsf", &["audio/x-dsf"]),
    ("dff", &["audio/x-dff"]),
    ("weba", &["audio/webm"]),
    ("gsm", &["audio/x-gsm"]),
    ("voc", &["audio/x-voc"]),
];

/// Extensions the core plays for which shared-mime-info has no type (raw or rare containers): the
/// player still opens them from "Open with", the file manager just cannot offer it by type.
pub const NO_MIME_TYPE: &[&str] = &[
    "m2v", "m1v", "m2p", "tod", "tp", "trp", "evo", "wtv", "dvr-ms", "ivf", "nut", "y4m", "amv",
    "dav", "nuv", "gxf", "vro", "w64", "caf", "eac3", "ec3", "thd", "mlp", "mpa", "mp1", "bwf",
    "vqf",
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use lanterna_core::formats::{AUDIO_EXTENSIONS, VIDEO_EXTENSIONS};

    use super::*;

    const DESKTOP: &str = include_str!("../data/io.github.franz_89.Lanterna.desktop");
    const METAINFO: &str = include_str!("../data/io.github.franz_89.Lanterna.metainfo.xml");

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
        for ext in VIDEO_EXTENSIONS.iter().chain(AUDIO_EXTENSIONS) {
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
            assert!(["video", "audio", "application"].contains(&kind), "{t}");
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
}
