//! The batch of the list: the check of the destination, its start and cancel, and what its end leaves.

use super::*;

/// The destination folders asked about by one press of Convert. The answers are its own: one
/// given up takes its place with it.
pub(super) struct Check {
    /// The folders not heard of yet.
    waits: HashSet<PathBuf>,
    pub(super) call: Call<bool>,
}

/// The writer of the session, which has already been asked what it can write. How much memory is free is
/// asked for each batch.
pub(super) struct Known {
    pub(super) writer: Arc<dyn Writer>,
    pub(super) capabilities: Capabilities,
}

impl Writer for Known {
    fn capabilities(&self) -> Result<Capabilities, Failure> {
        Ok(self.capabilities.with_room_now())
    }

    fn write(
        &self,
        task: &Task,
        source: &Path,
        output: &Path,
        cancel: &AtomicBool,
        on_time: &(dyn Fn(f64) + Sync),
    ) -> Result<Vec<Loss>, Unmade> {
        self.writer.write(task, source, output, cancel, on_time)
    }

    fn encoders(&self, cancel: &AtomicBool) -> Result<EncoderCaps, Failure> {
        self.writer.encoders(cancel)
    }

    fn encodes(&self, case: ProbeCase, cancel: &AtomicBool) -> Result<bool, Failure> {
        self.writer.encodes(case, cancel)
    }

    fn close(&self) {
        self.writer.close();
    }

    fn decoded(&self, source: &Path, stream: i64, cancel: &AtomicBool) -> Option<f64> {
        self.writer.decoded(source, stream, cancel)
    }

    fn free_space(&self, dir: &Path) -> Option<u64> {
        self.writer.free_space(dir)
    }
}

impl Session {
    pub fn start(&mut self) -> Start {
        if self.running() {
            return Start::AlreadyRunning;
        }
        if self.checking.is_some() {
            return Start::Checking;
        }
        self.asks = false;
        // The end of the last batch already asks.
        if self.needs_folder() {
            return Start::NeedsFolder;
        }
        if !self.can_start() {
            return Start::Empty;
        }
        // Again, for a folder given up since it was asked.
        self.ask_open();
        let chosen = self.saved.folder.is_some();
        let folders: HashSet<PathBuf> = match &self.saved.folder {
            Some(chosen) => HashSet::from([chosen.clone()]),
            None => self
                .files
                .iter()
                .map(|f| folder(&f.path).to_path_buf())
                .collect(),
        };
        if !chosen
            && folders
                .iter()
                .any(|dir| self.blocked.contains(dir) || (self.lent)(dir))
        {
            self.asks = true;
            return Start::NeedsFolder;
        }
        let writer = Arc::clone(&self.writer);
        let call = reading::ask(
            "convert destination",
            &self.shared,
            folders.iter().cloned().collect(),
            (self.check_limit, Duration::MAX),
            move |folder| writer.can_write(folder, chosen),
        );
        let Some(call) = call else {
            // The batch says it itself when it cannot write.
            self.begin();
            return Start::Started;
        };
        self.checking = Some(Check {
            waits: folders,
            call,
        });
        Start::Checking
    }

    /// Starts the batch once every folder of the check has said it can be written, or gives it up
    /// at the first that cannot, or when no other says in time.
    pub(super) fn take_checked(&mut self) -> Option<Notice> {
        let check = self.checking.as_mut()?;
        let mut refused = false;
        for (folder, writable) in check.call.take() {
            refused |= check.waits.remove(&folder) && !writable;
        }
        let answered = check.waits.is_empty();
        if refused || (!answered && check.call.late(self.check_limit, Duration::MAX)) {
            self.checking = None;
            self.asks = true;
            return Some(Notice::CannotWrite);
        }
        // A listed file may be the open one by another name of its folder.
        let told = self.open.as_ref().is_none_or(|open| {
            open.call.as_ref().is_none_or(|call| self.late(call))
                || open.wanted(&self.files).is_empty()
        });
        // A folder still being listed may bring files whose folders were not asked about.
        if answered && told && self.scanning == 0 {
            self.checking = None;
            self.begin();
        }
        None
    }

    pub(super) fn begin(&mut self) {
        self.stop_looking();
        let writer = Arc::new(Known {
            writer: Arc::clone(&self.writer),
            capabilities: self.capabilities.clone().unwrap_or_default(),
        });
        let files = self
            .files
            .iter()
            .map(|file| (file.path.clone(), file.kind))
            .collect();
        let choices = self.choices();
        let heard = self.open.as_ref().map(|open| {
            let places = self.files.iter().enumerate();
            let at = places.filter(|(_, file)| open.holds(file));
            (at.map(|(at, _)| at).collect(), open.stream)
        });
        let read = self.files.iter().enumerate();
        let read = read.filter_map(|(at, file)| match &file.read {
            Some(Some(Facts::Picture(facts))) => Some((at, Arc::clone(facts))),
            _ => None,
        });
        let read = read.collect();
        self.state = State::Running(Batch::start_with(
            writer,
            (self.limits)(),
            files,
            Chosen {
                choices,
                heard,
                playing: self.playing,
                read,
            },
            self.destination(),
            Arc::clone(&self.shared.tools),
            Arc::clone(&self.shared.events),
        ));
    }

    /// Whether a video plays in the application or is cast by it: the batch then leaves it room on
    /// the graphics card, from the next file it starts. Cheap when it has not changed.
    pub fn set_playing(&mut self, playing: bool) {
        if self.playing == playing {
            return;
        }
        self.playing = playing;
        if let State::Running(batch) = &self.state {
            batch.set_playing(playing);
        }
    }

    /// Stops the batch and returns at once; its end comes through [`Session::poll`]. A batch
    /// that is still being checked never starts.
    pub fn cancel(&mut self) {
        self.checking = None;
        if let State::Running(batch) = &self.state {
            batch.cancel();
        }
    }

    pub(super) fn finish(&mut self, mut summary: Summary) {
        self.seen = false;
        // With no card that could have done it there is nothing to tell.
        if !self.encoders.is_some_and(|encoders| encoders.has_card()) {
            summary.without_card = 0;
        }
        // A retry would leave out the files that a cancel or a full disk never let start.
        let whole = !summary.cancelled
            && summary.left == 0
            && !summary.failed.iter().any(|(_, f)| *f == Failure::DiskFull);
        let mut unwritten = HashSet::new();
        match &self.saved.folder {
            None => {
                // A folder that took no file cannot be written; one that took some can.
                let written: HashSet<&Path> =
                    summary.made.iter().map(|made| folder(made)).collect();
                for (source, failure) in &summary.failed {
                    if *failure == Failure::CannotWrite && !written.contains(folder(source)) {
                        self.blocked.insert(folder(source).to_path_buf());
                        if whole {
                            unwritten.insert(source.clone());
                        }
                    }
                }
            }
            // One that took some files and is still there can take the others.
            Some(_) if whole && (summary.made.is_empty() || summary.folder_gone) => {
                // A folder that is gone may fail its files in other words.
                let gone = summary.folder_gone;
                unwritten = summary
                    .failed
                    .iter()
                    .filter(|(_, failure)| gone || *failure == Failure::CannotWrite)
                    .map(|(source, _)| source.clone())
                    .collect();
            }
            Some(_) => {}
        }
        self.state = State::Done { summary, unwritten };
    }

    /// A list that was converted gives way to the next.
    pub(super) fn leave_done(&mut self) {
        if matches!(self.state, State::Done { .. }) {
            self.clear();
        }
    }
}
