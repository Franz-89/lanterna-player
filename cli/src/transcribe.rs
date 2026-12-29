//! `lanterna transcribe`: the speech of files as text, or as lines with their times.

use std::io;
use std::path::Path;

use lanterna_core::speech::{Cue, srt};
use lanterna_core::transcript::lines::{join, to_srt, to_txt};

use crate::Host;
use crate::args::{self, TextFormat};
use crate::output::Output;
use crate::speech::{self, Heard, Lines, Product};

struct Transcript(TextFormat);

fn cues(path: &Path) -> io::Result<Vec<Cue>> {
    Ok(srt::parse(&String::from_utf8_lossy(&std::fs::read(path)?)))
}

impl Product for Transcript {
    const LINES: Lines = Lines::Phrases;

    fn extension(&self) -> &'static str {
        match self.0 {
            TextFormat::Txt => "txt",
            TextFormat::Srt => "srt",
        }
    }

    fn content(&self, heard: &Heard) -> io::Result<Vec<u8>> {
        let original = cues(&heard.srt)?;
        let translated = heard.translated.as_deref().map(cues).transpose()?;
        let mut lines = join(&original, translated.as_deref().unwrap_or_default());
        // Only the translated text is written; a line without a translation stays as heard.
        for line in &mut lines {
            if let Some(translation) = line.translation.take() {
                line.text = translation;
            }
        }
        let text = match self.0 {
            TextFormat::Txt => to_txt(&lines, false),
            TextFormat::Srt => to_srt(&lines, false),
        };
        Ok(text.into_bytes())
    }
}

pub fn run(args: &args::Transcribe, host: &Host, out: &mut Output) -> i32 {
    speech::run(
        &Transcript(args.format),
        &args.speech,
        &args.common,
        host,
        out,
    )
}
