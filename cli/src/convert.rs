//! `lanterna convert`: the batch of the app over the files asked for.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use lanterna_core::convert::{
    Batch, Capabilities, Choice, Choices, Destination, Event, Failure, Format, Kind, Refusal,
    Summary, Tools, kind_of,
};
use lanterna_core::panels::{failure_id, loss_id};
use lanterna_core::speech::events::EventQueue;
use lanterna_core::video360::insta360;
use serde_json::json;

use crate::files::{self, Listed};
use crate::output::Output;
use crate::sandbox::{self, Refusal as Sandboxed};
use crate::{DONE, FAILED, Host, STOPPED, USAGE, args, awake, dirs, mpv, stop, words};

/// How often the batch is looked at, and with it whether it was asked to stop.
const LOOK: Duration = Duration::from_millis(20);

/// `convert` as the program runs it: Ctrl+C stops it.
pub(crate) fn command(args: &args::Convert, host: &Host, out: &mut Output) -> i32 {
    let stop = stop::on_ctrl_c();
    run(args, host, out, &stop)
}

/// Converts what `args` ask for and gives the exit code. The work ends early once `stop` is set.
pub fn run(args: &args::Convert, host: &Host, out: &mut Output, stop: &AtomicBool) -> i32 {
    let listed = match files::given(&args.files) {
        Ok(listed) => listed,
        Err(missing) => {
            out.message(&format!("lanterna: {missing}"));
            return USAGE;
        }
    };
    // Before the folder is made, which a sandbox refuses in words of its own.
    let chosen = args
        .out
        .as_deref()
        .and_then(|folder| std::path::absolute(folder).ok());
    if let Some(refusal) = chosen.as_deref().and_then(|f| sandbox::refusal([f])) {
        return nothing_made(out, listed.len(), "sandbox", &refusal.message);
    }
    let destination = match destination(args.out.as_deref()) {
        Ok(destination) => destination,
        Err(e) => {
            return nothing_made(out, listed.len(), "out_folder", &e);
        }
    };
    let files = sort_out(listed, args.to);
    let choice = Choice {
        format: args.to,
        quality: args.quality,
        size: args.size,
    };
    let choices = Choices {
        audio: choice,
        picture: choice,
        video: choice,
    };
    let batch: Vec<(PathBuf, Kind)> = files
        .iter()
        .filter_map(|file| match file.what {
            What::Convert(kind) => Some((file.source.clone(), kind)),
            _ => None,
        })
        .collect();
    let mut denied = Denied::beside(&files, args);
    denied.tell_ahead(&files, args.to, out);
    let (tools, no_mpv) = tools(host, args, batch.is_empty());
    let summary = convert(batch, choices, destination, Arc::clone(&tools), out, stop);
    let explain = Explain {
        ffmpeg: host.ffmpeg.as_deref(),
        no_mpv,
        to: args.to,
    };
    let report = Report::of(files, summary, &explain, stop.load(Ordering::SeqCst));
    report.say(args, &mut denied, out)
}

/// The folders of the originals that the sandbox will not let new files into. It is said once,
/// not with each file.
struct Denied {
    refusal: Option<Sandboxed>,
    told: bool,
}

impl Denied {
    fn beside(files: &[File], args: &args::Convert) -> Denied {
        let folders = files
            .iter()
            .filter(|file| matches!(file.what, What::Convert(_)))
            .filter_map(|file| file.source.parent());
        Denied {
            // A chosen folder has had its own answer.
            refusal: args
                .out
                .is_none()
                .then(|| sandbox::refusal(folders))
                .flatten(),
            told: false,
        }
    }

    fn holds(&self, source: &Path) -> bool {
        source.parent().is_some_and(|folder| {
            self.refusal
                .as_ref()
                .is_some_and(|refusal| refusal.folders.iter().any(|f| f == folder))
        })
    }

    /// Before the work, when a file there is of another format and so has to be written.
    fn tell_ahead(&mut self, files: &[File], to: Format, out: &mut Output) {
        let must_be_written = |file: &File| {
            matches!(file.what, What::Convert(_))
                && self.holds(&file.source)
                && !file
                    .source
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case(to.extension()))
        };
        if files.iter().any(must_be_written) {
            self.tell(out);
        }
    }

    fn tell(&mut self, out: &mut Output) {
        if let Some(refusal) = self.refusal.as_ref().filter(|_| !self.told) {
            out.message(&refusal.message);
            self.told = true;
        }
    }
}

/// Ends a command that could not start on any of its `left` files, for one reason of its own.
fn nothing_made(out: &mut Output, left: usize, reason: &str, message: &str) -> i32 {
    // The words of the sandbox come with the name already.
    let message = message.strip_prefix("lanterna: ").unwrap_or(message);
    out.message(&format!("lanterna: {message}"));
    out.document(&json!({
        "made": [],
        "skipped": 0,
        "failed": [{"source": null, "reason": reason, "message": message}],
        "lost": [],
        "left": left,
        "cancelled": false,
    }));
    FAILED
}

/// Where the new files go, the folder asked for made if it is not there.
fn destination(folder: Option<&Path>) -> Result<Destination, String> {
    let Some(folder) = folder else {
        return Ok(Destination::Beside);
    };
    let cannot = |e| format!("cannot create the folder {}: {e}", folder.display());
    fs::create_dir_all(folder).map_err(cannot)?;
    std::path::absolute(folder)
        .map(Destination::Folder)
        .map_err(cannot)
}

/// A file of the list, and what is to happen to it.
struct File {
    /// The whole path, which the batch and the JSON document take.
    source: PathBuf,
    /// The path as the user wrote it or its folder.
    shown: PathBuf,
    what: What,
}

enum What {
    Convert(Kind),
    /// Named by the user and of no use for the format: the reason and its words.
    Refuse(&'static str, String),
    /// Found in a folder and of another kind than the format is for.
    LeaveOut,
}

fn sort_out(listed: Vec<Listed>, to: Format) -> Vec<File> {
    // The two files of a camera's pair are one entry, the first one.
    let mut pairs = HashSet::new();
    listed
        .into_iter()
        .map(|Listed { path, named }| {
            let primary = insta360::primary_of(&path);
            let pair = primary != path || insta360::twin_of(&path).is_some();
            (primary, named, pair)
        })
        .filter(|(path, _, pair)| {
            !pair || pairs.insert(std::path::absolute(path).unwrap_or_else(|_| path.clone()))
        })
        .map(|(path, named, _)| {
            let what = match kind_of(&path) {
                Some(kind) if Format::all_for(kind).contains(&to) => What::Convert(kind),
                _ if !named => What::LeaveOut,
                Some(kind) => What::Refuse(
                    failure_id(&Failure::Refused(Refusal::NotOffered(to))),
                    format!("{} cannot become {}", a_file_of(kind), to.label()),
                ),
                None => {
                    let id = failure_id(&Failure::Refused(Refusal::NotMedia));
                    What::Refuse(id, words::text(id))
                }
            };
            File {
                source: std::path::absolute(&path).unwrap_or_else(|_| path.clone()),
                shown: path,
                what,
            }
        })
        .collect()
}

fn a_file_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Audio => "a sound file",
        Kind::Picture => "a picture",
        Kind::Video => "a video",
    }
}

/// What the batch works with, and why libmpv could not be loaded when it was needed.
fn tools(host: &Host, args: &args::Convert, nothing: bool) -> (Arc<Tools>, Option<String>) {
    let mut no_mpv = None;
    let mpv = (!nothing)
        .then(|| mpv::load(&host.libmpv))
        .and_then(|loaded| {
            loaded
                .map_err(|e| no_mpv = Some(format!("libmpv cannot be loaded: {e}")))
                .ok()
        });
    let tools = Tools {
        ffmpeg: host.ffmpeg.clone(),
        mpv,
        cache_dir: dirs::Dirs::of(args.common.profile_dir.as_deref()).cache,
    };
    (Arc::new(tools), no_mpv)
}

/// Runs the batch to its end, showing how far it is, and cancels it once `stop` is set.
fn convert(
    files: Vec<(PathBuf, Kind)>,
    choices: Choices,
    destination: Destination,
    tools: Arc<Tools>,
    out: &mut Output,
    stop: &AtomicBool,
) -> Summary {
    if files.is_empty() || stop.load(Ordering::SeqCst) {
        return Summary {
            left: files.len(),
            ..Summary::default()
        };
    }
    let _awake = awake::hold();
    let events = EventQueue::new();
    let batch = Batch::start(files, choices, destination, tools, Arc::clone(&events));
    let mut cancelled = false;
    loop {
        if !cancelled && stop.load(Ordering::SeqCst) {
            batch.cancel();
            cancelled = true;
        }
        for event in events.take() {
            if let Event::Finished(summary) = event {
                out.clear_progress();
                return summary;
            }
        }
        let progress = batch.progress();
        let name = progress.current.as_deref().and_then(Path::file_name);
        out.progress(&format!(
            "{:3}%  {} of {}  {}",
            (progress.share * 100.0) as u32,
            (progress.done + 1).min(progress.total),
            progress.total,
            name.unwrap_or_default().to_string_lossy(),
        ));
        thread::sleep(LOOK);
    }
}

/// What the words of a failure are made of, when a tool is the reason.
struct Explain<'a> {
    ffmpeg: Option<&'a Path>,
    no_mpv: Option<String>,
    to: Format,
}

impl Explain<'_> {
    /// Why this computer cannot convert any file of `kind` to the format, `None` when it can.
    fn lack(&self, kind: Kind) -> Option<String> {
        let Some(ffmpeg) = self.ffmpeg else {
            return Some("ffmpeg is missing".to_owned());
        };
        let can = Capabilities::probe(ffmpeg);
        // Pictures are offered every format as soon as `ffmpeg` answers at all.
        if can.formats(Kind::Picture).is_empty() {
            return Some(format!("ffmpeg cannot be run: {}", ffmpeg.display()));
        }
        if let Some(why) = &self.no_mpv {
            return Some(why.clone());
        }
        // What writes pictures is part of this program.
        if kind == Kind::Picture {
            return None;
        }
        let lacking = can.lacks(self.to);
        (!lacking.is_empty()).then(|| {
            format!(
                "this ffmpeg cannot write {}: it lacks {}",
                self.to.label(),
                lacking.join(" and ")
            )
        })
    }

    fn words(&self, failure: &Failure, kind: Kind) -> String {
        let of_the_tools = matches!(
            failure,
            Failure::Tool(_) | Failure::Refused(Refusal::NotOffered(_))
        );
        if of_the_tools && let Some(lack) = self.lack(kind) {
            return lack;
        }
        let words = words::text(failure_id(failure));
        match failure {
            // The last thing the program said is what tells one failure from another.
            Failure::Tool(said) => match said.lines().rfind(|line| !line.trim().is_empty()) {
                Some(line) => format!("{words}: {}", line.trim()),
                None => words,
            },
            _ => words,
        }
    }
}

/// Whether `failure` can be the signal that stopped the command: one that ends a run of
/// `ffmpeg`, or the one that asks it what it can write.
fn ended_by_the_signal(failure: &Failure) -> bool {
    matches!(
        failure,
        Failure::Tool(_) | Failure::Cancelled | Failure::Refused(Refusal::NotOffered(_))
    )
}

/// A line about one file.
struct Note {
    source: PathBuf,
    shown: PathBuf,
    id: &'static str,
    message: String,
}

/// How the command ended, in the order of the list.
struct Report {
    /// Each new file: its whole path and the one shown.
    made: Vec<PathBuf>,
    /// The folder of each original as it was written, by its whole path.
    folders: HashMap<PathBuf, PathBuf>,
    failed: Vec<Note>,
    lost: Vec<Note>,
    already: usize,
    left_out: usize,
    left: usize,
    not_smaller: usize,
    without_card: usize,
    stopped: bool,
}

impl Report {
    fn of(files: Vec<File>, summary: Summary, explain: &Explain, stopped: bool) -> Report {
        let mut report = Report {
            made: summary.made,
            folders: HashMap::new(),
            failed: Vec::new(),
            lost: Vec::new(),
            already: summary.skipped,
            left_out: 0,
            left: summary.left,
            not_smaller: summary.not_smaller,
            without_card: summary.without_card,
            stopped,
        };
        let mut failures: HashMap<PathBuf, Failure> = summary.failed.into_iter().collect();
        let mut losses = summary.lost;
        for File {
            source,
            shown,
            what,
        } in files
        {
            if let (Some(folder), Some(as_written)) = (source.parent(), shown.parent()) {
                report
                    .folders
                    .insert(folder.to_path_buf(), as_written.to_path_buf());
            }
            let note = |id, message| Note {
                source: source.clone(),
                shown: shown.clone(),
                id,
                message,
            };
            match what {
                What::Convert(kind) => {
                    if let Some(failure) = failures.remove(&source) {
                        // Ctrl+C in a terminal reaches the `ffmpeg` too, which may end first: that
                        // file was stopped, not failed.
                        if stopped && ended_by_the_signal(&failure) {
                            report.left += 1;
                        } else {
                            let id = failure_id(&failure);
                            report.failed.push(note(id, explain.words(&failure, kind)));
                        }
                    }
                    for (_, loss) in losses.extract_if(.., |(lost, _)| *lost == source) {
                        let id = loss_id(loss);
                        report.lost.push(note(id, words::of_one_file(id)));
                    }
                }
                What::Refuse(id, ref message) => {
                    report.failed.push(note(id, message.clone()));
                }
                What::LeaveOut => report.left_out += 1,
            }
        }
        report
    }

    /// A new file as it is shown: in its folder as the user wrote it, whole when there is no
    /// telling.
    fn shown(&self, made: &Path, out: Option<&Path>) -> PathBuf {
        let folder = out.or_else(|| {
            made.parent()
                .and_then(|folder| self.folders.get(folder))
                .map(PathBuf::as_path)
        });
        match (folder, made.file_name()) {
            (Some(folder), Some(name)) => folder.join(name),
            _ => made.to_path_buf(),
        }
    }

    fn say(&self, args: &args::Convert, denied: &mut Denied, out: &mut Output) -> i32 {
        for made in &self.made {
            out.path(&self.shown(made, args.out.as_deref()));
        }
        let refused = failure_id(&Failure::CannotWrite);
        for note in self.failed.iter().chain(&self.lost) {
            if note.id == refused && denied.holds(&note.source) {
                // Not said ahead: the new file was to be of the same format.
                denied.tell(out);
                continue;
            }
            out.message(&format!("{}: {}", note.shown.display(), note.message));
        }
        if self.not_smaller > 0 {
            out.message(&words::count("convert_not_smaller", self.not_smaller));
        }
        if self.without_card > 0 {
            out.message(&words::count("convert_without_card", self.without_card));
        }
        out.message(&self.last_line(args.to));
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let notes = |notes: &[Note], id: &str| {
            notes
                .iter()
                .map(|note| {
                    let mut entry = json!({"source": text(&note.source), "message": note.message});
                    entry[id] = note.id.into();
                    entry
                })
                .collect::<Vec<_>>()
        };
        out.document(&json!({
            "made": self.made.iter().map(|made| text(made)).collect::<Vec<_>>(),
            "skipped": self.already + self.left_out,
            "failed": notes(&self.failed, "reason"),
            "lost": notes(&self.lost, "what"),
            "left": self.left,
            "cancelled": self.stopped,
        }));
        if self.stopped {
            STOPPED
        } else if self.failed.is_empty() && self.left == 0 {
            DONE
        } else {
            FAILED
        }
    }

    fn last_line(&self, to: Format) -> String {
        let mut parts = vec![format!("{} converted", self.made.len())];
        let counts = [
            (self.already, "already in this format"),
            (self.left_out, "of another kind left out"),
            (self.failed.len(), "not converted"),
            (self.left, "not started"),
        ];
        for (count, what) in counts {
            if count > 0 {
                parts.push(format!("{count} {what}"));
            }
        }
        if self.stopped {
            parts.push("stopped".to_owned());
        }
        format!("{}: {}", to.label(), parts.join(", "))
    }
}
