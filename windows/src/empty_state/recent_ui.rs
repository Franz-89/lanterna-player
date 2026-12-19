//! Recent history lives on a worker because even normalizing a path may touch a network drive.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use lanterna_core::{MediaInfo, PlaybackState, RecentEntry, RecentList};

use crate::app::{App, WM_RECENT_THUMBS};
use crate::controls::osd::Osd;

use crate::video::engine::{CoreEvent, Events};
use crate::empty_state::empty::{CONTINUE_LIMIT, is_finished, resume_position};
use crate::controls::thumb::{ThumbRequest, ThumbResult, ThumbWorker};
use crate::draw::widgets::WidgetId;

enum Request {
    Refresh(u64),
    Touch(Progress, u64),
    Clear(u64),
    Stop,
}

#[derive(Clone)]
struct Progress {
    path: PathBuf,
    position: f64,
    duration: f64,
    /// A resume seek is still to be applied: positions below this point are not progress yet.
    resume_to: Option<f64>,
}

/// How often the list is saved while a file plays, so a crash does not lose the session.
const SAVE_EVERY: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(crate) struct History {
    pub entries: Vec<RecentEntry>,
    generation: u64,
    worker: Option<Sender<Request>>,
    progress: Option<Progress>,
    pending_first_touch: bool,
    resume: Option<(PathBuf, f64)>,
    thumbs: Option<ThumbWorker>,
    /// The state's path and whether it is the tracked file (compared once per distinct path).
    state_path: Option<(String, bool)>,
    last_save: Option<Instant>,
}

fn start_history(dir: PathBuf, events: Arc<Events>) -> Option<Sender<Request>> {
    let (tx, rx) = mpsc::channel();
    let worker = std::thread::Builder::new().name("lanterna-recent".into()).spawn(move || {
        let mut list = RecentList::load(&dir);
        while let Ok(request) = rx.recv() {
            let (generation, changed) = match request {
                Request::Refresh(generation) => {
                    let before = list.entries().len();
                    let after = list.entries_existing().len();
                    (generation, before != after)
                }
                Request::Touch(progress, generation) => {
                    let path = std::path::absolute(&progress.path).unwrap_or(progress.path);
                    list.touch(&path, progress.position, progress.duration);
                    list.entries_existing();
                    (generation, true)
                }
                Request::Clear(generation) => {
                    list.clear();
                    (generation, true)
                }
                Request::Stop => break,
            };
            if changed && let Err(e) = list.save() {
                log::warn!("cannot save recent files: {e}");
            }
            events.push(CoreEvent::Recent { generation, entries: list.entries().to_vec() });
        }
        events.push(CoreEvent::RecentStopped);
    });
    match worker {
        Ok(_) => Some(tx),
        Err(e) => {
            log::warn!("cannot start recent-files thread: {e}");
            None
        }
    }
}

/// The rows of Continue watching: unfinished files, newest first. Finished ones stay in Open recent.
fn continue_entries(entries: &[RecentEntry]) -> Vec<RecentEntry> {
    entries.iter().filter(|e| !is_finished(e)).take(CONTINUE_LIMIT).cloned().collect()
}

impl App {
    fn send_recent(&mut self, request: Request) {
        if self.opts.measure {
            return;
        }
        if self.recent.worker.is_none() {
            self.recent.worker = start_history(self.data_dir.clone(), Arc::clone(&self.events));
        }
        if let Some(tx) = &self.recent.worker {
            let _ = tx.send(request);
        }
    }

    pub(crate) fn refresh_recent(&mut self) {
        if self.settings.remember_recent && !self.shutting_down {
            self.send_recent(Request::Refresh(self.recent.generation));
        }
    }

    pub(crate) fn clear_recent(&mut self) {
        self.recent.generation = self.recent.generation.wrapping_add(1);
        self.recent.progress = None;
        self.on_recent(self.recent.generation, Vec::new());
        self.send_recent(Request::Clear(self.recent.generation));
    }

    pub(crate) fn on_recent(&mut self, generation: u64, entries: Vec<RecentEntry>) {
        if self.shutting_down || generation != self.recent.generation || self.recent.entries == entries {
            return;
        }
        let entries = if self.settings.remember_recent { entries } else { Vec::new() };
        let old_paths = continue_entries(&self.recent.entries).into_iter().map(|e| e.path);
        let new_paths = continue_entries(&entries).into_iter().map(|e| e.path);
        let paths_changed = old_paths.ne(new_paths);
        if paths_changed {
            if matches!(self.focus, Some(WidgetId::Recent(_))) {
                self.focus_clear();
            }
            if matches!(self.pressed, Some(WidgetId::Recent(_))) {
                self.on_capture_lost();
            }
            if matches!(self.hover, Some(WidgetId::Recent(_))) {
                self.set_hover(None);
            }
        }
        self.recent.entries = entries;
        if self.empty_visible() {
            self.sync_recent_view();
        }
    }

    pub(crate) fn sync_recent_view(&mut self) {
        let entries = continue_entries(&self.recent.entries);
        let Some(ui) = self.ui.as_mut() else { return };
        let request = ui.set_recent(&entries);
        self.dirty_empty = true;
        self.needs_commit = true;
        if !request.is_empty() {
            // One worker renders the rows one after the other; it is dropped as soon as a file opens.
            self.recent.thumbs.get_or_insert_with(|| {
                ThumbWorker::spawn(self.libmpv.clone(), self.thumb_dir.clone(), self.hwnd, WM_RECENT_THUMBS)
            }).request(ThumbRequest::Recent(request));
        }
    }

    pub fn on_recent_thumbs(&mut self) {
        if let Some(ThumbResult::Recent(images)) = self.recent.thumbs.as_ref().and_then(ThumbWorker::take_result)
            && let Some(ui) = self.ui.as_mut()
        {
            ui.set_recent_images(images);
            self.dirty_empty = true;
            self.flush();
        }
    }

    /// Drops the thumbnail worker (and its libmpv): nothing on the start screen needs it once a file opens.
    pub(crate) fn stop_recent_thumbs(&mut self) {
        if let Some(worker) = self.recent.thumbs.take() {
            worker.cancel();
        }
    }

    /// Whether the state belongs to the tracked file: plain equality first, then the list's own
    /// (canonical, case-insensitive) comparison, done once per distinct path.
    fn is_tracked_file(&mut self, state_path: &str) -> bool {
        let Some(progress) = &self.recent.progress else { return false };
        if Path::new(state_path) == progress.path {
            return true;
        }
        if let Some((known, same)) = &self.recent.state_path && known == state_path {
            return *same;
        }
        let same = lanterna_core::same_recent_file(Path::new(state_path), &progress.path);
        self.recent.state_path = Some((state_path.to_owned(), same));
        same
    }

    pub(crate) fn track_recent_progress(&mut self, state: &PlaybackState) {
        let Some(path) = state.path.as_deref() else { return };
        if !self.is_tracked_file(path) {
            return;
        }
        let Some(progress) = &mut self.recent.progress else { return };
        if state.duration > 0.0 {
            progress.duration = state.duration;
        }
        if state.eof_reached {
            progress.position = progress.duration;
            progress.resume_to = None;
        } else if let Some(target) = progress.resume_to {
            // The resume seek is not applied yet: keep the saved position until playback passes it.
            if state.position >= target - 2.0 {
                progress.resume_to = None;
                progress.position = state.position;
            }
        } else {
            progress.position = state.position;
        }
        let due = self.recent.last_save.is_some_and(|t| t.elapsed() >= SAVE_EVERY);
        if due && !state.paused && self.settings.remember_recent && let Some(progress) = self.recent.progress.clone() {
            self.recent.last_save = Some(Instant::now());
            self.send_recent(Request::Touch(progress, self.recent.generation));
        }
    }

    /// The user seeked: from here on the playback position is real progress.
    pub(crate) fn recent_user_seeked(&mut self) {
        if let Some(progress) = &mut self.recent.progress {
            progress.resume_to = None;
        }
    }

    pub(crate) fn record_recent_progress(&mut self) {
        self.recent.pending_first_touch = false;
        self.recent.last_save = None;
        self.recent.state_path = None;
        if self.settings.remember_recent && let Some(progress) = self.recent.progress.take() {
            self.send_recent(Request::Touch(progress, self.recent.generation));
        }
    }

    pub(crate) fn recent_loaded(&mut self, info: &MediaInfo) {
        self.stop_recent_thumbs();
        self.record_recent_progress();
        let path = PathBuf::from(&info.path);
        let manual_resume = self.recent.resume.take().filter(|(p, _)| p == &path).map(|(_, pos)| pos);
        if info.resume_position.is_none() && let Some(pos) = manual_resume.filter(|pos| *pos < info.duration) {
            self.engine.run("continue watching", move |p| p.seek_absolute(pos));
            self.osd(Osd::Resume(pos));
        }
        if self.settings.remember_recent && !self.opts.measure && !path.as_os_str().is_empty() {
            let resume = info.resume_position.or(manual_resume);
            let progress = Progress { path, position: resume.unwrap_or(0.0), duration: info.duration, resume_to: resume.filter(|p| *p > 0.0) };
            self.recent.last_save = Some(Instant::now());
            self.recent.pending_first_touch = true;
            self.recent.progress = Some(progress);
            if !self.opts.starts_with_media || crate::platform::timing::first_frame_done() {
                self.touch_first_recent();
            }
        }
    }

    pub(crate) fn touch_first_recent(&mut self) {
        if std::mem::take(&mut self.recent.pending_first_touch) && let Some(progress) = self.recent.progress.clone() {
            self.send_recent(Request::Touch(progress, self.recent.generation));
        }
    }

    pub(crate) fn open_recent(&mut self, index: usize) {
        if self.empty_visible() && let Some(entry) = continue_entries(&self.recent.entries).get(index) {
            let path = entry.path.clone();
            let resume = resume_position(entry);
            self.open_path(path.clone());
            self.recent.resume = resume.map(|pos| (path, pos));
        }
    }

    pub(crate) fn cancel_recent_resume(&mut self) {
        self.recent.resume = None;
    }

    pub(crate) fn stop_recent(&mut self) -> bool {
        if let Some(player) = self.engine.player() {
            self.track_recent_progress(&player.state());
        }
        self.record_recent_progress();
        self.stop_recent_thumbs();
        self.recent.worker.take().is_some_and(|tx| tx.send(Request::Stop).is_ok())
    }
}
