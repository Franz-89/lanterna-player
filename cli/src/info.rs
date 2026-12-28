//! `lanterna info`: what is in video, audio and picture files.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use lanterna_core::cast::{Container, Hdr};
use lanterna_core::convert::{Failure, MediaFacts, Reader, TrackFacts};
use lanterna_core::image::{
    self, InfoFacts, InfoField, InfoValue, Sniffed, Taken, info_rows, meta,
};
use lanterna_core::media::formats::{MediaKind, extension_rules_out_picture, kind_of_path};
use serde_json::{Value, json};

use crate::args::Info;
use crate::output::Output;
use crate::{DONE, FAILED, Host, STOPPED, USAGE, files, stop};

/// The column where the values start.
const LABEL_WIDTH: usize = 14;

/// What one file holds, as `--json` and as lines of text.
struct Report {
    json: Value,
    lines: Vec<String>,
}

/// Why a file is not described.
struct Refused {
    /// The same for every run, for a script.
    reason: &'static str,
    message: String,
}

fn refused(reason: &'static str, message: impl Into<String>) -> Refused {
    Refused {
        reason,
        message: message.into(),
    }
}

/// The reader of videos and songs, loaded when the first one asks for it.
struct Media<'a> {
    libmpv: &'a Path,
    reader: Option<Reader>,
}

pub(crate) fn run(args: &Info, host: &Host, out: &mut Output) -> i32 {
    let stop = stop::on_ctrl_c();
    let files = files::written(&args.files);
    // A folder is no file that is missing: it is told on its own, and the others are described.
    let named: Vec<_> = files.iter().filter(|p| !p.is_dir()).cloned().collect();
    if let Err(missing) = files::list(&named) {
        out.message(&format!("lanterna: {missing}"));
        return USAGE;
    }
    let mut media = Media {
        libmpv: &host.libmpv,
        reader: None,
    };
    let (mut described, mut failed) = (Vec::new(), Vec::new());
    for path in &files {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        // Whole, as in the document of every command: a script may not know where this one ran.
        let source = std::path::absolute(path).unwrap_or_else(|_| path.clone());
        let source = source.to_string_lossy();
        match describe(path, &mut media, &stop) {
            Ok(mut report) => {
                if files.len() > 1 {
                    if !described.is_empty() {
                        out.line("");
                    }
                    out.path(path);
                }
                for line in &report.lines {
                    out.line(line);
                }
                report.json["source"] = json!(source);
                described.push(report.json);
            }
            // Ctrl+C ended the reading: the file was not looked at, not found wanting.
            Err(_) if stop.load(Ordering::SeqCst) => break,
            Err(Refused { reason, message }) => {
                out.message(&format!("lanterna: {}: {message}", path.display()));
                failed.push(json!({"source": source, "reason": reason, "message": message}));
            }
        }
    }
    let code = if stop.load(Ordering::SeqCst) {
        STOPPED
    } else if failed.is_empty() {
        DONE
    } else {
        FAILED
    };
    out.document(&json!({"files": described, "failed": failed}));
    code
}

fn describe(path: &Path, media: &mut Media, stop: &AtomicBool) -> Result<Report, Refused> {
    let unreadable = |message: String| refused("convert_unreadable", message);
    let found = fs::metadata(path).map_err(|e| unreadable(format!("cannot read it: {e}")))?;
    if found.is_dir() {
        return Err(refused("folder", "this is a folder, and info wants files"));
    }
    // A pipe or a device would be waited for.
    if !found.is_file() {
        return Err(unreadable("this is no file".to_owned()));
    }
    fs::File::open(path).map_err(|e| unreadable(format!("cannot read it: {e}")))?;
    if kind_of_path(path) == Some(MediaKind::Model) {
        return Err(refused("model", "info does not read 3D models"));
    }
    let sniffed = (!extension_rules_out_picture(path))
        .then(|| image::sniff(path))
        .flatten();
    match sniffed {
        Some(sniffed) => Ok(picture(path, sniffed, found.len())),
        None => media.describe(path, stop),
    }
}

impl Media<'_> {
    fn describe(&mut self, path: &Path, stop: &AtomicBool) -> Result<Report, Refused> {
        let reader = match &mut self.reader {
            Some(reader) => reader,
            None => {
                let lib = crate::mpv::load(self.libmpv).map_err(|e| {
                    refused("convert_error", format!("libmpv cannot be loaded: {e}"))
                })?;
                let reader = Reader::new(&lib).map_err(why)?;
                self.reader.insert(reader)
            }
        };
        let facts = reader.media(path, stop).map_err(why)?;
        Ok(media_report(path, &facts))
    }
}

fn why(failure: Failure) -> Refused {
    match failure {
        Failure::Refused(_) => refused(
            "convert_unreadable",
            "this is no video, audio or picture file that can be read",
        ),
        Failure::Tool(said) => refused("convert_error", said),
        other => refused("convert_error", format!("it cannot be read ({other:?})")),
    }
}

/// A row of the text: the label and its value, aligned.
fn row(label: &str, value: &str) -> String {
    format!("{label:LABEL_WIDTH$}{}", plain(value))
}

/// Text of a file without what could move the cursor of a terminal or break a row.
fn plain(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// `1:02:03`.
fn clock(seconds: f64) -> String {
    // Whole seconds gone by, as a player counts them.
    let all = seconds.max(0.0) as u64;
    format!("{}:{:02}:{:02}", all / 3600, all / 60 % 60, all % 60)
}

/// The container by its id and by its name. Matroska and QuickTime are told from their
/// relatives by the name of the file.
fn container(container: &Container, path: &Path) -> (String, String) {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let (id, name) = match container {
        Container::Matroska if extension == "webm" => ("webm", "WebM"),
        Container::Matroska => ("matroska", "Matroska"),
        Container::WebM => ("webm", "WebM"),
        Container::Mp4 if extension == "mov" || extension == "qt" => ("mov", "QuickTime"),
        Container::Mp4 => ("mp4", "MP4"),
        Container::Avi => ("avi", "AVI"),
        Container::MpegTs => ("mpegts", "MPEG-TS"),
        Container::Asf => ("asf", "ASF"),
        Container::Mpeg => ("mpeg", "MPEG"),
        Container::Ogg => ("ogg", "Ogg"),
        Container::Flv => ("flv", "FLV"),
        Container::Mp3 => ("mp3", "MP3"),
        Container::Flac => ("flac", "FLAC"),
        Container::Wav => ("wav", "WAV"),
        Container::Aac => ("aac", "AAC"),
        Container::Other(said) => (said.as_str(), said.as_str()),
    };
    (id.to_owned(), name.to_owned())
}

/// The rows the information panel of the apps has for these facts.
fn panel_rows(facts: &InfoFacts) -> impl Iterator<Item = String> {
    info_rows(facts).into_iter().map(|info| {
        let label = match info.field {
            InfoField::Format => "Format",
            InfoField::Size => "Dimensions",
            InfoField::FileSize => "File size",
            InfoField::Frames => "Frames",
            InfoField::Taken => "Date taken",
            InfoField::Camera => "Camera",
            InfoField::Lens => "Lens",
            InfoField::Exposure => "Exposure",
            InfoField::Focal => "Focal length",
            InfoField::Location => "Location",
            // Only of models, which are not read, and of names, which the block has.
            _ => "",
        };
        match info.value {
            InfoValue::Text(value) => row(label, &value),
            InfoValue::Present => row(label, "saved in the photo"),
        }
    })
}

fn picture(path: &Path, sniffed: Sniffed, bytes: u64) -> Report {
    let (size, shown) = image::picture_shape(path).unwrap_or((None, 1));
    let exif = meta::read(path).exif;
    // Not every format says it is animated where the sniffing looks.
    let animated = sniffed.animated || shown > 1;
    let frames = sniffed.animated.then_some(sniffed.frame_count).flatten();
    let json = json!({
        "kind": "picture",
        "format": sniffed.format.display_name().to_ascii_lowercase().replace(' ', "_"),
        "bytes": bytes,
        "width": size.map(|(width, _)| width),
        "height": size.map(|(_, height)| height),
        "animated": animated,
        "frames": frames,
        "duration": sniffed.duration.filter(|_| sniffed.animated),
        "camera_make": exif.make,
        "camera_model": exif.model,
        "lens": exif.lens,
        "taken": exif.taken.map(taken),
        "exposure_seconds": exif
            .exposure_secs
            .filter(|&(_, d)| d > 0)
            .map(|(n, d)| f64::from(n) / f64::from(d)),
        "f_number": exif.f_number,
        "iso": exif.iso,
        "focal_mm": exif.focal_mm,
        "focal_35mm": exif.focal_35mm,
        // Only that there is a place: where it is, nothing here ever reads.
        "gps": exif.has_gps,
    });
    let facts = InfoFacts {
        file_name: None,
        format: Some(sniffed.format),
        size,
        file_size: Some(bytes),
        frames,
        exif,
    };
    Report {
        json,
        lines: panel_rows(&facts).collect(),
    }
}

/// `2024-05-31T18:04:09`, with the offset from UTC when the file says one.
fn taken(t: Taken) -> String {
    let offset = t.offset_minutes.map_or_else(String::new, |minutes| {
        let sign = if minutes < 0 { '-' } else { '+' };
        let minutes = minutes.unsigned_abs();
        format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
    });
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{offset}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

fn media_report(path: &Path, facts: &MediaFacts) -> Report {
    let media = &facts.media;
    let (container_id, container_name) = container(&media.container, path);
    let title = facts
        .tags
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("title"))
        .map(|(_, value)| value);
    let mut lines = vec![row("Container", &container_name)];
    if let Some(seconds) = media.duration {
        lines.push(row("Duration", &clock(seconds)));
    }
    lines.extend(panel_rows(&InfoFacts {
        file_size: Some(facts.bytes),
        ..InfoFacts::default()
    }));
    if let Some(title) = title {
        lines.push(row("Title", title));
    }

    let videos: Vec<Value> = facts
        .videos
        .iter()
        .enumerate()
        .map(|(i, track)| video(i, track, facts, &mut lines))
        .collect();

    let audio: Vec<Value> = media
        .audio
        .iter()
        .zip(&facts.audio)
        .enumerate()
        .map(|(i, (stream, track))| {
            let number = i + 1;
            let codec = Some(&track.codec_name).filter(|name| !name.is_empty());
            let rate = Some(track.sample_rate).filter(|&rate| rate > 0);
            // Told by the file only for the track that is opened; one and two channels have a name
            // all the same.
            let layout = track.layout.clone().or(match stream.channels {
                1 => Some("mono".to_owned()),
                2 => Some("stereo".to_owned()),
                _ => None,
            });
            let channels = layout
                .clone()
                .unwrap_or_else(|| format!("{} channels", stream.channels));
            lines.push(row(
                &format!("Audio {number}"),
                &said([
                    codec.cloned(),
                    Some(channels),
                    rate.map(|rate| format!("{rate} Hz")),
                    track.language.clone(),
                    track.title.as_ref().map(|title| format!("\"{title}\"")),
                    stream.default.then(|| "default".to_owned()),
                ]),
            ));
            json!({
                "track": number,
                "codec": codec,
                "channels": stream.channels,
                "layout": layout,
                "sample_rate": rate,
                "language": track.language,
                "title": track.title,
                "default": stream.default,
            })
        })
        .collect();

    let subtitles: Vec<Value> = facts
        .subtitles
        .iter()
        .enumerate()
        .map(|(i, track)| {
            let number = i + 1;
            let codec = Some(&track.codec).filter(|name| !name.is_empty());
            lines.push(row(
                &format!("Subtitles {number}"),
                &said([
                    codec.cloned(),
                    track.language.clone(),
                    track.title.as_ref().map(|title| format!("\"{title}\"")),
                    track.default.then(|| "default".to_owned()),
                    track.forced.then(|| "forced".to_owned()),
                ]),
            ));
            json!({
                "track": number,
                "codec": codec,
                "language": track.language,
                "title": track.title,
                "default": track.default,
                "forced": track.forced,
            })
        })
        .collect();

    if !facts.chapters.is_empty() {
        lines.push(row("Chapters", &facts.chapters.len().to_string()));
        for chapter in &facts.chapters {
            let title = chapter.title.as_deref().unwrap_or_default();
            let line = format!("  {:12}{}", clock(chapter.start), plain(title));
            lines.push(line.trim_end().to_owned());
        }
    }
    let chapters: Vec<Value> = facts
        .chapters
        .iter()
        .map(|chapter| json!({"start": chapter.start, "title": chapter.title}))
        .collect();

    Report {
        json: json!({
            "kind": if videos.is_empty() { "audio" } else { "video" },
            "container": container_id,
            "duration": media.duration,
            "bytes": facts.bytes,
            "title": title,
            "cover": facts.cover.is_some(),
            "video": videos,
            "audio": audio,
            "subtitles": subtitles,
            "chapters": chapters,
        }),
        lines,
    }
}

/// The video track `i`, counted from 0: only of the first one, the main one, are depth and HDR
/// known.
fn video(i: usize, track: &TrackFacts, facts: &MediaFacts, lines: &mut Vec<String>) -> Value {
    let number = i + 1;
    let main = facts.media.video.as_ref().filter(|_| i == 0);
    let codec = Some(&track.codec).filter(|name| !name.is_empty());
    let mut size = (track.width, track.height);
    let mut fps = track.fps;
    if let Some(main) = main {
        // Some headers say no size: the decoded picture did.
        if size.0 == 0 || size.1 == 0 {
            size = (main.width, main.height);
            if facts.video_facts.rotation % 180 == 90 {
                size = (size.1, size.0);
            }
        }
        // Where the header claims more than there are.
        fps = facts.video_facts.counted_fps.map(f64::from).or(fps);
    }
    let known = size.0 > 0 && size.1 > 0;
    let profile = track.profile.clone();
    let depth = main.map(|video| video.bit_depth);
    let hdr = main.and_then(|video| match video.hdr {
        Hdr::Sdr => None,
        Hdr::Hdr10 => Some(("hdr10", "HDR10")),
        Hdr::Hlg => Some(("hlg", "HLG")),
        Hdr::DolbyVision => Some(("dolby_vision", "Dolby Vision")),
    });
    let dolby = facts
        .video_facts
        .dolby_vision
        .filter(|_| main.is_some())
        .map(|dolby| dolby.profile);
    lines.push(row(
        &format!("Video {number}"),
        &said([
            codec.map(|codec| match &profile {
                Some(profile) => format!("{codec} ({profile})"),
                None => codec.clone(),
            }),
            known.then(|| format!("{} \u{d7} {}", size.0, size.1)),
            fps.map(|fps| format!("{} fps", (fps * 1000.0).round() / 1000.0)),
            depth.map(|depth| format!("{depth}-bit")),
            hdr.map(|(_, name)| match dolby {
                Some(profile) => format!("{name} profile {profile}"),
                None => name.to_owned(),
            }),
            track.language.clone(),
            track.title.as_ref().map(|title| format!("\"{title}\"")),
            track.default.then(|| "default".to_owned()),
        ]),
    ));
    json!({
        "track": number,
        "codec": codec,
        "profile": profile,
        "width": known.then_some(size.0),
        "height": known.then_some(size.1),
        "fps": fps,
        "bit_depth": depth,
        "hdr": hdr.map(|(id, _)| id),
        "dolby_vision_profile": dolby,
        "language": track.language,
        "title": track.title,
        "default": track.default,
    })
}

/// The parts of a row that are known, in one.
fn said<const N: usize>(parts: [Option<String>; N]) -> String {
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}
