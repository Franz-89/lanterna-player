//! The commands and their options, with the values checked: a wrong one is wrong usage.

use std::path::PathBuf;

use clap::builder::PossibleValuesParser;
use clap::builder::TypedValueParser;
use clap::{Parser, Subcommand};
use lanterna_core::convert::{Format, Kind, Quality, Size};
use lanterna_core::media::tracks::canonical_language;
use lanterna_core::speech::lang;

/// The command line.
#[derive(Debug, Parser)]
#[command(
    name = "lanterna",
    bin_name = "lanterna",
    version,
    about = "Lanterna from the terminal, with no window",
    override_usage = "lanterna [file...]\n       lanterna <COMMAND>",
    after_help = "With files and no command, Lanterna opens them.\n\
                  Help for a command: lanterna <COMMAND> --help"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Convert video, audio and picture files to another format
    Convert(Convert),
    /// Show what is in files
    Info(Info),
    /// Write subtitle files from the speech of videos
    Subtitles(Subtitles),
    /// Write the speech of files into text or subtitle files
    Transcribe(Transcribe),
}

impl Command {
    pub fn common(&self) -> &Common {
        match self {
            Command::Convert(args) => &args.common,
            Command::Info(args) => &args.common,
            Command::Subtitles(args) => &args.common,
            Command::Transcribe(args) => &args.common,
        }
    }
}

/// The options every command takes.
#[derive(Debug, clap::Args)]
pub struct Common {
    /// Print one JSON document on standard output at the end
    #[arg(long)]
    pub json: bool,
    /// Show no progress
    #[arg(long)]
    pub quiet: bool,
    /// Accept the downloads that are needed, without asking
    #[arg(long)]
    pub yes: bool,
    /// Keep settings, caches and models in this folder, for tests.
    #[arg(long, value_name = "DIR", hide = true)]
    pub profile_dir: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
pub struct Convert {
    /// Files, or folders for the files directly in them
    #[arg(value_name = "FILE|FOLDER", required = true)]
    pub files: Vec<PathBuf>,
    /// The format to convert to
    #[arg(long, value_name = "FORMAT", ignore_case = true, value_parser = format_parser())]
    pub to: Format,
    /// The quality, for the formats that lose something
    #[arg(long, default_value = "high", ignore_case = true, value_parser = quality_parser())]
    pub quality: Quality,
    /// The longest side of a picture or video, never made larger: original, 4k, 1080p, 720p or a
    /// number of pixels
    #[arg(long, default_value = "original", value_parser = size)]
    pub size: Size,
    /// Write into this folder, not beside the originals
    #[arg(long, value_name = "FOLDER")]
    pub out: Option<PathBuf>,
    #[command(flatten)]
    pub common: Common,
}

#[derive(Debug, clap::Args)]
pub struct Info {
    /// The files to look into
    #[arg(value_name = "FILE", required = true)]
    pub files: Vec<PathBuf>,
    #[command(flatten)]
    pub common: Common,
}

/// What subtitles and transcripts are both asked.
#[derive(Debug, clap::Args)]
pub struct Speech {
    /// The files to take the speech from
    #[arg(value_name = "FILE", required = true)]
    pub files: Vec<PathBuf>,
    /// The language spoken, as a code such as en or it; found out when not given
    #[arg(long, value_name = "CODE", value_parser = spoken)]
    pub language: Option<String>,
    /// Translate into this language: it, en, fr, de, es, pt-BR, ja, ko, zh-Hans or ru
    #[arg(long, value_name = "CODE", value_parser = target)]
    pub translate: Option<&'static str>,
    /// The audio track, counted from 1 as `lanterna info` lists them
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub track: Option<u32>,
    /// Write into this folder, not beside the originals
    #[arg(long, value_name = "FOLDER")]
    pub out: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
pub struct Subtitles {
    #[command(flatten)]
    pub speech: Speech,
    #[command(flatten)]
    pub common: Common,
}

#[derive(Debug, clap::Args)]
pub struct Transcribe {
    #[command(flatten)]
    pub speech: Speech,
    /// Plain text, or lines with their times
    #[arg(long, value_enum, default_value_t, ignore_case = true)]
    pub format: TextFormat,
    #[command(flatten)]
    pub common: Common,
}

/// What a transcript is written as.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum TextFormat {
    #[default]
    Txt,
    Srt,
}

/// Every format of the app, by its name.
fn format_parser() -> impl TypedValueParser<Value = Format> {
    let mut ids: Vec<&'static str> = Vec::new();
    for kind in [Kind::Video, Kind::Audio, Kind::Picture] {
        for format in Format::all_for(kind) {
            if !ids.contains(&format.id()) {
                ids.push(format.id());
            }
        }
    }
    PossibleValuesParser::new(ids).try_map(|id| {
        Format::from_id(&id.to_ascii_lowercase()).ok_or_else(|| "unknown format".to_owned())
    })
}

fn quality_parser() -> impl TypedValueParser<Value = Quality> {
    PossibleValuesParser::new([Quality::High, Quality::Medium, Quality::Small].map(Quality::id))
        .try_map(|id| {
            Quality::from_id(&id.to_ascii_lowercase()).ok_or_else(|| "unknown quality".to_owned())
        })
}

/// A size by its name, or one of the steps in pixels.
fn size(given: &str) -> Result<Size, String> {
    let given = given.to_ascii_lowercase();
    let Ok(pixels) = given.parse::<u32>() else {
        return Size::from_id(&given)
            .ok_or_else(|| "use original, 4k, 1080p, 720p or a number of pixels".to_owned());
    };
    let steps = Size::STEPS;
    if steps.contains(&pixels) {
        return Ok(Size::Custom(pixels));
    }
    // The first of the two steps around it, or the two at the end it is past.
    let below = steps.iter().filter(|&&step| step < pixels).count();
    let first = below.saturating_sub(1).min(steps.len() - 2);
    Err(format!(
        "the nearest sizes are {} or {}",
        steps[first],
        steps[first + 1]
    ))
}

/// The code of a spoken language, in two letters.
fn spoken(given: &str) -> Result<String, String> {
    let code = canonical_language(given);
    lang::english_name(&code)
        .map(|_| code)
        .ok_or_else(|| "not a language code Lanterna knows, such as en, it or fr".to_owned())
}

fn target(given: &str) -> Result<&'static str, String> {
    lang::transcript_target(given)
        .ok_or_else(|| format!("use one of {}", lang::TRANSCRIPT_TARGETS.join(", ")))
}

#[cfg(test)]
mod tests;
