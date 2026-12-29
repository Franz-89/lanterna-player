//! What is in the list: the files added, listed from folders and dropped, their folders resolved, and
//! those that are open in the application.

use super::*;

/// What the player has open, as [`Session::set_open_file`] was last told.
pub(super) struct Open {
    /// Its files, as the player names them.
    pub(super) paths: Vec<PathBuf>,
    /// The stream of the sound track being heard.
    pub(super) stream: i64,
    /// What makes them the same as a listed file: by the names of their folders, and by the
    /// resolved ones as those come.
    pub(super) keys: HashSet<OsString>,
    /// The folders not resolved yet, with the files of each.
    pub(super) waits: HashMap<PathBuf, Vec<PathBuf>>,
    /// The folders asked about last, and what waits for their names; nothing once they are all
    /// resolved, or when no other was in time.
    pub(super) asked: HashSet<PathBuf>,
    pub(super) call: Option<Call<PathBuf>>,
}

impl Open {
    pub(super) fn holds(&self, file: &Entry) -> bool {
        self.paths.contains(&file.path) || self.keys.contains(&file.key)
    }

    /// The folders not resolved yet of the open files that a listed one may be: one not known to
    /// be open that has the name of an open file, case ignored as the system does.
    pub(super) fn wanted(&self, files: &[Entry]) -> HashSet<PathBuf> {
        if self.waits.is_empty() {
            return HashSet::new();
        }
        let name = |path: &Path| key(Path::new(""), path);
        let names: HashSet<OsString> = files
            .iter()
            .filter(|file| !self.holds(file))
            .map(|file| name(&file.path))
            .collect();
        self.waits
            .iter()
            .filter(|(_, paths)| paths.iter().any(|path| names.contains(&name(path))))
            .map(|(folder, _)| folder.clone())
            .collect()
    }
}

/// The open files `paths`, known by the names of their folders.
pub(super) fn opened(paths: Vec<PathBuf>, stream: i64) -> Open {
    let mut keys = HashSet::new();
    let mut waits: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for path in &paths {
        let parent = as_named(folder(path));
        keys.insert(key(&parent, path));
        waits.entry(parent).or_default().push(path.clone());
    }
    Open {
        paths,
        stream,
        keys,
        waits,
        asked: HashSet::new(),
        call: None,
    }
}

/// The folders of the files of one [`Session::add`], under way of being resolved.
pub(super) struct Resolving {
    /// The files that wait for each folder, by the name they were added with.
    pub(super) files: HashMap<PathBuf, Vec<(u64, PathBuf)>>,
    pub(super) call: Call<PathBuf>,
}

/// Whether the name alone says that `path` is never converted: one of no kind Lanterna knows may
/// be a folder's.
pub(super) fn never_converted(path: &Path) -> bool {
    is_address(path)
        || kind_of_path(path).is_some_and(|kind| !converted(kind))
        || lower_extension(path).is_some_and(|e| SUBTITLE_EXTENSIONS.contains(&e.as_str()))
}

impl Session {
    /// Lists the files at `paths`, unless a batch is running. After the end of one they make a
    /// new list.
    pub fn add(&mut self, paths: &[PathBuf]) -> Added {
        let mut added = Added::default();
        if self.running() {
            return added;
        }
        let accepted: Vec<(PathBuf, Kind)> = paths
            .iter()
            .filter_map(|path| Some(path).zip(convertible(path).filter(|_| !is_address(path))))
            // The second file of a camera's pair stands for the first one.
            .map(|(path, kind)| (insta360::primary_of(path), kind))
            .collect();
        added.refused = paths.len() - accepted.len();
        if accepted.is_empty() {
            return added;
        }
        let mut folders = HashMap::new();
        let accepted: Vec<(PathBuf, Kind, PathBuf, OsString)> = accepted
            .into_iter()
            .map(|(path, kind)| {
                // By the name of the folder, until it is resolved.
                let parent = folders
                    .entry(folder(&path).to_path_buf())
                    .or_insert_with_key(|parent| as_named(parent))
                    .clone();
                let key = key(&parent, &path);
                (path, kind, parent, key)
            })
            .collect();
        // By the path it was listed with too: its key may be of another name of the folder.
        let named = self.listed_paths();
        if accepted
            .iter()
            .all(|(path, _, _, key)| named.contains(path) || self.keys.contains(key))
        {
            return added;
        }
        self.leave_done();
        self.seeded = false;
        self.checking = None;
        let named = self.listed_paths();
        let mut listed: HashMap<PathBuf, Vec<(u64, PathBuf)>> = HashMap::new();
        for (path, kind, parent, key) in accepted {
            if !named.contains(&path) && self.list_file(path.clone(), kind, key) {
                let file = (self.next_id - 1, path.clone());
                listed.entry(parent).or_default().push(file);
                added.new += 1;
            }
        }
        self.resolve(listed);
        self.ask_open();
        look(&self.shared);
        added
    }

    /// Has the folders of the files just listed resolved.
    pub(super) fn resolve(&mut self, files: HashMap<PathBuf, Vec<(u64, PathBuf)>>) {
        if files.is_empty() {
            return;
        }
        if let Some(call) = self.ask_resolved(files.keys().cloned().collect()) {
            self.resolving.push(Resolving { files, call });
        }
    }

    /// Asks the resolved names of `folders`, on other threads.
    pub(super) fn ask_resolved(&self, folders: Vec<PathBuf>) -> Option<Call<PathBuf>> {
        let writer = Arc::clone(&self.writer);
        reading::ask(
            "convert paths",
            &self.shared,
            folders,
            (self.patience, self.resolve_limit),
            move |folder| writer.resolve(folder),
        )
    }

    /// Takes in the folders resolved; those without an answer in time are forgotten.
    pub(super) fn take_resolved(&mut self) {
        let mut resolving = std::mem::take(&mut self.resolving);
        let mut renamed = false;
        for waiting in &mut resolving {
            for (named, real) in waiting.call.take() {
                if let Some(files) = waiting.files.remove(&named) {
                    renamed |= self.rekey(files, &real);
                }
            }
        }
        resolving.retain(|waiting| !waiting.files.is_empty() && !self.late(&waiting.call));
        self.resolving = resolving;
        // A file may now be one of those that are open, or be gone.
        if renamed {
            self.recount();
        }
    }

    /// Takes in the folders resolved of the open files.
    pub(super) fn take_open(&mut self) {
        let Some(open) = &mut self.open else {
            return;
        };
        let Some(call) = &open.call else {
            return;
        };
        let mut found = false;
        for (named, real) in call.take() {
            for path in open.waits.remove(&named).unwrap_or_default() {
                found |= open.keys.insert(key(&real, &path));
            }
        }
        let answered = open.asked.iter().all(|f| !open.waits.contains_key(f));
        if answered || call.late(self.patience, self.resolve_limit) {
            open.call = None;
        }
        if found {
            self.recount();
        }
    }

    /// Lists, once they are found, the files of `folder` whose kind is already in the list; of
    /// every kind when it holds none of those, or the list is empty. Subfolders are not entered.
    pub fn add_folder(&mut self, folder: &Path) {
        if self.running() || is_address(folder) {
            return;
        }
        self.list_folders(vec![folder.to_path_buf()]);
    }

    /// Lists the folders among `paths` on another thread. Nothing changes until files are
    /// found.
    pub(super) fn list_folders(&mut self, paths: Vec<PathBuf>) {
        let done = matches!(self.state, State::Done { .. });
        let kinds: Vec<Kind> = KINDS
            .into_iter()
            .filter(|&kind| !done && self.count(kind) > 0)
            .collect();
        let (shared, list) = (Arc::clone(&self.shared), self.list);
        let listing = spawn("convert folder", move || {
            let files = paths
                .iter()
                .filter(|path| path.is_dir())
                .flat_map(|folder| reading::scan(folder, &kinds))
                .collect();
            lock(&shared.inbox).scans.push(Scan { list, files });
            shared.wake();
        });
        self.scanning += usize::from(listing);
    }

    /// Whether dropping `paths` on the panel would do anything, as far as their names tell: no
    /// disk is asked.
    pub fn takes(&self, paths: &[PathBuf]) -> bool {
        !self.running() && paths.iter().any(|path| !never_converted(path))
    }

    /// What was dropped on the panel: folders are listed as by [`Session::add_folder`], after
    /// the files, so that the kinds dropped beside them decide; the rest goes to [`Session::add`].
    pub fn drop_paths(&mut self, paths: &[PathBuf]) -> Added {
        if self.running() {
            return Added::default();
        }
        let (never, others): (Vec<PathBuf>, Vec<PathBuf>) = paths
            .iter()
            .cloned()
            .partition(|path| never_converted(path));
        // A path with no kind of its own may be a folder, which only the disk can tell.
        let (files, others): (Vec<PathBuf>, Vec<PathBuf>) = others
            .into_iter()
            .partition(|path| convertible(path).is_some());
        let mut added = self.add(&files);
        added.refused += never.len();
        if !others.is_empty() {
            self.list_folders(others);
        }
        added
    }

    /// Which files the player has open (every part of a split recording), with the `ffmpeg`
    /// stream of the sound track being heard, as [`crate::Player::heard_audio`] tells them;
    /// `None` when nothing is open. Of those files, converted for their sound, that track is taken
    /// rather than the default one. It stands until the next call: make one right before
    /// [`Session::start`], as the person may have changed the track since the file was added.
    ///
    /// A listed file is one of them by the name it was listed with, or by its folder: only a
    /// listed file with the name of an open one can be that by another name of its folder, and
    /// only then is the folder of the open one resolved, as those of the files added are, away
    /// from this thread. One given up is asked again by [`Session::start`].
    pub fn set_open_file(&mut self, open: Option<(Vec<PathBuf>, Option<i64>)>) {
        let open = open.and_then(|(mut paths, stream)| {
            paths.retain(|path| !is_address(path));
            Some((paths, stream?))
        });
        let Some((paths, stream)) = open else {
            if self.open.take().is_some() {
                self.recount();
            }
            return;
        };
        match &mut self.open {
            Some(open) if open.paths == paths => {
                if std::mem::replace(&mut open.stream, stream) == stream {
                    return;
                }
            }
            _ => {
                self.open = Some(opened(paths, stream));
                self.ask_open();
            }
        }
        self.recount();
    }

    /// Has the folders of the open files resolved that a listed file may be in, unless they are
    /// being asked about and may still answer in time.
    pub(super) fn ask_open(&mut self) {
        let Some(open) = &self.open else {
            return;
        };
        let wanted = open.wanted(&self.files);
        let under_way = open.call.as_ref().is_some_and(|call| !self.late(call));
        if wanted.is_empty() || under_way && wanted.is_subset(&open.asked) {
            return;
        }
        let call = self.ask_resolved(wanted.iter().cloned().collect());
        if let Some(open) = &mut self.open {
            open.asked = wanted;
            open.call = call;
        }
    }

    /// Names `files` by the resolved name of their folder, `real`, and drops those that turn out
    /// to be listed already. Whether any changed.
    pub(super) fn rekey(&mut self, files: Vec<(u64, PathBuf)>, real: &Path) -> bool {
        let mut changed = false;
        for (id, path) in files {
            let Ok(at) = self.files.binary_search_by_key(&id, |file| file.id) else {
                continue;
            };
            let key = key(real, &path);
            if self.files[at].key == key {
                continue;
            }
            changed = true;
            self.keys.remove(&self.files[at].key);
            if self.keys.insert(key.clone()) {
                self.files[at].key = key;
            } else {
                self.files.remove(at);
            }
        }
        changed
    }

    /// Whether Convert no longer waits for these folders to be resolved.
    pub(super) fn late(&self, call: &Call<PathBuf>) -> bool {
        call.late(self.patience, self.resolve_limit)
    }

    pub(super) fn listed_paths(&self) -> HashSet<PathBuf> {
        self.files.iter().map(|file| file.path.clone()).collect()
    }

    /// Whether the file was not already listed.
    pub(super) fn list_file(&mut self, path: PathBuf, kind: Kind, key: OsString) -> bool {
        if !self.keys.insert(key.clone()) {
            return false;
        }
        let id = self.next_id;
        self.next_id += 1;
        lock(&self.shared.inbox)
            .unread
            .push_back((id, path.clone(), kind));
        self.files.push(Entry {
            id,
            path,
            key,
            kind,
            read: None,
        });
        // Not for the others, which may be thousands.
        if kind == Kind::Video {
            self.ask_encoders();
        }
        true
    }
}
