use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::Output;

#[derive(Clone, Default)]
struct Caught(Arc<Mutex<Vec<u8>>>);

impl Caught {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl Write for Caught {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A pipe whose reader has left.
struct Closed;

impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::ErrorKind::BrokenPipe.into())
    }
}

fn output(json: bool, quiet: bool, terminal: bool) -> (Output, Caught, Caught) {
    let (results, rest) = (Caught::default(), Caught::default());
    let output = Output::with(
        json,
        quiet,
        terminal,
        Box::new(results.clone()),
        Box::new(rest.clone()),
    );
    (output, results, rest)
}

#[test]
fn progress_is_one_line_cleared_before_other_text() {
    let (mut out, results, rest) = output(false, false, true);
    out.progress("converting 10%");
    out.progress("done 9%");
    out.message("lanterna: careful");
    out.line("a.jpg");
    assert_eq!(
        rest.text(),
        "\rconverting 10%\rdone 9%       \r       \rlanterna: careful\n"
    );
    assert_eq!(results.text(), "a.jpg\n");
}

#[test]
fn a_result_clears_the_progress_line() {
    let (mut out, _, rest) = output(false, false, true);
    out.progress("abc");
    out.line("a.jpg");
    assert_eq!(rest.text(), "\rabc\r   \r");
}

#[test]
fn a_long_progress_line_is_cut() {
    let (mut out, _, rest) = output(false, false, true);
    out.progress(&"é".repeat(200));
    assert_eq!(rest.text().chars().count(), 80);
}

#[test]
fn no_progress_when_quiet_or_not_a_terminal() {
    for (quiet, terminal) in [(true, true), (false, false)] {
        let (mut out, _, rest) = output(false, quiet, terminal);
        out.progress("10%");
        assert_eq!(rest.text(), "");
    }
}

#[test]
fn json_is_one_document_with_the_names_intact() {
    let (mut out, results, rest) = output(true, false, false);
    out.line("not shown");
    out.path(Path::new("città 日本.jpg"));
    out.document(&serde_json::json!({ "made": ["città 日本.jpg"] }));
    let said: serde_json::Value = serde_json::from_str(&results.text()).unwrap();
    assert_eq!(said["made"][0], "città 日本.jpg");
    assert!(results.text().contains("città 日本.jpg"));
    assert_eq!(rest.text(), "");
}

#[test]
fn a_path_is_a_line_and_text_mode_has_no_document() {
    let (mut out, results, _) = output(false, false, false);
    out.path(Path::new("città 日本.jpg"));
    out.document(&serde_json::json!({}));
    assert_eq!(results.text(), "città 日本.jpg\n");
}

#[test]
fn a_closed_pipe_does_not_panic() {
    let mut out = Output::with(false, false, true, Box::new(Closed), Box::new(Closed));
    out.progress("1%");
    out.line("a");
    out.path(Path::new("a"));
    out.message("b");
    let mut out = Output::with(true, false, false, Box::new(Closed), Box::new(Closed));
    out.document(&serde_json::json!([]));
}
