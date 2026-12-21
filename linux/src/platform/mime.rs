//! The MIME types the desktop file claims, by file extension. The player decides what a file is
//! from its tracks, but the file manager offers "Open with Lanterna" only for the types the desktop
//! file lists, so that list must cover the extensions the core knows (`lanterna_core::media::formats`).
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
    // Insta360 and DJI Osmo 360 recordings are MP4 files, but shared-mime-info has no pattern for
    // them: the app ships its own types (`data/<app id>.xml`, sub-classes of video/mp4) so that they
    // get the 360 file icon. A file manager that has not loaded that file still sees video/mp4.
    ("insv", &["video/x-insta360-insv"]),
    ("osv", &["video/x-dji-osv"]),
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
mod tests;
