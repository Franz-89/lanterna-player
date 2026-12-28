//! `lanterna subtitles`: the speech of videos as subtitle files.

use std::io;

use crate::Host;
use crate::args;
use crate::output::Output;
use crate::speech::{self, Heard, Lines, Product};

/// The file is the cache entry itself, the translated one when there is one.
struct Subtitles;

impl Product for Subtitles {
    const LINES: Lines = Lines::Subtitles;

    fn extension(&self) -> &'static str {
        "srt"
    }

    fn content(&self, heard: &Heard) -> io::Result<Vec<u8>> {
        std::fs::read(heard.translated.as_ref().unwrap_or(&heard.srt))
    }
}

pub fn run(args: &args::Subtitles, host: &Host, out: &mut Output) -> i32 {
    speech::run(&Subtitles, &args.speech, &args.common, host, out)
}
