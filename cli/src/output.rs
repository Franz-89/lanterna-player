//! What a command says: results on standard output, progress and messages on standard error. A
//! reader that has left (a closed pipe) is no error.

use std::io::{self, IsTerminal, Write};
use std::path::Path;

/// The most characters of a progress line: a longer one would wrap, and `\r` could not rewrite
/// it.
const PROGRESS_WIDTH: usize = 79;

pub struct Output {
    /// One JSON document at the end takes the place of the result lines.
    pub json: bool,
    /// No progress.
    pub quiet: bool,
    /// Standard error is a terminal, so a line there can be rewritten.
    terminal: bool,
    results: Box<dyn Write + Send>,
    rest: Box<dyn Write + Send>,
    /// The characters of the progress line on screen.
    shown: usize,
}

impl Output {
    pub fn new(json: bool, quiet: bool) -> Output {
        Output::with(
            json,
            quiet,
            io::stderr().is_terminal(),
            Box::new(io::stdout()),
            Box::new(io::stderr()),
        )
    }

    /// An output that writes where it is told, as for a test.
    pub fn with(
        json: bool,
        quiet: bool,
        terminal: bool,
        results: Box<dyn Write + Send>,
        rest: Box<dyn Write + Send>,
    ) -> Output {
        Output {
            json,
            quiet,
            terminal,
            results,
            rest,
            shown: 0,
        }
    }

    /// Writes `text` over the progress line. Nothing when quiet or not on a terminal.
    pub fn progress(&mut self, text: &str) {
        if self.quiet || !self.terminal {
            return;
        }
        let line: String = text.chars().take(PROGRESS_WIDTH).collect();
        let length = line.chars().count();
        // Spaces over what is left of a longer line: the old consoles of Windows take no codes.
        let left = self.shown.saturating_sub(length);
        let _ = write!(self.rest, "\r{line}{:left$}", "");
        let _ = self.rest.flush();
        self.shown = length;
    }

    /// Removes the progress line.
    pub fn clear_progress(&mut self) {
        if self.shown > 0 {
            let _ = write!(self.rest, "\r{:1$}\r", "", self.shown);
            let _ = self.rest.flush();
            self.shown = 0;
        }
    }

    /// A message for the person, on standard error.
    pub fn message(&mut self, text: &str) {
        self.clear_progress();
        let _ = writeln!(self.rest, "{text}");
    }

    /// A line of the result. Nothing with `--json`.
    pub fn line(&mut self, text: &str) {
        self.result(text.as_bytes());
    }

    /// A file of the result, on a line of its own, with the very bytes of its name where the
    /// system has names that are no text.
    pub fn path(&mut self, path: &Path) {
        #[cfg(unix)]
        self.result(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()));
        // A console of Windows takes text only; a pipe gets it as UTF-8.
        #[cfg(not(unix))]
        self.result(path.to_string_lossy().as_bytes());
    }

    fn result(&mut self, line: &[u8]) {
        if self.json {
            return;
        }
        self.clear_progress();
        let _ = self.results.write_all(line);
        let _ = self.results.write_all(b"\n");
        let _ = self.results.flush();
    }

    /// The one document of `--json`. Nothing without it.
    pub fn document(&mut self, value: &serde_json::Value) {
        if !self.json {
            return;
        }
        self.clear_progress();
        let _ = writeln!(self.results, "{value}");
        let _ = self.results.flush();
    }
}

#[cfg(test)]
mod tests;
