//! What is chosen for the list, and what the files are then known to lose.

use super::*;

/// What the panel plans a file with, to say what becomes of it.
pub(super) struct Planning {
    choices: Choices,
    capabilities: Option<Capabilities>,
    encoders: Option<EncoderCaps>,
    tools: Arc<Tools>,
}

/// Adds to `warnings` what the chosen format and quality lose of `file`, once it has been read,
/// and to `copied` a video that needs no encoding and loses nothing.
pub(super) fn count(
    (warnings, copied): (&mut Vec<Warning>, &mut usize),
    file: &Entry,
    planning: &Planning,
    open: Option<&Open>,
) {
    let (Some(Some(facts)), Some(capabilities)) = (&file.read, &planning.capabilities) else {
        return;
    };
    let choice = planning.choices.of(file.kind);
    // Only a video is asked about the card, and it waits for the answer.
    let encoders = match file.kind {
        Kind::Video => match planning.encoders {
            Some(encoders) => encoders,
            None => return,
        },
        Kind::Audio | Kind::Picture => EncoderCaps::default(),
    };
    let heard = open.filter(|open| open.holds(file)).map(|open| open.stream);
    let ffmpeg = planning.tools.ffmpeg.as_deref();
    let work = match plan_file(facts, choice, capabilities, &encoders, heard, ffmpeg) {
        Plan::Work(work) => work,
        // The photo stays as it is, but its clip was left out of the list.
        Plan::Skip(_) if is_live(facts) => return Warning::count(warnings, Loss::Clip),
        _ => return,
    };
    let whole = work.lost.is_empty();
    for loss in work.lost {
        Warning::count(warnings, loss);
    }
    *copied += usize::from(whole && matches!(&work.task, Task::Video(plan) if plan.copies_all()));
}

/// A photo with the clip of a Live Photo beside it.
pub(super) fn is_live(facts: &Facts) -> bool {
    matches!(facts, Facts::Picture(facts) if facts.lost.contains(&Dropped::LivePhoto))
}

impl Session {
    /// What the files of `kind` become, when that format is offered.
    pub fn choose(&mut self, kind: Kind, format: Format) {
        if self.offered(kind).contains(&format) {
            self.change(kind, |choice| choice.format = format);
        }
    }

    pub fn set_quality(&mut self, kind: Kind, quality: Quality) {
        self.change(kind, |choice| choice.quality = quality);
    }

    pub fn set_size(&mut self, kind: Kind, size: Size) {
        self.change(kind, |choice| choice.size = size);
    }

    /// Changes what is chosen for `kind`, unless the files are being converted.
    fn change(&mut self, kind: Kind, set: impl FnOnce(&mut Choice)) {
        if !self.running() {
            set(self.saved.choices.of_mut(kind));
            self.recount();
        }
    }

    pub fn set_destination(&mut self, dest: Destination) {
        if self.running() {
            return;
        }
        let chosen = match dest {
            Destination::Beside => None,
            Destination::Folder(folder) => Some(folder),
        };
        let before = std::mem::replace(&mut self.saved.folder, chosen);
        self.asks = false;
        self.checking = None;
        // What was made stays, and is not made again. Beside the originals is no other
        // destination for those that could not be written there.
        if (before.is_some() || self.saved.folder.is_some())
            && let State::Done { unwritten, .. } = &mut self.state
            && !unwritten.is_empty()
        {
            let unwritten = std::mem::take(unwritten);
            self.files.retain(|file| unwritten.contains(&file.path));
            self.keys = self.files.iter().map(|file| file.key.clone()).collect();
            self.state = State::Choosing;
            self.look_again();
            self.recount();
        }
    }

    pub(super) fn stop_looking(&self) {
        let mut inbox = lock(&self.shared.inbox);
        inbox.unread.clear();
        if let Some(stop) = inbox.looking.take() {
            stop.store(true, Ordering::SeqCst);
        }
    }

    /// Reads the files that were still unread when the looking stopped.
    pub(super) fn look_again(&mut self) {
        self.take_read();
        let unread = self.files.iter().filter(|file| file.read.is_none());
        lock(&self.shared.inbox)
            .unread
            .extend(unread.map(|file| (file.id, file.path.clone(), file.kind)));
        look(&self.shared);
    }

    /// Keeps what the reader has found and counts what those files lose.
    pub(super) fn take_read(&mut self) {
        let read = std::mem::take(&mut lock(&self.shared.inbox).read);
        let chosen = self.chosen();
        for (id, facts) in read {
            // A file that is no longer listed has none. One that was being read when the looking
            // stopped and started again is read twice, and counted once.
            if let Ok(at) = self.files.binary_search_by_key(&id, |file| file.id)
                && self.files[at].read.is_none()
            {
                self.files[at].read = Some(facts);
                count(
                    (&mut self.warnings, &mut self.copied),
                    &self.files[at],
                    &chosen,
                    self.open.as_ref(),
                );
            }
        }
    }

    /// Counts the losses again, after a change of choice or of the list. No file is read.
    pub(super) fn recount(&mut self) {
        self.take_read();
        self.warnings.clear();
        self.copied = 0;
        let chosen = self.chosen();
        for file in &self.files {
            count(
                (&mut self.warnings, &mut self.copied),
                file,
                &chosen,
                self.open.as_ref(),
            );
        }
    }

    /// What the plans of the panel are made with.
    pub(super) fn chosen(&self) -> Planning {
        Planning {
            choices: self.choices(),
            capabilities: self.capabilities.clone(),
            encoders: self.encoders,
            tools: Arc::clone(&self.shared.tools),
        }
    }

    /// Whether every listed file of `kind` has been read, or could not be.
    pub(super) fn all_read(&self, kind: Kind) -> bool {
        self.files
            .iter()
            .all(|file| file.kind != kind || file.read.is_some())
    }

    /// What each kind of file becomes.
    pub(super) fn choices(&self) -> Choices {
        Choices {
            audio: self.choice(Kind::Audio),
            picture: self.choice(Kind::Picture),
            video: self.choice(Kind::Video),
        }
    }

    pub(super) fn count(&self, kind: Kind) -> usize {
        self.files.iter().filter(|file| file.kind == kind).count()
    }

    pub(super) fn offered(&self, kind: Kind) -> Vec<Format> {
        if kind == Kind::Video && self.encoders.is_none() {
            return Vec::new();
        }
        self.capabilities
            .as_ref()
            .map_or_else(Vec::new, |caps| caps.formats(kind))
    }

    /// The choice for `kind`: what was saved, with the first format offered when this build cannot
    /// write the saved one.
    pub(super) fn choice(&self, kind: Kind) -> Choice {
        let mut choice = self.saved.choices.of(kind);
        let offered = self.offered(kind);
        if let Some(&first) = offered.first()
            && !offered.contains(&choice.format)
        {
            choice.format = first;
        }
        choice
    }

    pub(super) fn destination(&self) -> Destination {
        match &self.saved.folder {
            Some(folder) => Destination::Folder(folder.clone()),
            None => Destination::Beside,
        }
    }

    pub(super) fn can_start(&self) -> bool {
        matches!(self.state, State::Choosing)
            && !self.waiting()
            && KINDS
                .into_iter()
                .any(|kind| self.count(kind) > 0 && !self.offered(kind).is_empty())
    }

    pub(super) fn needs_folder(&self) -> bool {
        self.asks || matches!(&self.state, State::Done { unwritten, .. } if !unwritten.is_empty())
    }
}
