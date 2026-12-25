//! Starting and ending a cast, and carrying out what the core's cast mode asks of the window.

use super::*;

impl Inner {
    // ------------------------------------------------------------------ starting

    /// The state a cast starts from. A file that has just loaded for the TV is told here before its own
    /// state, so that one is read from the player.
    fn cast_state(&self) -> lanterna_core::PlaybackState {
        let follows = self.cast.borrow().mode.tv_for_next().is_some();
        let player = self.controller.player().filter(|_| follows);
        player.map_or_else(|| self.controller.state(), |p| p.state())
    }

    fn cast_prefs(&self) -> CastPrefs {
        let st = self.cast_state();
        CastPrefs {
            quality: self.controller.settings().cast_quality,
            audio_track: st.audio_track,
            sub_track: st.subtitle_track,
            keep_sub_style: self.cast.borrow().keep_sub_style,
        }
    }

    /// What to cast to the TV `device_id`: the open file, from where it is.
    fn cast_request(&self, device_id: u64) -> Option<Request> {
        let device = self.cast.borrow().mode.tvs.device(device_id).cloned()?;
        let info = self.controller.media()?;
        let st = self.cast_state();
        let player = self.controller.player();
        Some(Request {
            device,
            path: PathBuf::from(&info.path),
            title: window::window_title(&info, self.profile()),
            player: player.map(|p| p as Arc<dyn LocalPlayer>),
            ffmpeg: cast::find_ffmpeg(),
            prefs: self.cast_prefs(),
            local: Local {
                position: st.position,
                duration: st.duration,
                // The state holds the user's volume, never the faded output.
                volume: st.volume,
                paused: st.paused,
            },
            lan: Arc::clone(&self.remote.borrow().lan),
            preflight: None,
        })
    }

    pub(crate) fn start_cast(self: &Rc<Self>, device_id: u64) {
        if !self.s.borrow().wanted || self.playing_address() {
            return;
        }
        if self.leave_editor_for(move |i| i.start_cast(device_id)) {
            return;
        }
        let Some(request) = self.cast_request(device_id) else {
            return;
        };
        let started = self.cast.borrow_mut().mode.start(request);
        let Some(outcome) = started else {
            return;
        };
        self.cancel_subtitle_sync(false);
        self.intro_closed();
        self.end_countdown_cancelled("a cast started");
        self.restore_volume();
        // Casting and the speech work compete for the same disk, ffmpeg and graphics card: whatever
        // generates or translates subtitles stops (with its servers) and does not come back by itself.
        self.speech_tell(crate::speech::Input::StopAll);
        let sleep = SleepGuard::new(
            self.window.application(),
            Some(self.window.upcast_ref::<gtk::Window>()),
            crate::i18n::text(crate::i18n::Key::InhibitCasting),
        );
        self.cast.borrow_mut().sleep = Some(sleep);
        self.convert_playing();
        let session = self.cast.borrow().mode.session_id();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(TICK, move || match weak.upgrade() {
            Some(i) => i.on_cast_tick(session),
            None => glib::ControlFlow::Break,
        });
        self.carry_out(outcome);
        self.show_controls();
        self.refresh_cast_menus();
    }

    // ------------------------------------------------------------------ while casting

    /// Another file is being opened here (or is loading).
    fn cast_file_is_going(&self) -> bool {
        self.s.borrow().loading > 0
    }

    pub(crate) fn on_cast_event(self: &Rc<Self>, event: CastEvent) {
        match event {
            CastEvent::Devices(found, known) => {
                let mut settings = self.controller.settings();
                if settings.cast_known_tvs != known {
                    settings.cast_known_tvs = known;
                    self.controller.update_settings(settings);
                }
                self.cast.borrow_mut().mode.tvs.found(found);
                self.sync_bar();
                self.refresh_cast_menus();
            }
            CastEvent::Session { id, report } => {
                let opening = self.cast_file_is_going();
                let outcome = self.cast.borrow_mut().mode.report(id, report, opening);
                self.carry_out(outcome);
            }
        }
    }

    /// About once a second while casting: hints and stop detection. Ends when the session does.
    fn on_cast_tick(self: &Rc<Self>, session: Option<u64>) -> glib::ControlFlow {
        if session.is_none() || self.cast.borrow().mode.session_id() != session {
            return glib::ControlFlow::Break;
        }
        let opening = self.cast_file_is_going();
        let outcome = self.cast.borrow_mut().mode.tick(opening);
        self.carry_out(outcome);
        glib::ControlFlow::Continue
    }

    /// Hands a command of the user to the cast mode. True when it changed what the window shows.
    pub(super) fn cast_input(self: &Rc<Self>, input: Input) -> bool {
        let outcome = self.cast.borrow_mut().mode.input(input);
        self.carry_out(outcome)
    }

    /// Does what the cast mode asks of the player here and of the screen.
    fn carry_out(self: &Rc<Self>, outcome: Outcome) -> bool {
        for action in outcome.here {
            match action {
                // The picture stays where it is while the TV plays; the file is not unloaded.
                Here::Pause => self.controller.set_paused(true),
                Here::Show(message) => {
                    let (key, severity) = message_text(message);
                    let hold = match message {
                        Message::Notice(Notice::AcceptHint) => theme::OSD_HOLD_LONG,
                        _ => severity.hold(),
                    };
                    self.osd_as(severity, move || i18n::text(key).to_owned(), hold);
                }
                Here::Left(left) => self.cast_left(left),
                Here::PlayNewFile => self.controller.set_paused(false),
            }
        }
        if outcome.changed {
            self.sync_bar();
            // The TV starts or ends, or has moved on.
            self.transcript_surroundings();
            self.transcript_position();
        }
        outcome.changed
    }

    // ------------------------------------------------------------------ ending

    /// The cast mode is over: the player goes on as told.
    fn cast_left(self: &Rc<Self>, left: Left) {
        let (timer, sleep) = {
            let mut c = self.cast.borrow_mut();
            (c.recast_timer.take(), c.sleep.take())
        };
        self.convert_playing();
        if let Some(timer) = timer {
            timer.remove();
        }
        // This gives the computer back its permission to suspend.
        drop(sleep);
        // The file is at the position of the TV already.
        self.controller.set_paused(left.resume.paused());
        if left.message == Some(Message::Ended) && self.cast_goes_on() {
            return;
        }
        if let Some(message) = left.message {
            let (key, severity) = message_text(message);
            // Even a plain one (the video ended) stays long enough to be read.
            let hold = severity.hold().max(theme::OSD_HOLD_LONG);
            self.osd_as(severity, move || i18n::text(key).to_owned(), hold);
        }
        self.refresh_cast_menus();
        // Automatic translation looks at a new file when it has loaded.
        if !matches!(left.resume, Resume::NewFile { .. }) {
            self.speech_surroundings_changed();
        }
        self.schedule_idle();
    }

    /// The file ended on the TV and another one of its selection follows there: it is on its way, and
    /// `cast_next_loaded` casts it.
    pub(crate) fn cast_goes_on(self: &Rc<Self>) -> bool {
        if !self.series_tv_ended() || !self.cast.borrow_mut().mode.next_file_follows() {
            return false;
        }
        log::info!("cast: the file ended, the next one follows");
        self.clear_ab_loop();
        self.begin_loading();
        self.controller.next_in_folder();
        true
    }

    /// The file that has just loaded goes to the TV when it follows the one that ended there.
    pub(crate) fn cast_next_loaded(self: &Rc<Self>) {
        let tv = self.cast.borrow().mode.tv_for_next();
        if let Some(tv) = tv {
            self.start_cast(tv);
            self.cast.borrow_mut().mode.next_file_done();
            self.refresh_cast_menus();
        }
    }

    /// The user asks to stop: playback resumes here from where the TV was, once it is silent.
    pub(crate) fn stop_cast(self: &Rc<Self>) {
        self.cast_input(Input::Stop);
    }

    /// A file finished loading: if it is not the one being cast, the cast is over.
    pub(crate) fn cast_file_loaded(self: &Rc<Self>, path: &str) {
        let outcome = self.cast.borrow_mut().mode.file_loaded(Path::new(path));
        self.carry_out(outcome);
    }

    /// Closing the application: the TV is stopped before the process goes, within a few seconds.
    pub(crate) fn cast_shutdown(&self, session_ending: bool) {
        let limit = if session_ending {
            SESSION_END_WAIT
        } else {
            STOP_WAIT
        };
        let stops = {
            let mut c = self.cast.borrow_mut();
            for timer in [c.search_timer.take(), c.recast_timer.take()]
                .into_iter()
                .flatten()
            {
                timer.remove();
            }
            c.mode.quit();
            c.mode.stops()
        };
        stops.wait(limit);
    }

    // ------------------------------------------------------------------ other tracks

    /// The audio or subtitle track changed: the TV plays the file again from where it is, with the new choice.
    pub(crate) fn cast_tracks_changed(self: &Rc<Self>) {
        if !self.cast_active() {
            return;
        }
        // Restarting the timer on every change: the load happens once, with the latest choices.
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(RECAST_DEBOUNCE, move || {
            alive(&weak, |i| {
                i.cast.borrow_mut().recast_timer = None;
                let prefs = i.cast_prefs();
                let outcome = i.cast.borrow_mut().mode.tracks_changed(prefs);
                i.carry_out(outcome);
            })
        });
        if let Some(old) = self.cast.borrow_mut().recast_timer.replace(id) {
            old.remove();
        }
    }
}
