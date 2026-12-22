//! The live source: the running ffmpeg process whose output the TV reads.

use super::*;
use crate::common::util::lock;

/// What an open of the source did, for the observer.
#[derive(Debug, Clone)]
pub struct OpenInfo {
    /// Where the stream starts, in seconds.
    pub start: f64,
    pub pipeline: Pipeline,
    /// The `ffmpeg` command line.
    pub command_line: String,
}

type Observer = Arc<dyn Fn(&OpenInfo) + Send + Sync>;

/// The live stream of a plan: every `open(start)` starts `ffmpeg` at `start` seconds; dropping the reader
/// (the TV closed the connection, or seeked) kills it.
pub struct FfmpegSource {
    ffmpeg: PathBuf,
    input: PathBuf,
    plan: CastPlan,
    media: CastMedia,
    caps: EncoderCaps,
    observer: Option<Observer>,
    last_pid: AtomicU32,
}

impl FfmpegSource {
    pub fn new(
        ffmpeg: impl Into<PathBuf>,
        input: impl Into<PathBuf>,
        plan: CastPlan,
        media: CastMedia,
        caps: EncoderCaps,
    ) -> FfmpegSource {
        FfmpegSource {
            ffmpeg: ffmpeg.into(),
            input: input.into(),
            plan,
            media,
            caps,
            observer: None,
            last_pid: AtomicU32::new(0),
        }
    }

    /// Calls `f` every time `ffmpeg` is started (to print the command line).
    pub fn on_open(mut self, f: impl Fn(&OpenInfo) + Send + Sync + 'static) -> FfmpegSource {
        self.observer = Some(Arc::new(f));
        self
    }

    /// Process id of the last `ffmpeg` started (0 before the first).
    pub fn last_pid(&self) -> u32 {
        self.last_pid.load(Ordering::SeqCst)
    }

    fn start_process(&self, start: f64, pipeline: Pipeline) -> io::Result<FfmpegReader> {
        let args = FfmpegArgs::build_with(
            &self.plan,
            &self.media,
            &self.input,
            start,
            &self.caps,
            pipeline,
        )
        .map_err(|e| io::Error::other(e.to_string()))?;
        let command_line = format!(
            "{} {}",
            self.ffmpeg.display(),
            args.iter()
                .map(|a| quote_for_display(a))
                .collect::<Vec<_>>()
                .join(" ")
        );
        log::info!("cast: ffmpeg from {start:.2}s: {command_line}");
        if let Some(observer) = &self.observer {
            let actual = if pipeline == Pipeline::Gpu
                && FfmpegArgs::preferred_pipeline(&self.plan, &self.media, &self.caps)
                    == Pipeline::Gpu
            {
                Pipeline::Gpu
            } else {
                Pipeline::Safe
            };
            observer(&OpenInfo {
                start,
                pipeline: actual,
                command_line,
            });
        }
        let reader = FfmpegReader::spawn(&self.ffmpeg, &args)?;
        self.last_pid.store(reader.child.id(), Ordering::SeqCst);
        Ok(reader)
    }
}

impl LiveSource for FfmpegSource {
    fn open(&self, start: f64) -> io::Result<Box<dyn Read + Send>> {
        let preferred = FfmpegArgs::preferred_pipeline(&self.plan, &self.media, &self.caps);
        let mut reader = self.start_process(start, preferred)?;
        // Wait for the first bytes: when the GPU pipeline cannot work for this file `ffmpeg` dies at once,
        // and the safe pipeline takes over.
        match reader.prime() {
            Ok(()) => Ok(Box::new(reader)),
            Err(first) if preferred == Pipeline::Gpu => {
                log::warn!("cast: the GPU pipeline failed ({first}); using the safe one");
                drop(reader);
                let mut reader = self.start_process(start, Pipeline::Safe)?;
                reader.prime()?;
                Ok(Box::new(reader))
            }
            Err(e) => Err(e),
        }
    }
}

/// The first line of a failure, for messages.
fn first_line(text: &str) -> &str {
    text.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
}

fn quote_for_display(arg: &str) -> String {
    if arg.is_empty() || arg.contains([' ', '[', ']', ';']) {
        format!("\"{arg}\"")
    } else {
        arg.to_string()
    }
}

/// stdout of a running `ffmpeg`. Dropping it kills the process.
struct FfmpegReader {
    child: Child,
    stdout: ChildStdout,
    /// The first chunk, read while starting (served before anything else).
    primed: Vec<u8>,
    primed_pos: usize,
    stderr: Arc<Mutex<String>>,
    stderr_thread: Option<JoinHandle<()>>,
}

impl FfmpegReader {
    fn spawn(ffmpeg: &Path, args: &[String]) -> io::Result<FfmpegReader> {
        let mut cmd = Command::new(ffmpeg);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn().map_err(|e| {
            io::Error::new(e.kind(), format!("cannot run {}: {e}", ffmpeg.display()))
        })?;
        crate::common::process::children::adopt(&child);
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("no stdout"))?;
        let mut err = child
            .stderr
            .take()
            .ok_or_else(|| io::Error::other("no stderr"))?;
        let stderr = Arc::new(Mutex::new(String::new()));
        let sink = stderr.clone();
        let stderr_thread = thread::Builder::new()
            .name("cast-ffmpeg-stderr".into())
            .spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n) = err.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let mut text = lock(&sink);
                    if text.len() < 16 * 1024 {
                        text.push_str(&String::from_utf8_lossy(&buf[..n]));
                    }
                }
            })?;
        Ok(FfmpegReader {
            child,
            stdout,
            primed: Vec::new(),
            primed_pos: 0,
            stderr,
            stderr_thread: Some(stderr_thread),
        })
    }

    /// Reads the first chunk. An error (with the `ffmpeg` message) when the process ends without output.
    fn prime(&mut self) -> io::Result<()> {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match self.stdout.read(&mut buf) {
                Ok(0) => {
                    let status = self.child.wait().map(|s| s.to_string()).unwrap_or_default();
                    if let Some(t) = self.stderr_thread.take() {
                        let _ = t.join();
                    }
                    let message = lock(&self.stderr).clone();
                    return Err(io::Error::other(format!(
                        "ffmpeg produced nothing ({status}): {}",
                        first_line(&message)
                    )));
                }
                Ok(n) => {
                    buf.truncate(n);
                    self.primed = buf;
                    return Ok(());
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

impl Read for FfmpegReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.primed_pos < self.primed.len() {
            let n = out.len().min(self.primed.len() - self.primed_pos);
            out[..n].copy_from_slice(&self.primed[self.primed_pos..self.primed_pos + n]);
            self.primed_pos += n;
            return Ok(n);
        }
        self.stdout.read(out)
    }
}

impl Drop for FfmpegReader {
    fn drop(&mut self) {
        match self.child.try_wait() {
            // It ended by itself with an error: say why.
            Ok(Some(status)) if !status.success() => {
                if let Some(t) = self.stderr_thread.take() {
                    let _ = t.join();
                }
                let message = lock(&self.stderr).clone();
                log::warn!("cast: ffmpeg failed ({status}): {}", first_line(&message));
            }
            Ok(Some(_)) => {}
            _ => {
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
        if let Some(t) = self.stderr_thread.take() {
            let _ = t.join();
        }
    }
}
