//! The generation in progress, the audio it is made from and the track it feeds.

use super::*;

/// A generation in progress.
#[derive(Debug)]
pub(super) struct Generation {
    pub session: u64,
    pub audio_index: u32,
    pub phase: Phase,
    pub percent: u8,
    /// How its next text is selected.
    pub select: Select,
}

impl Controller {
    /// The own audio stream of the file that plays.
    pub(super) fn playing_stream(&self) -> Option<u32> {
        audio_stream_index(&self.media.as_ref()?.tracks, self.now.audio)
    }

    /// Subtitles can be generated: a local video with an audio stream of its own that plays here.
    pub fn can_generate(&self) -> bool {
        self.abilities.recognition
            && !self.loading
            && !self.casting
            && self
                .media
                .as_ref()
                .is_some_and(|m| m.speech && m.local && m.duration > 0.0)
            && self.playing_stream().is_some()
    }

    pub(super) fn start_generation(&mut self, select: Select, a: &mut Actions) {
        let (true, Some(audio_index), Some(media)) =
            (self.can_generate(), self.playing_stream(), &self.media)
        else {
            return;
        };
        if self.deleting != Deleting::No {
            a.push(Action::Notice(Notice::ModelsBusy));
            return;
        }
        let session = self.next_session;
        self.next_session += 1;
        a.push(Action::Work(Work::Generate {
            request: RecognitionRequest {
                session,
                media: PathBuf::from(&media.path),
                duration: media.duration,
                audio_index,
                choice: self.settings.speech_model,
                turbo_rtf: self.settings.speech_turbo_rtf,
                language: self.settings.speech_language.clone(),
                max_line: None,
            },
            save_next_to_video: self.settings.save_subtitles_next_to_video,
        }));
        a.push(Action::Notice(Notice::GenerationStarting));
        self.generation = Some(Generation {
            session,
            audio_index,
            phase: Phase::Preparing,
            percent: 0,
            select,
        });
    }

    /// Ends the generation. `told`: the user stopped it and is told so.
    pub(super) fn stop_generation(&mut self, told: bool, a: &mut Actions) {
        let Some(run) = self.generation.take() else {
            return;
        };
        a.push(Action::Work(Work::StopGeneration));
        if told {
            a.push(Action::Notice(match run.phase {
                Phase::Downloading(_) => Notice::DownloadCancelled,
                _ => Notice::GenerationStopped,
            }));
        }
    }

    pub(super) fn stop_all(&mut self, a: &mut Actions) {
        self.stop_generation(false, a);
        self.follow = None;
        self.end_translation(false, a);
    }

    /// The viewer switched to another audio stream. Generated subtitles that say what the audio said
    /// move to the new audio: the run starts again on it, and what is saved for it shows at once, also
    /// while the run gets its engine and model ready. Any other subtitles stay, and so does the run
    /// that makes them: nothing is stopped.
    pub(super) fn follow_audio(&mut self, a: &mut Actions) {
        let (Some(aid), Some(media)) = (self.now.audio, &self.media) else {
            return;
        };
        let known = |t: &Track| t.id == aid && t.kind == TrackKind::Audio;
        if !self.playing_here() || self.audio_seen == Some(aid) || !media.tracks.iter().any(known) {
            return;
        }
        self.audio_seen = Some(aid);
        // An external audio file has no stream of the file: the last one stays the one left.
        let Some(now) = audio_stream_index(&media.tracks, Some(aid)) else {
            return;
        };
        let Some(left) = self.stream.replace(now).filter(|left| *left != now) else {
            return;
        };
        let left_language = media
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio && !t.external)
            .nth(left as usize)
            .and_then(|t| t.lang.as_deref());
        // A run that already moved to another stream (a quick second switch) feeds the generated track
        // shown: the subtitles are those of its stream, whatever is on screen until its first text.
        let running = self.generation.as_ref().map(|r| r.audio_index);
        let shown = self.generated.entry();
        let (stream, language) = generated_source(
            running,
            shown.map(|e| e.stream),
            shown.and_then(|e| e.language.as_deref()),
        );
        let follows = follows_audio(
            self.generated.is(self.now.subtitle),
            stream,
            language.as_deref(),
            left,
            left_language,
        );
        if !follows || running == Some(now) || !self.can_generate() {
            return;
        }
        log::info!("speech: the generated subtitles follow the audio from stream {left} to {now}");
        self.stop_generation(false, a);
        self.look_up = true;
        self.start_generation(Select::New, a);
    }

    /// Looks for generated subtitles from before, once the playback is that of the loaded file and its
    /// audio stream is known.
    pub(super) fn look_up_generated(&mut self, a: &mut Actions) {
        let (true, true, Some(media)) = (self.look_up, self.playing_here(), &self.media) else {
            return;
        };
        let Some(audio_index) = self.playing_stream() else {
            return;
        };
        a.push(Action::Work(Work::LookUp(Lookup {
            path: media.path.clone(),
            duration: media.duration,
            file: self.file,
            audio_index,
            spoken: self.settings.speech_language.clone(),
        })));
        self.look_up = false;
        self.looking_up = Some((audio_index, self.settings.speech_language.clone()));
    }

    pub(super) fn show_generated(
        &mut self,
        srt: PathBuf,
        entry: Generated,
        select: Select,
        a: &mut Actions,
    ) {
        if let Some(files) = self.generated.show(srt, entry, select, self.loading) {
            self.swap_generated(files, a);
        }
    }

    pub(super) fn swap_generated(&self, files: SwapFiles, a: &mut Actions) {
        let language = self.generated.latest().and_then(|e| e.language.clone());
        a.push(self.swap(TrackTitle::Generated(language), files, None));
    }

    pub(super) fn swap(
        &self,
        title: TrackTitle,
        files: SwapFiles,
        unless: Option<UserChose>,
    ) -> Action {
        Action::Player(PlayerWork::Swap {
            file: self.file,
            title,
            remove: files.remove,
            add: files.add,
            select: files.select,
            unless,
        })
    }

    pub(super) fn generation_phase(&mut self, phase: Phase, a: &mut Actions) {
        let Some(run) = self.generation.as_mut() else {
            return;
        };
        let was_generating = matches!(run.phase, Phase::Generating | Phase::Waiting);
        let begins = phase == Phase::Generating && !was_generating;
        run.phase = phase;
        // The percent of a download that is over is not the one of the text.
        if matches!(phase, Phase::Preparing | Phase::Downloading(_))
            || (begins && run.percent == 100)
        {
            run.percent = 0;
        }
        if begins {
            a.push(Action::Notice(Notice::GenerationStarting));
        }
    }
}
