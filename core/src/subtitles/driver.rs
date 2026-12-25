//! Carries out what the [`super::controller`] asks for that needs no window: the runs and the threads
//! that look at the disk and the hardware, through the [`Runner`], and the commands for the player,
//! which the application only queues. Everything is answered with an event through the application's
//! [`Platform::send`], also when a thread cannot start, so the controller never waits for an answer that
//! does not come.

use std::path::Path;
use std::sync::Arc;

use super::controller::{PlayerWork, TrackTitle, Work};
use super::source::resolve_track_source;
use crate::Player;
use crate::speech::events::file_session;
use crate::speech::platform::Platform;
use crate::speech::run::{Dirs, SpeechEvent, TranslateEvent};
use crate::speech::runner::{Runner, look_up_translation};

pub struct Driver<P: Platform> {
    runner: Runner<P>,
}

impl<P: Platform> Driver<P> {
    pub fn new(platform: Arc<P>, dirs: Dirs) -> Driver<P> {
        Driver {
            runner: Runner::new(platform, dirs),
        }
    }

    pub fn runner(&mut self) -> &mut Runner<P> {
        &mut self.runner
    }

    pub fn dirs(&self) -> &Dirs {
        self.runner.dirs()
    }

    /// The playback moved: the runs work ahead of it.
    pub fn moved_to(&self, position: f64) {
        self.runner.moved_to(position);
    }

    /// Does `work`, or starts the thread that does it. Never blocks.
    pub fn work(&mut self, work: Work) {
        match work {
            Work::Generate {
                request,
                save_next_to_video,
            } => self
                .runner
                .recognise(request, super::caller(save_next_to_video)),
            Work::Translate {
                request,
                save_next_to_video,
            } => self
                .runner
                .translate(request, super::caller(save_next_to_video)),
            Work::StopGeneration => self.runner.stop_recognition(),
            Work::StopTranslation => self.runner.stop_translation(),
            Work::DeleteModels => self.runner.delete_models(),
            Work::LookUp(lookup) => self.runner.look_up(lookup),
            Work::LookUpTranslation(lookup) => self.runner.look_up_translation(lookup),
            Work::ReadHardware => self.runner.read_hardware(),
            Work::ProbeEngine {
                request,
                choice,
                verdicts,
            } => self.runner.probe_engine(request, choice, verdicts),
        }
    }

    /// A command for the queue of the player.
    pub fn job(&self, work: PlayerWork) -> PlayerJob<P> {
        PlayerJob {
            platform: Arc::clone(self.runner.platform()),
            subtitles: self.runner.dirs().subtitles.clone(),
            work: Some(work),
        }
    }
}

/// A command for the player. The application runs it where its player commands run, in order; one that
/// is dropped instead is answered all the same.
pub struct PlayerJob<P: Platform> {
    platform: Arc<P>,
    subtitles: std::path::PathBuf,
    work: Option<PlayerWork>,
}

impl<P: Platform> PlayerJob<P> {
    /// Runs the command. `title` words the one of [`PlayerWork::title`].
    pub fn run(mut self, player: &Player, title: &str) {
        let Some(work) = self.work.take() else {
            return;
        };
        match work {
            PlayerWork::Swap { file, .. }
            | PlayerWork::FindSource { file, .. }
            | PlayerWork::FindSaved { file, .. }
                if file != file_session() =>
            {
                // Another file was asked for since: an answer would not count.
            }
            // The player went to another file by itself, and will say so: the number of the track is
            // one of that file.
            PlayerWork::FindSource { path, .. } if !player.plays(&path) => {}
            PlayerWork::FindSaved { lookup, .. } if !player.plays(&lookup.path) => {}
            PlayerWork::Swap {
                file,
                title: what,
                remove,
                add,
                select,
                unless,
            } => {
                let text = |p: &Path| p.to_string_lossy().into_owned();
                let add = text(&add);
                let mut gone: Vec<String> = remove.iter().map(|p| text(p)).collect();
                gone.push(add.clone());
                let select = select && !unless.is_some_and(|chose| chose.get());
                let added = player.replace_external_subtitle(&gone, &add, title, select);
                if let Err(e) = &added {
                    log::warn!("speech: cannot add the subtitles: {e}");
                }
                self.platform
                    .send(added_event(&what, file, added.ok().flatten()));
            }
            PlayerWork::FindSource {
                file,
                session,
                track,
                ..
            } => {
                let source = resolve_track_source(player, track);
                self.platform
                    .send(SpeechEvent::Translate(TranslateEvent::Source {
                        session,
                        file,
                        source,
                    }));
            }
            PlayerWork::FindSaved {
                track, mut lookup, ..
            } => match resolve_track_source(player, track) {
                Ok((_, tag)) => {
                    lookup.source_tag = tag;
                    look_up_translation(&self.platform, self.subtitles.clone(), lookup);
                }
                Err(_) => {
                    // A track that cannot be read has no translation either.
                    self.platform
                        .send(SpeechEvent::Translate(TranslateEvent::Cached {
                            request: lookup.request,
                            target: lookup.target,
                            srt: None,
                            complete: false,
                        }));
                }
            },
            PlayerWork::ShowSubtitles(visible) => {
                if let Err(e) = player.set_subtitle_visibility(visible) {
                    log::warn!("translate: cannot change the subtitle visibility: {e}");
                }
            }
        }
    }
}

impl<P: Platform> Drop for PlayerJob<P> {
    fn drop(&mut self) {
        let answer = match self.work.take() {
            None | Some(PlayerWork::ShowSubtitles(_)) => return,
            Some(PlayerWork::Swap { file, title, .. }) => added_event(&title, file, None),
            Some(PlayerWork::FindSource { file, session, .. }) => {
                SpeechEvent::Translate(TranslateEvent::Source {
                    session,
                    file,
                    source: Err("the player dropped the command".into()),
                })
            }
            Some(PlayerWork::FindSaved { lookup, .. }) => {
                SpeechEvent::Translate(TranslateEvent::LookupAbandoned {
                    request: lookup.request,
                })
            }
        };
        self.platform.send(answer);
    }
}

fn added_event(title: &TrackTitle, file: u64, id: Option<i64>) -> SpeechEvent {
    match title {
        TrackTitle::Generated(_) => SpeechEvent::TrackAdded { file, id },
        TrackTitle::Translated(_) => {
            SpeechEvent::Translate(TranslateEvent::TrackAdded { file, id })
        }
    }
}

#[cfg(test)]
mod tests;
