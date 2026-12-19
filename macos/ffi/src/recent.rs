use std::path::Path;
use std::sync::Arc;

use lanterna_core as lc;

use crate::*;

/// One recent file with how far it was watched.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RecentEntry {
    pub path: String,
    pub position: f64,
    pub duration: f64,
    pub opened_at: u64,
}

impl From<&lc::RecentEntry> for RecentEntry {
    fn from(e: &lc::RecentEntry) -> Self {
        RecentEntry {
            path: path_string(&e.path),
            position: e.position,
            duration: e.duration,
            opened_at: e.opened_at,
        }
    }
}

/// The list of recently opened files (`recent.json` in the data folder). Calls may block on slow disks
/// or network paths: use them off the main thread.
#[derive(uniffi::Object)]
pub struct RecentHistory {
    list: std::sync::Mutex<lc::RecentList>,
}

impl RecentHistory {
    fn locked(&self) -> std::sync::MutexGuard<'_, lc::RecentList> {
        crate::sync::lock_unpoisoned(&self.list)
    }
}

#[uniffi::export]
impl RecentHistory {
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Arc<RecentHistory> {
        Arc::new(RecentHistory {
            list: std::sync::Mutex::new(lc::RecentList::load(Path::new(&data_dir))),
        })
    }

    /// The files, newest first, without those that do not exist right now (they stay in the saved
    /// list: a drive that is away may come back).
    pub fn entries(&self) -> Vec<RecentEntry> {
        self.locked()
            .existing_entries()
            .iter()
            .map(Into::into)
            .collect()
    }

    /// Records a file with its position and duration (seconds) and saves the list.
    pub fn touch(&self, path: String, position: f64, duration: f64) -> Res<()> {
        let mut list = self.locked();
        list.touch(Path::new(&path), position, duration);
        Ok(list.save()?)
    }

    /// Forgets every file and saves the empty list.
    pub fn clear(&self) -> Res<()> {
        let mut list = self.locked();
        list.clear();
        Ok(list.save()?)
    }
}
