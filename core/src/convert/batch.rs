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
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use super::cover::{self, Pictures};
use super::lanes::{self, Limits, Need};
use super::output::{Journal, Names, Reservation, Unfinished};
use super::picture::Readers;
use super::plan::{Facts, Lane, Loss, Plan, Task, Work, plan_file};
use super::read::{MediaFacts, Reader};
use super::video::args::{args, decodes_on_card};
use super::video::gif::{self, Gif};
use super::video::quality::Encoder;
use super::video::tonemap::Tone;
use super::video::unrolling::{Unroll, Unrolling};
use super::video::{VideoEncode, VideoPlan};
use super::{Capabilities, Choice, Choices, Destination, Failure, Format, Kind, Quality, Refusal};
use super::{audio, start};
use crate::common::event_queue::EventQueue;
use crate::common::priority;
use crate::common::process::{
    CANCELLED, DISK_FULL, ENCODER, ENOUGH, Ended, MUXER, STALLED, STUCK, UNREADABLE, WORDLESS,
    file_arg, run_progress_seen, time_to_read,
};
use crate::common::util::{folder, free_space, is_writable, lock};
use crate::engine::mpv::MpvLib;
use crate::image::export::{PictureFacts, picture_facts};
use crate::media::encoders::{EncoderCaps, Host, ProbeCase, shared_caps_unless};

#[cfg(test)]
mod tests;

/// Room that must be free beyond the estimate of a file.
const MARGIN: u64 = 64 * 1024 * 1024;
/// The shortest time between two [`Event::Changed`].
const CHANGED_EVERY: Duration = Duration::from_millis(100);
/// Longest a dropped batch waits for the files being written to be removed.
const DROP_LIMIT: Duration = Duration::from_secs(1);
/// How long ffmpeg may stand still, and take a picture out. Time asleep does not count.
const STALL: Duration = Duration::from_secs(60);
/// The most a file under way counts for, as its duration is only a guess.
const PART: f32 = 0.99;
/// The most turns a file takes, each with an output of its own: a copy the muxer refuses; the encode of
/// it on the graphics card, refused beside another file; the same alone; the same without the data
/// tracks; and that by the processor. A turn that reads with the decoder of the card may run `ffmpeg`
/// twice, and one more is taken when that decoder hangs: a file that meets it all ends before the last.
const MOST_TURNS: usize = 5;
/// How many times the decoder of the card may hang in a batch before it is left alone.
const MOST_DECODER_HANGS: usize = 2;
/// The share of the run of a GIF that reading its video takes.
const READING: f64 = 0.75;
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
    /// Videos made by the processor, as AV1, in a format the graphics card is preferred for: there is no
    /// encoder in this computer that takes them, or it failed.
    pub without_card: usize,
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

/// Why the writer made nothing of a task. Only a video has another way of being made.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Unmade {
    Failed(Failure),
    /// The container refused a stream or its times, in the words of `ffmpeg`.
    Refused(String),
    /// The encoder of the picture could not be opened, or gave up, in its words. They do not tell
    /// a card that is busy from one that cannot do it.
    Encoder(String),
    /// The run that encodes stopped advancing: the encoder or the decoder of the card hangs, or a
    /// disk does not answer.
    Hung {
        /// It read with the decoder of the card.
        decoding: bool,
    },
    /// The same, and the process does not end either.
    Stuck,
}

impl From<Failure> for Unmade {
    fn from(failure: Failure) -> Unmade {
        Unmade::Failed(failure)
    }
}

impl From<Unmade> for Failure {
    fn from(unmade: Unmade) -> Failure {
        match unmade {
            Unmade::Failed(failure) => failure,
            Unmade::Refused(words) | Unmade::Encoder(words) => Failure::Tool(words),
            Unmade::Hung { .. } | Unmade::Stuck => Failure::Stalled,
        }
    }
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
    ) -> Result<Vec<Loss>, Unmade>;

    /// What the graphics card encodes. Slow the first time; asked only for a video.
    fn encoders(&self, _cancel: &AtomicBool) -> Result<EncoderCaps, Failure> {
        Ok(EncoderCaps::default())
    }

    /// Whether the encoder of `case` still makes a file out of a picture of its own, found out in a
    /// few seconds.
    fn encodes(&self, _case: ProbeCase, _cancel: &AtomicBool) -> Result<bool, Failure> {
        Ok(true)
    }

    /// The last picture of the batch has ended, or the batch itself: what was kept from picture to
    /// picture can go. A picture may still come after it.
    fn close(&self) {}

    /// How many seconds of sound can be decoded from the stream `stream` of `source`, which takes
    /// a run through all of it; `None` when that cannot be told.
    fn decoded(&self, _source: &Path, _stream: i64, _cancel: &AtomicBool) -> Option<f64> {
        None
    }

    /// Told before the name of the file `index` is given out, so that a test can hold it there.
    #[cfg(test)]
    fn naming(&self, _index: usize) {}

    /// Told when the file `index` is about to be read, so that a test can hold it there.
    #[cfg(test)]
    fn reading(&self, _index: usize) {}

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

/// Runs `ffmpeg`, feeding it `input`; tests take its place.
type Run = dyn Fn(
        &Path,
        &[OsString],
        &[Arc<[u8]>],
        Duration,
        &AtomicBool,
        &dyn Fn(f64) -> Option<Duration>,
        &(dyn Fn(f64) + Sync),
    ) -> Result<Ended, String>
    + Send
    + Sync;

/// The writer of every file: pictures are written by core, the rest by `ffmpeg`.
pub(super) struct Ffmpeg {
    program: Option<PathBuf>,
    covers: Pictures,
    readers: Readers,
    run: Box<Run>,
}

impl Ffmpeg {
    pub(super) fn new(tools: &Tools) -> Ffmpeg {
        Ffmpeg {
            program: tools.ffmpeg.clone(),
            covers: Pictures::default(),
            readers: Readers::new(tools.mpv.clone(), &tools.cache_dir),
            run: Box::new(run_progress_seen),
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

    fn encoders(&self, cancel: &AtomicBool) -> Result<EncoderCaps, Failure> {
        let Some(program) = &self.program else {
            return Ok(EncoderCaps::default());
        };
        let found = shared_caps_unless(program, cancel).copied();
        match cancel.load(Ordering::SeqCst) {
            true => Err(Failure::Cancelled),
            false => Ok(found.unwrap_or_default()),
        }
    }

    fn encodes(&self, case: ProbeCase, cancel: &AtomicBool) -> Result<bool, Failure> {
        match case.run(self.program()?, cancel) {
            Err(e) if e == CANCELLED => Err(Failure::Cancelled),
            Err(e) => {
                log::warn!("convert: {case:?} fails on a picture of its own too: {e}");
                Ok(false)
            }
            Ok(()) => Ok(true),
        }
    }

    fn write(
        &self,
        task: &Task,
        source: &Path,
        output: &Path,
        cancel: &AtomicBool,
        on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<Vec<Loss>, Unmade> {
        if let Task::Picture {
            choice, encoders, ..
        } = task
        {
            let progress = |part: f32| on_time(part.into());
            let made = self
                .readers
                .convert(source, *choice, encoders, output, cancel, &progress);
            return made.map_err(Unmade::from);
        }
        let program = self.program()?;
        match task {
            Task::Gif(gif) => return self.gif(program, gif, source, output, cancel, on_time),
            Task::Video(plan) => {
                return self.video(program, plan, source, output, cancel, on_time);
            }
            Task::Ffmpeg(_) | Task::FfmpegFed { .. } | Task::Picture { .. } => {}
        }
        let stall = stall_of_a_sound(fs::metadata(source).map_or(0, |m| m.len()));
        let Fed {
            between,
            input,
            mut lost,
        } = fed(program, &self.covers, task, source, stall, cancel)?;
        let mut args = vec![OsString::from("-i"), file_arg(source)];
        args.extend_from_slice(between);
        args.push(file_arg(output));
        let start = |args: &[OsString]| {
            let on_picture = |_: f64| Some(stall);
            (self.run)(program, args, &input, stall, cancel, &on_picture, on_time)
        };
        let mut run = start(&args);
        // A picture that is none, and so has no size, stops the header of some formats: the song
        // is then made without it.
        let no_header = matches!(&run, Err(error) if NO_HEADER.iter().any(|w| error.contains(w)));
        if no_header && args.iter().any(|arg| arg == "attached_pic") {
            args.insert(args.len() - 1, OsString::from("-vn"));
            run = start(&args);
            lost.push(Loss::Cover);
        }
        let ended = run.map_err(unmade)?;
        lost.extend(ended.picture_dropped.then_some(Loss::Cover));
        lost.extend(ended.undecoded.then_some(Loss::Damaged));
        Ok(lost)
    }

    fn close(&self) {
        self.readers.close();
    }

    fn decoded(&self, source: &Path, stream: i64, cancel: &AtomicBool) -> Option<f64> {
        let stall = stall_of_a_sound(fs::metadata(source).map_or(0, |m| m.len()));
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
        let on_picture = |_: f64| Some(stall);
        let program = self.program().ok()?;
        (self.run)(program, &args, &[], stall, cancel, &on_picture, &on_time).ok()?;
        Some(f64::from_bits(reached.into_inner()))
    }
}

impl Ffmpeg {
    fn gif(
        &self,
        program: &Path,
        gif: &Gif,
        source: &Path,
        output: &Path,
        cancel: &AtomicBool,
        on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<Vec<Loss>, Unmade> {
        let table = gif
            .tone
            .map(Table::write)
            .transpose()
            .map_err(|e| Failure::Tool(format!("cannot write the table of colours: {e}")))?;
        let between = gif.args(table.as_ref().map(|table| table.file.as_path()));
        let mut line = between.input;
        line.extend([OsString::from("-i"), file_arg(source)]);
        line.extend(between.output);
        line.push(file_arg(output));
        // The pictures read are most of the work, and the first part of the bar.
        let length = f64::from(gif.length_ms) / 1000.0;
        let choosing = Duration::from_secs(gif.choosing_secs.into());
        let first = OnceLock::new();
        let on_picture = |time: f64| {
            let read = time - *first.get_or_init(|| time);
            if read > gif::LONGEST {
                return None;
            }
            on_time(read * READING);
            // Nothing is told between the last picture and the first one written, while the colours
            // are chosen.
            Some(match read > length - 1.0 {
                true => STALL + choosing,
                false => STALL,
            })
        };
        let written = |time: f64| on_time(length * READING + time * (1.0 - READING));
        // Each picture is told of as it is read, so the limit is that of any other run.
        (self.run)(program, &line, &[], STALL, cancel, &on_picture, &written).map_err(|error| {
            match error.as_str() {
                ENOUGH => Failure::Refused(Refusal::TooLongForGif).into(),
                _ => unmade(error),
            }
        })?;
        Ok(Vec::new())
    }

    /// Writes the video of `plan`, trying again without the decoder of the graphics card when that
    /// run fails. The other ways of making it are for the batch, which has a lane for each.
    fn video(
        &self,
        program: &Path,
        plan: &VideoPlan,
        source: &Path,
        output: &Path,
        cancel: &AtomicBool,
        on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<Vec<Loss>, Unmade> {
        let mut lost = Vec::new();
        // Matroska takes its pictures from files of their own.
        let mut attached: Vec<(Attached, &str)> = Vec::new();
        if plan.format == Format::Mkv {
            for (n, picture) in plan.cover.iter().chain(&plan.more_pictures).enumerate() {
                let taken = cover::take(program, source, &picture.stream, STALL, cancel)?;
                match taken.and_then(|image| Attached::write(&image, picture.mime, n).ok()) {
                    Some(file) => attached.push((file, picture.mime)),
                    None => lost.push(Loss::Cover),
                }
            }
        }
        // Asked only for the encoder that needs to know.
        let av1 = plan
            .encoded()
            .is_some_and(|encode| encode.encoder == Encoder::SvtAv1);
        let matrix = av1 && start::has_display_matrix(program, source, cancel)?;
        let files: Vec<_> = attached
            .iter()
            .map(|(file, mime)| (file.path.as_str(), *mime))
            .collect();
        let unrolling = match &plan.unroll {
            Some(unroll) => Some(Unrolling::of(unroll, source, cancel)?),
            None => None,
        };
        let mut decoding = false;
        let ended = without_the_card_if_it_fails(decodes_on_card(plan), |on_card| {
            decoding = on_card;
            let between = args(plan, Host::CURRENT, on_card, matrix, &files);
            let mut line = between.input;
            line.extend([OsString::from("-i"), file_arg(source)]);
            line.extend(between.output);
            line.push(file_arg(output));
            match &unrolling {
                Some(unrolling) => unrolling.run(program, &line, STALL, cancel, on_time),
                None => (self.run)(
                    program,
                    &line,
                    &[],
                    STALL,
                    cancel,
                    &|_| Some(STALL),
                    on_time,
                ),
            }
        })
        .map_err(|error| match error.as_str() {
            STALLED => Unmade::Hung { decoding },
            STUCK => Unmade::Stuck,
            _ => unmade(error),
        })?;
        lost.extend(ended.subtitles_lost.then_some(Loss::Subtitles));
        Ok(lost)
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

/// Makes what `task` gives `ffmpeg` besides the source; a cover is taken out of it by a run, which reads
/// the whole of it and is given `stall` for that.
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
        // They have runs of their own, or none.
        Task::Video(_) | Task::Gif(_) | Task::Picture { .. } => &[][..],
    };
    Ok(Fed {
        between,
        input,
        lost,
    })
}

/// What `ffmpeg` says of an output whose header cannot be written.
const NO_HEADER: [&str; 2] = ["Could not write header", "received no packets"];

/// The run of `work` for [`super::ffmpeg_step`].
pub(super) fn step(program: &Path, source: &Path, work: Work) -> Result<super::Step, Failure> {
    let cancel = AtomicBool::new(false);
    let pictures = Pictures::default();
    let stall = stall_of_a_sound(fs::metadata(source).map_or(0, |m| m.len()));
    let run = fed(program, &pictures, &work.task, source, stall, &cancel)?;
    let one_run = matches!(&work.task, Task::Ffmpeg(_) | Task::FfmpegFed { .. });
    Ok(super::Step {
        lane: work.lane,
        args: one_run.then(|| run.between.to_vec()),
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

/// How long a run that takes the sound of `bytes` of source may stand still. The sound of a film may
/// start late or end early, and nothing moves in the reports while the rest is read.
fn stall_of_a_sound(bytes: u64) -> Duration {
    STALL + time_to_read(bytes)
}

/// `run`, given whether to read with the card's decoder, made again without it when that run fails.
fn without_the_card_if_it_fails<T>(
    on_card: bool,
    mut run: impl FnMut(bool) -> Result<T, String>,
) -> Result<T, String> {
    match run(on_card) {
        Err(error) if on_card && is_of_the_tool(&error) => {
            log::warn!("convert: trying again without the card's decoder: {error}");
            run(false)
        }
        done => done,
    }
}

/// Whether a run failed for none of the reasons that would make a second one end the same way, nor
/// for what a muxer refuses or an encoder cannot do.
fn is_of_the_tool(error: &str) -> bool {
    ![CANCELLED, STALLED, STUCK, DISK_FULL].contains(&error)
        && ![UNREADABLE, MUXER, ENCODER]
            .iter()
            .any(|start| error.starts_with(start))
}

fn unmade(error: String) -> Unmade {
    let after = |start| error.strip_prefix(start).map(str::to_string);
    if let Some(words) = after(MUXER) {
        return Unmade::Refused(words);
    }
    if let Some(words) = after(ENCODER) {
        return Unmade::Encoder(words);
    }
    // What ends `ffmpeg` without a word is a driver, and it has loaded none but that of the card.
    if error.starts_with(WORDLESS) {
        return Unmade::Encoder(error);
    }
    Unmade::Failed(match error.as_str() {
        CANCELLED => Failure::Cancelled,
        STALLED | STUCK => Failure::Stalled,
        DISK_FULL => Failure::DiskFull,
        _ => match after(UNREADABLE) {
            Some(reason) => Failure::Refused(Refusal::Unreadable(reason)),
            None => Failure::Tool(error),
        },
    })
}

/// A folder of its own for a file that `ffmpeg` is given, removed with this.
struct Folder(PathBuf);

impl Folder {
    /// `what` it is for, which is part of its name.
    fn new(what: &str) -> io::Result<Folder> {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let folder = std::env::temp_dir().join(format!(
            "lanterna-{what}-{}-{}",
            std::process::id(),
            MADE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&folder)?;
        Ok(Folder(folder))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            log::warn!("convert: cannot remove a folder of its own: {e}");
        }
    }
}

/// The table of colours of an HDR video, in a file of its own.
struct Table {
    file: PathBuf,
    _folder: Folder,
}

impl Table {
    fn write(tone: Tone) -> io::Result<Table> {
        let folder = Folder::new("colours")?;
        let file = folder.0.join("sdr.cube");
        fs::write(&file, tone.cube())?;
        Ok(Table {
            file,
            _folder: folder,
        })
    }
}

/// A cover in a file of its own. `ffmpeg` names the attachment after what follows the last `/`.
struct Attached {
    path: String,
    _folder: Folder,
}

impl Attached {
    /// The `n`-th picture of its video; the first is the cover, by name.
    fn write(image: &[u8], mime: &str, n: usize) -> io::Result<Attached> {
        let folder = Folder::new("cover")?;
        let extension = match mime {
            "image/jpeg" => "jpg",
            other => other.trim_start_matches("image/"),
        };
        let name = match n {
            0 => "cover".to_string(),
            n => format!("cover-{}", n + 1),
        };
        let file = folder.0.join(format!("{name}.{extension}"));
        let mut path = file.to_string_lossy().into_owned();
        if cfg!(windows) {
            path = path.replace('\\', "/");
        }
        fs::write(&file, image)?;
        Ok(Attached {
            path,
            _folder: folder,
        })
    }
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
    /// See [`Batch::set_playing`].
    pub(crate) playing: bool,
    /// What was read of the headers of a picture already, by its place in the list.
    pub(super) read: HashMap<usize, Arc<PictureFacts>>,
}

impl From<Choices> for Chosen {
    fn from(choices: Choices) -> Chosen {
        Chosen {
            choices,
            heard: None,
            playing: false,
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
            pictures: files.iter().filter(|f| f.1 == Kind::Picture).count(),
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
            queue: Mutex::new(Queue {
                playing: chosen.playing,
                ..Queue::default()
            }),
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

    /// Whether a video plays or is cast in the application, which then needs the graphics card too:
    /// one file at a time is encoded there. It counts from the next file to start.
    pub fn set_playing(&self, playing: bool) {
        lock(&self.shared.queue).playing = playing;
        self.shared.work.notify_all();
    }

    #[cfg(test)]
    pub(crate) fn playing(&self) -> bool {
        lock(&self.shared.queue).playing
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
    /// Names are still being given out: more files are to come to `unread`.
    naming: bool,
    /// How many are being read.
    reading: usize,
    /// Those of them that are videos.
    reading_videos: usize,
    /// Planned files that have not started.
    waiting: Vec<Job>,
    running: Vec<Running>,
    /// See [`Batch::set_playing`].
    playing: bool,
    /// The card has refused a file beside another: from then on it gets one at a time.
    one_on_card: bool,
    /// The encoder of the card hangs: it gets no other file.
    card_hangs: bool,
    /// How many times its decoder has hung.
    decoder_hangs: usize,
    /// The disk is full: nothing more is started.
    stopped: bool,
}

impl Queue {
    /// `limits` as they are for the next file to start.
    fn limits(&self, limits: &Limits) -> Limits {
        let hardware = match self.playing || self.one_on_card {
            true => 1,
            false => limits.hardware,
        };
        Limits {
            hardware,
            av1: if self.playing { 1 } else { limits.av1 },
            ..*limits
        }
    }
}

/// A planned file.
struct Job {
    index: usize,
    reservation: Reservation,
    work: Work,
    /// How many times it has been started.
    turns: usize,
}

impl Job {
    fn need(&self) -> Need {
        need_of(&self.work)
    }
}

/// What `work` asks of the computer.
fn need_of(work: &Work) -> Need {
    let (memory, above_1080p) = match &work.task {
        Task::Video(plan) => (
            Some(plan.unroll.as_ref().map_or(0, Unroll::memory)),
            plan.encoded().is_some_and(VideoEncode::above_1080p),
        ),
        Task::Gif(gif) => (Some(gif.memory), gif.above_1080p()),
        // With the SVT-AV1 of an AVIF in it.
        Task::Picture { memory, .. } => (*memory, false),
        Task::Ffmpeg(_) | Task::FfmpegFed { .. } => (Some(0), false),
    };
    Need {
        lane: work.lane,
        // Of sound and of video on the card none is counted: what they take is small.
        memory,
        av1: match &work.task {
            Task::Video(plan) => plan
                .encoded()
                .and_then(|encode| encode.threads)
                .map_or(0, |threads| threads.memory),
            _ => 0,
        },
        above_1080p,
    }
}

/// A file being converted.
struct Running {
    index: usize,
    need: Need,
    /// Another one was running at some moment of it.
    shared: bool,
}

enum Step {
    Read(usize, Reservation),
    Convert(Box<Job>),
}

/// What has happened, read by the interface and by the thread that reports.
#[derive(Default)]
struct Board {
    /// One for each file; `None` for those that have not ended.
    outcomes: Vec<Option<Outcome>>,
    done: usize,
    /// How many pictures have not ended.
    pictures: usize,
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
        without_card: bool,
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
        lock(&shared.queue).naming = true;
        let named = Arc::clone(shared);
        if let Err(e) = thread::Builder::new()
            .name("convert names".into())
            .spawn(move || named.give_names())
        {
            log::error!("convert: cannot start a thread: {e}");
            shared.give_names();
        }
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
            let queue = lock(&self.shared.queue);
            let unread = queue.naming || !queue.unread.is_empty();
            drop(queue);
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
                    without_card,
                }) => {
                    summary.made.push(path.clone());
                    summary
                        .lost
                        .extend(lost.iter().map(|&loss| (source.clone(), loss)));
                    summary.not_smaller += usize::from(*not_smaller);
                    summary.without_card += usize::from(*without_card);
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
        shared.close_writer();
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

/// The giving out of names, over when this is dropped: the workers then wait for no more files.
struct Naming<'a>(&'a Shared);

impl Drop for Naming<'_> {
    fn drop(&mut self) {
        lock(&self.0.queue).naming = false;
        self.0.work.notify_all();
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
            Step::Convert(job) => shared.convert(*job, &journal),
        }
    }
}

impl Shared {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Gives each file the name of its output, in list order, and hands it to the workers: the
    /// disk is asked about each name, which on a slow folder takes long with many files.
    fn give_names(&self) {
        let _naming = Naming(self);
        let mut names = Names::default();
        for (index, (source, kind)) in self.files.iter().enumerate() {
            if self.cancelled() || lock(&self.queue).stopped {
                return;
            }
            #[cfg(test)]
            self.writer.naming(index);
            let format = self.choices.of(*kind).format;
            let reservation = names.reserve(source, &self.dest, format);
            lock(&self.queue).unread.push_back((index, reservation));
            self.work.notify_all();
        }
    }

    fn capabilities(&self) -> Result<&Capabilities, Failure> {
        let asked = self.capabilities.get_or_init(|| self.writer.capabilities());
        asked.as_ref().map_err(Failure::clone)
    }

    /// The limits of the batch, with the memory that was free when it started.
    fn limits(&self) -> Limits {
        let asked = self
            .capabilities
            .get()
            .and_then(|asked| asked.as_ref().ok());
        Limits {
            av1_memory: asked
                .and_then(|capabilities| capabilities.room.memory)
                .map_or(self.limits.av1_memory, |memory| memory.free),
            ..self.limits
        }
    }

    /// The next thing for a worker to do, waiting until there is one; `None` when there is none
    /// left.
    fn take(&self) -> Option<Step> {
        let mut queue = lock(&self.queue);
        loop {
            if queue.stopped || self.cancelled() {
                return None;
            }
            if queue.card_hangs {
                let failed = Shared::leave_the_card(&mut queue);
                if !failed.is_empty() {
                    drop(queue);
                    for (index, failure) in failed {
                        self.fail(index, failure);
                    }
                    queue = lock(&self.queue);
                    continue;
                }
            }
            let all_read = !queue.naming && queue.unread.is_empty() && queue.reading == 0;
            let needs: Vec<Need> = queue.waiting.iter().map(Job::need).collect();
            let running: Vec<Need> = queue.running.iter().map(|running| running.need).collect();
            // The other lanes wait until every file is planned.
            if let Some(next) = lanes::next(&needs, &running, &queue.limits(&self.limits()))
                .filter(|&next| all_read || needs[next].lane == Lane::Light)
            {
                let mut job = queue.waiting.remove(next);
                job.turns += 1;
                if queue.decoder_hangs >= MOST_DECODER_HANGS
                    && let Task::Video(plan) = &mut job.work.task
                {
                    plan.spare_the_decoder();
                }
                for other in &mut queue.running {
                    other.shared = true;
                }
                queue.running.push(Running {
                    index: job.index,
                    need: needs[next],
                    shared: !running.is_empty(),
                });
                return Some(Step::Convert(Box::new(job)));
            }
            let light = running.iter().filter(|need| need.lane == Lane::Light);
            if queue.reading + light.count() < self.limits.light {
                // With as many videos being read as fit, the other files do not wait behind them.
                let full = queue.reading_videos >= self.limits.video_reads();
                let next = queue
                    .unread
                    .iter()
                    .position(|&(index, _)| !(full && self.is_video(index)));
                if let Some((index, reservation)) = next.and_then(|at| queue.unread.remove(at)) {
                    queue.reading += 1;
                    queue.reading_videos += usize::from(self.is_video(index));
                    return Some(Step::Read(index, reservation));
                }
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
                turns: 0,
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
        queue.reading_videos -= usize::from(self.is_video(index));
        queue.waiting.extend(job);
        self.work.notify_all();
    }

    fn is_video(&self, index: usize) -> bool {
        self.files[index].1 == Kind::Video
    }

    fn read(&self, index: usize, reader: &mut Option<Reader>) -> Result<Plan, Failure> {
        #[cfg(test)]
        self.writer.reading(index);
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
        let choice = self.choices.of(*kind);
        self.ask_about_the_track(source, choice.format, heard, capabilities, &mut facts)?;
        // Only a video is asked about the card.
        let card = match choice.format.is_video() {
            true => self.writer.encoders(&self.cancel)?,
            false => EncoderCaps::default(),
        };
        let ffmpeg = self.tools.ffmpeg.as_deref();
        let unseen = facts.video_facts.unseen;
        let facts = Facts::Media(Box::new(facts));
        let plan = plan_file(&facts, choice, capabilities, &card, heard, ffmpeg);
        if unseen { plan.of_unseen() } else { Ok(plan) }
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
        let choice = self.choices.of(Kind::Picture);
        let ffmpeg = self.tools.ffmpeg.as_deref();
        let (facts, card) = (Facts::Picture(facts), EncoderCaps::default());
        Ok(plan_file(&facts, choice, capabilities, &card, None, ffmpeg))
    }

    /// Asks `ffmpeg` when the track to convert starts, in a file where that can be later than the
    /// file itself does: one with a picture or with more tracks, that becomes sound in `format`. A
    /// song is not asked about.
    fn ask_about_the_track(
        &self,
        source: &Path,
        format: Format,
        heard: Option<i64>,
        capabilities: &Capabilities,
        facts: &mut MediaFacts,
    ) -> Result<(), Failure> {
        let Some(program) = &self.tools.ffmpeg else {
            return Ok(());
        };
        let sound = Format::all_for(Kind::Audio).contains(&format);
        if !sound || facts.media.video.is_none() && facts.audio.len() < 2 {
            return Ok(());
        }
        let chosen = audio::chosen(facts, heard, capabilities);
        if let Some(track) = facts.audio.get_mut(chosen) {
            let said = start::ask(program, source, track.ff_index, &self.cancel)?;
            track.delay = said.delay;
            track.over_24_bits = said.over_24_bits;
            if said.up_to_16_bits {
                track.depth = 16;
            }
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
                .unwrap_or_else(|panic| Err(panicked(&*panic).into()));
            lock(&self.board).writing -= 1;
            self.news.notify_all();
            match written {
                Ok((path, found)) => {
                    let original = fs::metadata(&self.files[index].0).map_or(0, |m| m.len());
                    let made = fs::metadata(&path).map_or(0, |m| m.len());
                    let kind = self.files[index].1;
                    // The writing of a picture tells all of it: what its plan says is a warning.
                    let planned = match &job.work.task {
                        Task::Picture { .. } => &[][..],
                        _ => &job.work.lost,
                    };
                    let outcome = Outcome::Made {
                        not_smaller: not_smaller(self.choices.of(kind), kind, original, made),
                        without_card: matches!(&job.work.task, Task::Video(plan) if plan.stands_in()),
                        lost: once_each(planned, found),
                        path,
                    };
                    self.end(index, outcome);
                }
                Err(unmade) => match self.another_way(job, unmade) {
                    Ok(job) => {
                        self.wait_again(job);
                        return;
                    }
                    Err(failure) => self.fail(index, failure),
                },
            }
        }
        let mut queue = lock(&self.queue);
        queue.running.retain(|running| running.index != index);
        self.work.notify_all();
    }

    /// `job` as it is to be tried after `unmade`, or why it is not. It still counts as running.
    fn another_way(&self, mut job: Job, unmade: Unmade) -> Result<Job, Failure> {
        let Task::Video(plan) = &job.work.task else {
            return Err(unmade.into());
        };
        let name = self.files[job.index].0.display();
        let on_card = job.work.lane == Lane::Hardware;
        let work = match &unmade {
            Unmade::Refused(why) => {
                let Some(retry) = &plan.retry else {
                    return Err(unmade.into());
                };
                log::warn!("convert: the container refuses {name}, trying another way: {why}");
                (**retry).clone()
            }
            Unmade::Encoder(why) if on_card => {
                let mut queue = lock(&self.queue);
                let mut running = queue.running.iter();
                if running.any(|running| running.index == job.index && running.shared) {
                    log::warn!("convert: the card refuses {name}, trying it alone: {why}");
                    queue.one_on_card = true;
                    job.work.clone()
                } else {
                    log::warn!("convert: the card does not encode {name}: {why}");
                    without_card(plan)?
                }
            }
            Unmade::Hung { .. } | Unmade::Stuck if on_card => {
                // A process that does not end still holds the card, and another file may have found it
                // out meanwhile.
                let hangs = matches!(unmade, Unmade::Stuck) || lock(&self.queue).card_hangs;
                if hangs || !self.card_works(plan)? {
                    log::warn!("convert: the card hangs on {name}, it is left alone");
                    lock(&self.queue).card_hangs = true;
                    without_card(plan)?
                } else if matches!(unmade, Unmade::Hung { decoding: true }) {
                    log::warn!("convert: trying {name} again without the card's decoder: it hangs");
                    lock(&self.queue).decoder_hangs += 1;
                    let mut plan = plan.clone();
                    plan.spare_the_decoder();
                    Work {
                        task: Task::Video(plan),
                        ..job.work.clone()
                    }
                } else {
                    log::warn!("convert: {name} stopped advancing, and not for the card");
                    return Err(unmade.into());
                }
            }
            _ => return Err(unmade.into()),
        };
        // The plans end by themselves before this.
        if job.turns >= MOST_TURNS {
            return Err(unmade.into());
        }
        job.work = work;
        Ok(job)
    }

    /// Whether the encoder `plan` uses still encodes: a run that stops may have waited for a disk.
    fn card_works(&self, plan: &VideoPlan) -> Result<bool, Failure> {
        let Some(encode) = plan.encoded() else {
            return Ok(true);
        };
        let Encoder::Hardware(encoder) = encode.encoder else {
            return Ok(true);
        };
        let case = ProbeCase {
            encoder,
            codec: encode.codec,
            ten_bit: encode.ten_bit,
        };
        self.writer.encodes(case, &self.cancel)
    }

    /// Puts back a file that was running, before the others of its lane.
    fn wait_again(&self, job: Job) {
        {
            // It stays listed, or its part would be taken back from the share, and before the ones
            // that advance.
            let mut board = lock(&self.board);
            if let Some(at) = board.running.iter().position(|r| r.0 == job.index) {
                board.running[..=at].rotate_right(1);
            }
        }
        let mut queue = lock(&self.queue);
        queue.running.retain(|running| running.index != job.index);
        queue.waiting.insert(0, job);
        self.work.notify_all();
    }

    /// Takes the files that wait for the card away from it. Returns those that cannot be made
    /// without it, with the reason.
    fn leave_the_card(queue: &mut Queue) -> Vec<(usize, Failure)> {
        let mut failed = Vec::new();
        queue.waiting.retain_mut(|job| {
            let Task::Video(plan) = &job.work.task else {
                return true;
            };
            if job.work.lane != Lane::Hardware {
                return true;
            }
            match without_card(plan) {
                Ok(work) => {
                    job.work = work;
                    true
                }
                Err(failure) => {
                    failed.push((job.index, failure));
                    false
                }
            }
        });
        failed
    }

    /// Writes the new file of `job` and returns its name, with what the writer found lost.
    fn write(&self, job: &Job, journal: &Journal) -> Result<(PathBuf, Vec<Loss>), Unmade> {
        let source = &self.files[job.index].0;
        let target = job.reservation.target();
        let needed = job.work.bytes.unwrap_or(0).saturating_add(MARGIN);
        if self
            .writer
            .free_space(folder(&target))
            .is_some_and(|free| free < needed)
        {
            return Err(Failure::DiskFull.into());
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
            .map_err(|unmade| match unmade {
                // Removed, or on a disk that was taken out: the program says it in its own way.
                Unmade::Refused(_)
                | Unmade::Encoder(_)
                | Unmade::Failed(Failure::Tool(_) | Failure::Refused(Refusal::Unreadable(_)))
                    if is_gone(source) =>
                {
                    Failure::Missing.into()
                }
                Unmade::Refused(_) | Unmade::Encoder(_) | Unmade::Failed(Failure::Tool(_))
                    if !folder(&target).is_dir() =>
                {
                    Failure::CannotWrite.into()
                }
                unmade => unmade,
            })?;
        let format = self.choices.of(self.files[job.index].1).format;
        if fs::metadata(file.path()).is_ok_and(|m| audio::past_limit(format, m.len())) {
            return Err(Failure::Refused(Refusal::TooLong).into());
        }
        // A program that ended well may have read only a part of it.
        if is_gone(source) {
            return Err(Failure::Missing.into());
        }
        if self.cancelled() {
            return Err(Failure::Cancelled.into());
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
                return Err(Failure::Cancelled.into());
            }
        }
        let path = file
            .publish()
            .map_err(|failure| at_destination(source, failure))?;
        Ok((path, found))
    }

    /// Lists the file `index` as under way, the last one: it is the one that is named.
    fn show(&self, index: usize) {
        let mut board = lock(&self.board);
        match board.running.iter().position(|running| running.0 == index) {
            Some(at) => board.running[at..].rotate_left(1),
            None => board.running.push((index, 0.0)),
        }
        self.tell(board);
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
        let picture = self.files[index].1 == Kind::Picture;
        board.pictures -= usize::from(picture);
        let last_picture = picture && board.pictures == 0;
        self.tell(board);
        // The videos, which may take hours, start once this file has left the queue: they find the
        // memory of the readers free.
        if last_picture {
            self.close_writer();
        }
    }

    fn close_writer(&self) {
        let _ = catch_unwind(AssertUnwindSafe(|| self.writer.close()));
    }

    fn tell(&self, mut board: std::sync::MutexGuard<'_, Board>) {
        board.dirty = true;
        drop(board);
        self.news.notify_all();
    }
}

/// The file of `plan` made without the graphics card, or why it cannot be.
fn without_card(plan: &VideoPlan) -> Result<Work, Failure> {
    match plan.without_card.as_deref() {
        Some(Ok(work)) => Ok(work.clone()),
        Some(Err(refusal)) => Err(Failure::Refused(refusal.clone())),
        None => Err(Failure::Refused(Refusal::NeedsHardware)),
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
