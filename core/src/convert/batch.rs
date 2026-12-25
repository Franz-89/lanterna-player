//! Converting a list of files: the workers, what they report and the summary at the end.
//!
//! One thread names the outputs, starts the workers and tells of the advance; the workers read and
//! plan the files just ahead of the work. Nothing is waited for on the caller's thread.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use super::cover::{self, Pictures};
use super::lanes::{self, Limits, Need};
use super::output::{Journal, Names, Reservation, Unfinished};
use super::picture::Readers;
use super::plan::{Facts, Lane, Loss, Plan, Task, Work, plan_file};
use super::read::{MediaFacts, Reader};
use super::{Capabilities, Choice, Choices, Destination, Failure, Format, Kind, Quality, Refusal};
use super::{audio, start};
use crate::common::priority;
use crate::common::process::{
    CANCELLED, DISK_FULL, STALLED, UNREADABLE, file_arg, run_progress, run_progress_fed,
};
use crate::common::util::{folder, free_space, is_writable, lock};
use crate::engine::mpv::MpvLib;
use crate::image::export::{PictureFacts, picture_facts};
use crate::speech::events::EventQueue;

#[cfg(test)]
mod tests;

/// Room that must be free beyond the estimate of a file.
const MARGIN: u64 = 64 * 1024 * 1024;
/// The shortest time between two [`Event::Changed`].
const CHANGED_EVERY: Duration = Duration::from_millis(100);
/// Longest a dropped batch waits for the files being written to be removed.
const DROP_LIMIT: Duration = Duration::from_secs(1);
/// How long ffmpeg may stand still, and the slowest disk that a last pass over a whole file is
/// allowed: some outputs are rewritten at the end without a report.
const STALL: Duration = Duration::from_secs(60);
const SLOWEST_BYTES: f64 = 10e6;
/// The most a file under way counts for, as its duration is only a guess.
const PART: f32 = 0.99;
/// The most the whole batch counts for until it has ended.
const NEARLY: f32 = 0.999;
/// The most seconds a whole output may stop short of the length of its source: encoders leave out
/// some priming, and the last report may come before the last packet.
const SHORT: f64 = 0.5;

/// What a batch works with.
pub struct Tools {
    pub ffmpeg: Option<PathBuf>,
    pub mpv: Option<Arc<MpvLib>>,
    pub cache_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// [`Batch::progress`] has something new.
    Changed,
    /// Sent once, after everything else.
    Finished(Summary),
}

/// How a batch ended. Files are in the order of the list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub made: Vec<PathBuf>,
    pub skipped: usize,
    /// The originals that were not converted, and why.
    pub failed: Vec<(PathBuf, Failure)>,
    /// What the new file of an original does not have.
    pub lost: Vec<(PathBuf, Loss)>,
    /// A cancel left files that were not converted.
    pub cancelled: bool,
    /// Files made to be smaller that are not.
    pub not_smaller: usize,
    /// Files that a cancel or a full disk left as they were: with `made`, `failed` and `skipped`
    /// they are the whole list.
    pub left: usize,
    /// Some files failed and the chosen folder is no longer there.
    pub folder_gone: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// Files that have ended, whichever way.
    pub done: usize,
    pub total: usize,
    /// How far the batch is, from 0 to 1; 1 only once it has ended. It never goes back.
    pub share: f32,
    /// The original of one of the files under way.
    pub current: Option<PathBuf>,
}

/// What writes the new files.
pub(crate) trait Writer: Send + Sync {
    /// What can be written. An error fails every file.
    fn capabilities(&self) -> Result<Capabilities, Failure>;

    /// Does `task` from `source` into the file `output`, which is there and empty. `on_time` gets
    /// the seconds written so far. The result is what was found, only now, not to be in it.
    fn write(
        &self,
        task: &Task,
        source: &Path,
        output: &Path,
        cancel: &AtomicBool,
        on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<Vec<Loss>, Failure>;

    /// The batch has ended: what was kept from file to file can go.
    fn close(&self) {}

    /// How many seconds of sound can be decoded from the stream `stream` of `source`, which takes
    /// a run through all of it; `None` when that cannot be told.
    fn decoded(&self, _source: &Path, _stream: i64, _cancel: &AtomicBool) -> Option<f64> {
        None
    }

    /// Whether new files can go into `folder`; a `chosen` one has to be there.
    fn can_write(&self, folder: &Path, chosen: bool) -> bool {
        (!chosen || folder.is_dir()) && is_writable(folder)
    }

    /// The one name of `folder`, whichever way it is reached.
    fn resolve(&self, folder: &Path) -> PathBuf {
        super::session::canonical(folder)
    }

    /// The room on the volume of `dir`, when the system says.
    fn free_space(&self, dir: &Path) -> Option<u64> {
        free_space(dir)
    }
}

/// The writer of every file: pictures are written by core, the rest by `ffmpeg`.
pub(super) struct Ffmpeg {
    program: Option<PathBuf>,
    covers: Pictures,
    readers: Readers,
}

impl Ffmpeg {
    pub(super) fn new(tools: &Tools) -> Ffmpeg {
        Ffmpeg {
            program: tools.ffmpeg.clone(),
            covers: Pictures::default(),
            readers: Readers::new(tools.mpv.clone(), &tools.cache_dir),
        }
    }

    fn program(&self) -> Result<&Path, Failure> {
        self.program
            .as_deref()
            .ok_or_else(|| Failure::Tool("ffmpeg is not available".into()))
    }
}

impl Writer for Ffmpeg {
    fn capabilities(&self) -> Result<Capabilities, Failure> {
        self.program().map(Capabilities::probe)
    }

    fn write(
        &self,
        task: &Task,
        source: &Path,
        output: &Path,
        cancel: &AtomicBool,
        on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<Vec<Loss>, Failure> {
        if let Task::Picture {
            choice, encoders, ..
        } = task
        {
            let progress = |part: f32| on_time(part.into());
            return self
                .readers
                .convert(source, *choice, encoders, output, cancel, &progress);
        }
        let program = self.program()?;
        let stall = stall_limit(fs::metadata(source).map_or(0, |m| m.len()));
        let Fed {
            between,
            input,
            mut lost,
        } = fed(program, &self.covers, task, source, stall, cancel)?;
        let mut args = vec![OsString::from("-i"), file_arg(source)];
        args.extend_from_slice(between);
        args.push(file_arg(output));
        let start = |args: &[OsString]| match input.as_slice() {
            [] => run_progress(program, args, stall, cancel, on_time),
            input => run_progress_fed(program, args, input, stall, cancel, on_time),
        };
        let mut run = start(&args);
        // A picture that is none, and so has no size, stops the header of some formats: the song
        // is then made without it.
        let no_header = matches!(&run, Err(error) if error.contains("received no packets"));
        if no_header && args.iter().any(|arg| arg == "attached_pic") {
            args.insert(args.len() - 1, OsString::from("-vn"));
            run = start(&args);
            lost.push(Loss::Cover);
        }
        let said = run.map_err(|error| match error.as_str() {
            CANCELLED => Failure::Cancelled,
            STALLED => Failure::Stalled,
            DISK_FULL => Failure::DiskFull,
            _ => match error.strip_prefix(UNREADABLE) {
                Some(reason) => Failure::Refused(Refusal::Unreadable(reason.into())),
                None => Failure::Tool(error),
            },
        })?;
        lost.extend(said.picture_dropped.then_some(Loss::Cover));
        lost.extend(said.undecoded.then_some(Loss::Damaged));
        Ok(lost)
    }

    fn close(&self) {
        self.readers.close();
    }

    fn decoded(&self, source: &Path, stream: i64, cancel: &AtomicBool) -> Option<f64> {
        let stall = stall_limit(fs::metadata(source).map_or(0, |m| m.len()));
        // Timed by the count of the samples, so that the last time reported says how many there
        // were; the file itself goes nowhere.
        let mut args = vec![OsString::from("-i"), file_arg(source)];
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let rest = [
            "-map",
            &format!("0:{stream}"),
            "-filter:a",
            "asetpts=N/SR/TB",
            "-c:a",
            "pcm_s16le",
            "-f",
            "wav",
            null,
        ];
        args.extend(rest.map(OsString::from));
        let reached = AtomicU64::new(0);
        let on_time = |time: f64| {
            reached.fetch_max(time.to_bits(), Ordering::Relaxed);
        };
        run_progress(self.program().ok()?, &args, stall, cancel, &on_time).ok()?;
        Some(f64::from_bits(reached.into_inner()))
    }
}

/// What a task asks of one run of `ffmpeg`.
struct Fed<'a> {
    /// The arguments between the input and the output.
    between: &'a [OsString],
    /// The parts of its standard input.
    input: Vec<Arc<[u8]>>,
    /// What is found, only now, not to be in it.
    lost: Vec<Loss>,
}

/// Makes what `task` gives `ffmpeg` besides the source; a cover is taken out of it by a run.
fn fed<'a>(
    program: &Path,
    pictures: &Pictures,
    task: &'a Task,
    source: &Path,
    stall: Duration,
    cancel: &AtomicBool,
) -> Result<Fed<'a>, Failure> {
    let mut lost = Vec::new();
    let mut input: Vec<Arc<[u8]>> = Vec::new();
    let between = match task {
        Task::Ffmpeg(args) => args,
        Task::FfmpegFed {
            args,
            tags,
            sections,
            picture,
        } => {
            match picture {
                Some(picture) => {
                    let (file, taken) =
                        pictures.metadata(program, source, picture, stall, cancel)?;
                    lost.extend((!taken).then_some(Loss::Cover));
                    input.push(file);
                }
                None => input.push(cover::NO_PICTURE.as_bytes().into()),
            }
            input.push(cover::metadata_lines(tags).into_bytes().into());
            input.push(sections.as_bytes().into());
            args
        }
        Task::Picture { .. } => {
            return Err(Failure::Tool("a picture is not written by one run".into()));
        }
    };
    Ok(Fed {
        between,
        input,
        lost,
    })
}

/// The run of `work` for [`super::ffmpeg_step`].
pub(super) fn step(program: &Path, source: &Path, work: Work) -> Result<super::Step, Failure> {
    let stall = stall_limit(fs::metadata(source).map_or(0, |m| m.len()));
    let cancel = AtomicBool::new(false);
    let pictures = Pictures::default();
    let run = fed(program, &pictures, &work.task, source, stall, &cancel)?;
    Ok(super::Step {
        lane: work.lane,
        args: run.between.to_vec(),
        input: run
            .input
            .iter()
            .flat_map(|part| part.iter().copied())
            .collect(),
    })
}

/// Whether an output that reached `reached` seconds, of a source that lasts `whole`, lacks some of
/// it. No report at all tells nothing.
fn ends_early(whole: f64, reached: f64) -> bool {
    reached > 0.0 && whole - reached > SHORT
}

/// The losses known before the run and those found by it, each once.
fn once_each(known: &[Loss], found: Vec<Loss>) -> Vec<Loss> {
    let mut lost = known.to_vec();
    for loss in found {
        if !lost.contains(&loss) {
            lost.push(loss);
        }
    }
    lost
}

fn stall_limit(source_bytes: u64) -> Duration {
    STALL + Duration::from_secs_f64(source_bytes as f64 / SLOWEST_BYTES)
}

/// Whether a file made to be smaller than the original is not.
fn not_smaller(choice: Choice, kind: Kind, original: u64, made: u64) -> bool {
    choice.format.has_quality(kind) && choice.quality != Quality::High && made >= original
}

/// What was asked of the files of a batch.
pub(crate) struct Chosen {
    pub(crate) choices: Choices,
    /// The places in the list of what is open, and the stream of its sound being heard.
    pub(crate) heard: Option<(Vec<usize>, i64)>,
    /// What was read of the headers of a picture already, by its place in the list.
    pub(super) read: HashMap<usize, Arc<PictureFacts>>,
}

impl From<Choices> for Chosen {
    fn from(choices: Choices) -> Chosen {
        Chosen {
            choices,
            heard: None,
            read: HashMap::new(),
        }
    }
}

/// A batch under way. Dropping it cancels it.
pub struct Batch {
    shared: Arc<Shared>,
}

impl Batch {
    /// Starts converting `files` and returns at once. `events` gets [`Event::Finished`] however
    /// the batch ends.
    pub fn start(
        files: Vec<(PathBuf, Kind)>,
        choices: Choices,
        dest: Destination,
        tools: Arc<Tools>,
        events: Arc<EventQueue<Event>>,
    ) -> Batch {
        let limits = Limits::of_this_computer();
        Batch::start_within(limits, files, choices, dest, tools, events)
    }

    /// [`Batch::start`] with `limits` in place of those of this computer.
    pub fn start_within(
        limits: Limits,
        files: Vec<(PathBuf, Kind)>,
        choices: Choices,
        dest: Destination,
        tools: Arc<Tools>,
        events: Arc<EventQueue<Event>>,
    ) -> Batch {
        let writer = Arc::new(Ffmpeg::new(&tools));
        Batch::start_with(writer, limits, files, choices.into(), dest, tools, events)
    }

    pub(crate) fn start_with(
        writer: Arc<dyn Writer>,
        limits: Limits,
        files: Vec<(PathBuf, Kind)>,
        chosen: Chosen,
        dest: Destination,
        tools: Arc<Tools>,
        events: Arc<EventQueue<Event>>,
    ) -> Batch {
        // With no worker for pictures every other one would wait for ever.
        let limits = Limits {
            light: limits.light.max(1),
            ..limits
        };
        let (batch, end) = Batch::prepare(writer, limits, files, chosen, dest, tools, events);
        if let Err(e) = thread::Builder::new()
            .name("convert".into())
            .spawn(move || end.run())
        {
            log::error!("convert: cannot start a thread: {e}");
        }
        batch
    }

    /// The batch, and what its thread does. The summary is sent when the [`End`] is dropped, so
    /// also when that thread cannot start.
    fn prepare(
        writer: Arc<dyn Writer>,
        limits: Limits,
        files: Vec<(PathBuf, Kind)>,
        chosen: Chosen,
        dest: Destination,
        tools: Arc<Tools>,
        events: Arc<EventQueue<Event>>,
    ) -> (Batch, End) {
        let board = Board {
            outcomes: files.iter().map(|_| None).collect(),
            ..Board::default()
        };
        let shared = Arc::new(Shared {
            files,
            choices: chosen.choices,
            heard: chosen.heard,
            read: chosen.read,
            dest,
            tools,
            writer,
            limits,
            capabilities: OnceLock::new(),
            cancel: AtomicBool::new(false),
            queue: Mutex::new(Queue::default()),
            work: Condvar::new(),
            board: Mutex::new(board),
            news: Condvar::new(),
        });
        let end = End {
            shared: Arc::clone(&shared),
            events,
        };
        (Batch { shared }, end)
    }

    /// Stops the batch and returns at once: files already made stay, those under way leave
    /// nothing.
    pub fn cancel(&self) {
        // Under the lock, so that no worker misses it between a look and its wait.
        let _queue = lock(&self.shared.queue);
        self.shared.cancel.store(true, Ordering::SeqCst);
        self.shared.work.notify_all();
    }

    /// Cheap enough to be read at each frame.
    pub fn progress(&self) -> Progress {
        let shared = &self.shared;
        let total = shared.files.len();
        let board = lock(&shared.board);
        let share = if board.finished {
            1.0
        } else {
            // In `f64`, so that the order of the parts cannot make the sum any smaller.
            let parts: f64 = board
                .running
                .iter()
                .map(|running| f64::from(running.1))
                .sum();
            (((board.done as f64 + parts) / total.max(1) as f64) as f32).min(NEARLY)
        };
        Progress {
            done: board.done,
            total,
            share,
            current: board
                .running
                .last()
                .map(|running| shared.files[running.0].0.clone()),
        }
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        self.cancel();
        // The application may be closing: what is being written is removed first. A worker that
        // is only reading has no file, and one that is held is left behind.
        let board = lock(&self.shared.board);
        let _ = self
            .shared
            .news
            .wait_timeout_while(board, DROP_LIMIT, |board| board.writing > 0);
    }
}

/// What the threads of a batch share. Neither lock is held during work.
struct Shared {
    files: Vec<(PathBuf, Kind)>,
    choices: Choices,
    /// The places in `files` of what is open, and the stream of its sound being heard.
    heard: Option<(Vec<usize>, i64)>,
    read: HashMap<usize, Arc<PictureFacts>>,
    dest: Destination,
    tools: Arc<Tools>,
    writer: Arc<dyn Writer>,
    limits: Limits,
    capabilities: OnceLock<Result<Capabilities, Failure>>,
    cancel: AtomicBool,
    queue: Mutex<Queue>,
    /// The queue has changed.
    work: Condvar,
    board: Mutex<Board>,
    /// The board has changed.
    news: Condvar,
}

/// What is left to do.
#[derive(Default)]
struct Queue {
    /// Files not read yet, with the name of their output.
    unread: VecDeque<(usize, Reservation)>,
    /// How many are being read.
    reading: usize,
    /// Planned files that have not started.
    waiting: Vec<Job>,
    running: Vec<Need>,
    /// The disk is full: nothing more is started.
    stopped: bool,
}

/// A planned file.
struct Job {
    index: usize,
    reservation: Reservation,
    work: Work,
}

impl Job {
    fn need(&self) -> Need {
        Need {
            lane: self.work.lane,
            memory: match self.work.task {
                Task::Picture { memory, .. } => memory,
                // Sound is held to no memory limit.
                Task::Ffmpeg(_) | Task::FfmpegFed { .. } => Some(0),
            },
            above_1080p: false,
        }
    }
}

enum Step {
    Read(usize, Reservation),
    Convert(Job),
}

/// What has happened, read by the interface and by the thread that reports.
#[derive(Default)]
struct Board {
    /// One for each file; `None` for those that have not ended.
    outcomes: Vec<Option<Outcome>>,
    done: usize,
    /// The files under way, and how much of each is done.
    running: Vec<(usize, f32)>,
    /// How many workers have a file they are writing.
    writing: usize,
    workers: usize,
    /// Something changed since the last [`Event::Changed`].
    dirty: bool,
    finished: bool,
}

enum Outcome {
    Made {
        path: PathBuf,
        lost: Vec<Loss>,
        not_smaller: bool,
    },
    Skipped,
    Failed(Failure),
}

/// The thread of a batch, and the summary it owes.
struct End {
    shared: Arc<Shared>,
    events: Arc<EventQueue<Event>>,
}

impl End {
    fn run(self) {
        let shared = &self.shared;
        let journal = match Journal::open(&shared.tools.cache_dir) {
            Ok(journal) => Arc::new(journal),
            Err(e) => {
                log::warn!("convert: cannot open a journal: {e}");
                let failure = Failure::Tool(format!("cannot open a journal: {e}"));
                for index in 0..shared.files.len() {
                    shared.end(index, Outcome::Failed(failure.clone()));
                }
                return;
            }
        };
        let mut names = Names::default();
        let mut unread = VecDeque::with_capacity(shared.files.len());
        for (index, (source, kind)) in shared.files.iter().enumerate() {
            if shared.cancelled() {
                return;
            }
            let format = shared.choice(*kind).format;
            unread.push_back((index, names.reserve(source, &shared.dest, format)));
        }
        lock(&shared.queue).unread = unread;
        self.start_workers(&journal);
        // Here, so that it goes on while the first files are read.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let _ = shared.capabilities();
        }));
        self.report();
    }

    fn start_workers(&self, journal: &Arc<Journal>) {
        let limits = &self.shared.limits;
        let workers = limits
            .light
            .max(limits.hardware)
            .max(limits.processor)
            .min(self.shared.files.len());
        for _ in 0..workers {
            let leaving = Leaving::enter(&self.shared);
            let journal = Arc::clone(journal);
            let spawned = thread::Builder::new()
                .name("convert worker".into())
                .spawn(move || work(leaving, journal));
            if let Err(e) = spawned {
                log::error!("convert: cannot start a thread: {e}");
            }
        }
        if lock(&self.shared.board).workers == 0 {
            // No thread could be started, or all have ended already.
            let unread = !lock(&self.shared.queue).unread.is_empty();
            if unread {
                work(Leaving::enter(&self.shared), Arc::clone(journal));
            }
        }
    }

    /// Sends [`Event::Changed`] until the last worker has left.
    fn report(&self) {
        let shared = &self.shared;
        let mut board = lock(&shared.board);
        loop {
            board = shared
                .news
                .wait_while(board, |board| !board.dirty && board.workers > 0)
                .unwrap_or_else(|e| e.into_inner());
            if board.workers == 0 {
                return;
            }
            board.dirty = false;
            drop(board);
            // The waker is the application's.
            let _ = catch_unwind(AssertUnwindSafe(|| self.events.push(Event::Changed)));
            board = shared
                .news
                .wait_timeout_while(lock(&shared.board), CHANGED_EVERY, |board| {
                    board.workers > 0
                })
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

impl Drop for End {
    fn drop(&mut self) {
        let shared = &self.shared;
        let cancelled = shared.cancelled();
        let stopped = lock(&shared.queue).stopped;
        let mut board = lock(&shared.board);
        board.finished = true;
        board.running.clear();
        let mut summary = Summary::default();
        for (outcome, (source, _)) in board.outcomes.iter().zip(&shared.files) {
            match outcome {
                Some(Outcome::Made {
                    path,
                    lost,
                    not_smaller,
                }) => {
                    summary.made.push(path.clone());
                    summary
                        .lost
                        .extend(lost.iter().map(|&loss| (source.clone(), loss)));
                    summary.not_smaller += usize::from(*not_smaller);
                }
                Some(Outcome::Skipped) => summary.skipped += 1,
                Some(Outcome::Failed(failure)) => {
                    summary.failed.push((source.clone(), failure.clone()));
                }
                None if cancelled || stopped => {
                    summary.left += 1;
                    summary.cancelled = cancelled;
                }
                // Nothing stopped the batch, so it could not do its work.
                None => summary.failed.push((
                    source.clone(),
                    Failure::Tool("internal error: the batch did not run".into()),
                )),
            }
        }
        drop(board);
        // Asked here, so that the caller's thread never waits for the disk.
        if let Destination::Folder(folder) = &shared.dest {
            summary.folder_gone = !summary.failed.is_empty() && !folder.is_dir();
        }
        let _ = catch_unwind(AssertUnwindSafe(|| shared.writer.close()));
        // The waker is the application's.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            self.events.push(Event::Finished(summary));
        }));
    }
}

/// A worker is counted from before it starts until it is dropped.
struct Leaving(Arc<Shared>);

impl Leaving {
    fn enter(shared: &Arc<Shared>) -> Leaving {
        lock(&shared.board).workers += 1;
        Leaving(Arc::clone(shared))
    }
}

impl Drop for Leaving {
    fn drop(&mut self) {
        lock(&self.0.board).workers -= 1;
        self.0.news.notify_all();
    }
}

/// Reads, plans and converts files until none is left for this worker.
fn work(leaving: Leaving, journal: Arc<Journal>) {
    priority::lower_thread();
    // Declared so that the journal is let go before the worker is counted out, and the reader, which
    // may take long to close, after.
    let mut reader = None;
    let leaving = leaving;
    let journal = journal;
    let shared = &leaving.0;
    while let Some(step) = shared.take() {
        match step {
            Step::Read(index, reservation) => shared.plan(index, reservation, &mut reader),
            Step::Convert(job) => shared.convert(job, &journal),
        }
    }
}

impl Shared {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn choice(&self, kind: Kind) -> Choice {
        match kind {
            Kind::Audio => self.choices.audio,
            Kind::Picture => self.choices.picture,
            Kind::Video => self.choices.video,
        }
    }

    fn capabilities(&self) -> Result<&Capabilities, Failure> {
        let asked = self.capabilities.get_or_init(|| self.writer.capabilities());
        asked.as_ref().map_err(Failure::clone)
    }

    /// The next thing for a worker to do, waiting until there is one; `None` when there is none
    /// left.
    fn take(&self) -> Option<Step> {
        let mut queue = lock(&self.queue);
        loop {
            if queue.stopped || self.cancelled() {
                return None;
            }
            let all_read = queue.unread.is_empty() && queue.reading == 0;
            let needs: Vec<Need> = queue.waiting.iter().map(Job::need).collect();
            // The other lanes wait until every file is planned.
            if let Some(next) = lanes::next(&needs, &queue.running, &self.limits)
                .filter(|&next| all_read || needs[next].lane == Lane::Light)
            {
                queue.running.push(needs[next]);
                return Some(Step::Convert(queue.waiting.remove(next)));
            }
            let light = queue.running.iter().filter(|n| n.lane == Lane::Light);
            if queue.reading + light.count() < self.limits.light
                && let Some((index, reservation)) = queue.unread.pop_front()
            {
                queue.reading += 1;
                return Some(Step::Read(index, reservation));
            }
            if all_read && queue.waiting.is_empty() {
                return None;
            }
            queue = self.work.wait(queue).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn plan(&self, index: usize, reservation: Reservation, reader: &mut Option<Reader>) {
        self.show(index);
        let planned =
            catch_unwind(AssertUnwindSafe(|| self.read(index, reader))).unwrap_or_else(|panic| {
                *reader = None;
                Err(panicked(&*panic))
            });
        let job = match planned {
            Ok(Plan::Work(work)) => Some(Job {
                index,
                reservation,
                work,
            }),
            Ok(Plan::Skip(_)) => {
                self.end(index, Outcome::Skipped);
                None
            }
            Ok(Plan::Refuse(refusal)) => {
                self.end(index, Outcome::Failed(Failure::Refused(refusal)));
                None
            }
            Err(failure) => {
                self.fail(index, failure);
                None
            }
        };
        // It is under way again when its turn comes.
        if job.as_ref().is_some_and(|job| job.work.lane != Lane::Light) {
            self.hide(index);
        }
        let mut queue = lock(&self.queue);
        queue.reading -= 1;
        queue.waiting.extend(job);
        self.work.notify_all();
    }

    fn read(&self, index: usize, reader: &mut Option<Reader>) -> Result<Plan, Failure> {
        let (source, kind) = &self.files[index];
        if *kind == Kind::Picture {
            return self.read_picture(index);
        }
        let lib = self
            .tools
            .mpv
            .as_ref()
            .ok_or_else(|| Failure::Tool("libmpv is not available".into()));
        // The writer's own lack is told first: without it there is no point in reading.
        if let Some(Err(failure)) = self.capabilities.get() {
            return Err(failure.clone());
        }
        let facts = lib.and_then(|lib| {
            let reader = match reader {
                Some(reader) => reader,
                None => reader.insert(Reader::new(lib)?),
            };
            reader.media(source, &self.cancel)
        });
        let capabilities = self.capabilities()?;
        let open = self.heard.as_ref().filter(|(at, _)| at.contains(&index));
        let heard = open.map(|&(_, stream)| stream);
        let mut facts = facts?;
        self.ask_about_the_track(source, self.choice(*kind).format, heard, &mut facts)?;
        let facts = Facts::Media(Box::new(facts));
        Ok(self.plan_of(&facts, *kind, capabilities, heard))
    }

    fn plan_of(
        &self,
        facts: &Facts,
        kind: Kind,
        capabilities: &Capabilities,
        heard: Option<i64>,
    ) -> Plan {
        let ffmpeg = self.tools.ffmpeg.as_deref();
        plan_file(facts, self.choice(kind), capabilities, heard, ffmpeg)
    }

    /// The plan of a picture, from its headers: those the list has read, else read now.
    fn read_picture(&self, index: usize) -> Result<Plan, Failure> {
        let capabilities = self.capabilities()?;
        let source = &self.files[index].0;
        // Those of a file that has changed since are read again.
        let read = self.read.get(&index).filter(|facts| {
            fs::metadata(source)
                .is_ok_and(|now| now.len() == facts.bytes && now.modified().ok() == facts.modified)
        });
        let facts = match read {
            Some(facts) => Arc::clone(facts),
            None => match picture_facts(source) {
                Ok(facts) => Arc::new(facts),
                Err(_) if is_gone(source) => return Err(Failure::Missing),
                Err(refusal) => return Ok(Plan::Refuse(refusal)),
            },
        };
        let facts = Facts::Picture(facts);
        Ok(self.plan_of(&facts, Kind::Picture, capabilities, None))
    }

    /// Asks `ffmpeg` when the track to convert starts, in a file where that can be later than the
    /// file itself does: one with a picture or with more tracks, that becomes sound in `format`. A
    /// song is not asked about.
    fn ask_about_the_track(
        &self,
        source: &Path,
        format: Format,
        heard: Option<i64>,
        facts: &mut MediaFacts,
    ) -> Result<(), Failure> {
        let Some(program) = &self.tools.ffmpeg else {
            return Ok(());
        };
        let sound = Format::all_for(Kind::Audio).contains(&format);
        if !sound || facts.media.video.is_none() && facts.audio.len() < 2 {
            return Ok(());
        }
        let duration = facts.media.duration;
        let chosen = audio::chosen(facts, heard);
        if let Some(track) = facts.audio.get_mut(chosen) {
            let said = start::ask(program, source, track.ff_index, duration, &self.cancel)?;
            track.delay = said.delay;
            track.over_24_bits = said.over_24_bits;
        }
        Ok(())
    }

    fn convert(&self, job: Job, journal: &Journal) {
        let index = job.index;
        self.show(index);
        let writing = {
            let mut board = lock(&self.board);
            // Looked at under the lock that a dropped batch takes after cancelling.
            let go = !self.cancelled();
            board.writing += usize::from(go);
            go
        };
        if writing {
            let written = catch_unwind(AssertUnwindSafe(|| self.write(&job, journal)))
                .unwrap_or_else(|panic| Err(panicked(&*panic)));
            lock(&self.board).writing -= 1;
            self.news.notify_all();
            match written {
                Ok((path, found)) => {
                    let original = fs::metadata(&self.files[index].0).map_or(0, |m| m.len());
                    let made = fs::metadata(&path).map_or(0, |m| m.len());
                    let kind = self.files[index].1;
                    // The writing of a picture tells all of it: what its plan says is a warning.
                    let planned = match job.work.task {
                        Task::Picture { .. } => &[][..],
                        Task::Ffmpeg(_) | Task::FfmpegFed { .. } => &job.work.lost,
                    };
                    let outcome = Outcome::Made {
                        not_smaller: not_smaller(self.choice(kind), kind, original, made),
                        lost: once_each(planned, found),
                        path,
                    };
                    self.end(index, outcome);
                }
                Err(failure) => self.fail(index, failure),
            }
        }
        let need = job.need();
        let mut queue = lock(&self.queue);
        if let Some(at) = queue.running.iter().position(|running| *running == need) {
            queue.running.swap_remove(at);
        }
        self.work.notify_all();
    }

    /// Writes the new file of `job` and returns its name, with what the writer found lost.
    fn write(&self, job: &Job, journal: &Journal) -> Result<(PathBuf, Vec<Loss>), Failure> {
        let source = &self.files[job.index].0;
        let target = job.reservation.target();
        let needed = job.work.bytes.unwrap_or(0).saturating_add(MARGIN);
        if self
            .writer
            .free_space(folder(&target))
            .is_some_and(|free| free < needed)
        {
            return Err(Failure::DiskFull);
        }
        let file = Unfinished::create(&job.reservation, journal)
            .map_err(|failure| at_destination(source, failure))?;
        // How far the output got, in the seconds `ffmpeg` last reported.
        let reached = AtomicU64::new(0);
        let on_time = |time: f64| {
            reached.fetch_max(time.to_bits(), Ordering::Relaxed);
            if let Some(seconds) = job.work.seconds.filter(|&s| s > 0.0) {
                self.advance(job.index, (time / seconds) as f32);
            }
        };
        let mut found = self
            .writer
            .write(&job.work.task, source, file.path(), &self.cancel, &on_time)
            .map_err(|failure| match failure {
                // Removed, or on a disk that was taken out: the program says it in its own way.
                Failure::Tool(_) | Failure::Refused(Refusal::Unreadable(_)) if is_gone(source) => {
                    Failure::Missing
                }
                Failure::Tool(_) if !folder(&target).is_dir() => Failure::CannotWrite,
                failure => failure,
            })?;
        let format = self.choice(self.files[job.index].1).format;
        if fs::metadata(file.path()).is_ok_and(|m| audio::past_limit(format, m.len())) {
            return Err(Failure::Refused(Refusal::TooLong));
        }
        // A program that ended well may have read only a part of it.
        if is_gone(source) {
            return Err(Failure::Missing);
        }
        if self.cancelled() {
            return Err(Failure::Cancelled);
        }
        let undecoded = found.contains(&Loss::Damaged);
        found.retain(|&loss| loss != Loss::Damaged);
        if let Some(whole) = job.work.whole {
            let reached = f64::from_bits(reached.into_inner());
            // What `ffmpeg` could not decode may be no sound at all, as a tag after it is: the
            // sound is then counted.
            let damaged = match undecoded {
                true => self
                    .writer
                    .decoded(source, whole.stream, &self.cancel)
                    .is_none_or(|decoded| whole.seconds - decoded > SHORT),
                false => whole.end_tells && ends_early(whole.seconds, reached),
            };
            found.extend(damaged.then_some(Loss::Damaged));
            if self.cancelled() {
                return Err(Failure::Cancelled);
            }
        }
        let path = file
            .publish()
            .map_err(|failure| at_destination(source, failure))?;
        Ok((path, found))
    }

    /// Lists the file `index` as under way.
    fn show(&self, index: usize) {
        let mut board = lock(&self.board);
        if !board.running.iter().any(|running| running.0 == index) {
            board.running.push((index, 0.0));
            self.tell(board);
        }
    }

    fn hide(&self, index: usize) {
        let mut board = lock(&self.board);
        board.running.retain(|running| running.0 != index);
        self.tell(board);
    }

    fn advance(&self, index: usize, part: f32) {
        let mut board = lock(&self.board);
        if let Some(running) = board.running.iter_mut().find(|running| running.0 == index)
            && part.min(PART) > running.1
        {
            running.1 = part.min(PART);
            self.tell(board);
        }
    }

    /// A file that ended with `failure`: one that was cancelled has no outcome.
    fn fail(&self, index: usize, failure: Failure) {
        // It stays listed until the batch ends, or its part would be taken back from the share.
        if failure == Failure::Cancelled {
            return;
        }
        if failure == Failure::DiskFull {
            // Before the file is counted, so that no worker starts another.
            lock(&self.queue).stopped = true;
            self.work.notify_all();
        }
        self.end(index, Outcome::Failed(failure));
    }

    fn end(&self, index: usize, outcome: Outcome) {
        let mut board = lock(&self.board);
        board.running.retain(|running| running.0 != index);
        board.outcomes[index] = Some(outcome);
        board.done += 1;
        self.tell(board);
    }

    fn tell(&self, mut board: std::sync::MutexGuard<'_, Board>) {
        board.dirty = true;
        drop(board);
        self.news.notify_all();
    }
}

/// Whether there is surely nothing at `path`.
fn is_gone(path: &Path) -> bool {
    fs::metadata(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
}

/// What a failure to make or name the new file of `source` means: `Missing` is said of an
/// original, so it stays only when that is gone too.
fn at_destination(source: &Path, failure: Failure) -> Failure {
    match failure {
        Failure::Missing if !is_gone(source) => Failure::CannotWrite,
        failure => failure,
    }
}

fn panicked(panic: &(dyn Any + Send)) -> Failure {
    let why = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no reason given");
    log::error!("convert: a file panicked: {why}");
    Failure::Tool(format!("internal error: {why}"))
}
