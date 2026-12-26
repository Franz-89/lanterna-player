//! The D-Bus object: the name on the session bus, the properties, the signals and the methods.

use super::*;

// ---------------------------------------------------------------------------------------------
// The service

pub(super) struct Timeline {
    at: Instant,
    position: f64,
    playing: bool,
    speed: f64,
}

pub(super) struct Inner {
    controller: Rc<Controller>,
    window: gtk::Window,
    connection: RefCell<Option<gio::DBusConnection>>,
    registrations: RefCell<Vec<gio::RegistrationId>>,
    owner: RefCell<Option<gio::OwnerId>>,
    mimes: Vec<String>,
    track: RefCell<Option<TrackMeta>>,
    track_rev: Cell<u64>,
    next_track: Cell<u64>,
    art_gen: Cell<u64>,
    /// Runs the picture jobs, one at a time.
    art: Arc<ArtGate>,
    /// The picture of the current file (the one `Metadata` should name).
    art_file: RefCell<Option<PathBuf>>,
    /// A file is being opened: Play and Pause already apply to it.
    opening: Cell<bool>,
    /// What the kind of the current file allows: a still picture has no play, pause or time.
    profile: Cell<MediaProfile>,
    /// Path of the current file, to tell its position from the previous file's.
    track_path: RefCell<Option<String>>,
    sent: Cell<Option<Snapshot>>,
    flush: RefCell<Option<glib::SourceId>>,
    timeline: RefCell<Option<Timeline>>,
    /// Decides when the length of the file is looked at again (a stream's becomes known or changes).
    length_clock: RefCell<now_playing::Timeline>,
    closed: Cell<bool>,
}

pub struct Mpris {
    inner: Rc<Inner>,
}

impl Mpris {
    /// Takes the bus name and publishes the two interfaces; the player is shown to clients as soon
    /// as the name is owned. Call it once the first frame is on screen.
    pub fn start(controller: &Rc<Controller>, window: &gtk::Window) -> Mpris {
        let inner = Rc::new(Inner {
            controller: controller.clone(),
            window: window.clone(),
            connection: RefCell::new(None),
            registrations: RefCell::new(Vec::new()),
            owner: RefCell::new(None),
            mimes: mime_types(),
            track: RefCell::new(None),
            track_rev: Cell::new(0),
            next_track: Cell::new(1),
            art_gen: Cell::new(0),
            art: ArtGate::new(),
            art_file: RefCell::new(None),
            opening: Cell::new(false),
            profile: Cell::new(MediaProfile::default()),
            track_path: RefCell::new(None),
            sent: Cell::new(None),
            flush: RefCell::new(None),
            timeline: RefCell::new(None),
            length_clock: RefCell::new(now_playing::Timeline::default()),
            closed: Cell::new(false),
        });
        // Pictures left by a run that did not end cleanly.
        clean_cache();
        if let Some(info) = controller.media() {
            inner.on_loaded(&info);
        }
        inner.sent.set(Some(inner.snapshot()));
        let weak = Rc::downgrade(&inner);
        controller.subscribe(move |_, update| {
            if let Some(inner) = weak.upgrade() {
                inner.on_update(update);
            }
        });
        let owner = gio::bus_own_name(
            gio::BusType::Session,
            BUS_NAME,
            gio::BusNameOwnerFlags::DO_NOT_QUEUE,
            {
                let weak = Rc::downgrade(&inner);
                move |connection, _| {
                    if let Some(inner) = weak.upgrade() {
                        inner.register(&connection);
                    }
                }
            },
            |_, _| {},
            |_, name| eprintln!("lanterna: media controls unavailable (cannot own {name})"),
        );
        *inner.owner.borrow_mut() = Some(owner);
        Mpris { inner }
    }

    /// Gives the name and the objects back and removes the picture.
    pub fn shutdown(&self) {
        let inner = &self.inner;
        inner.closed.set(true);
        if let Some(source) = inner.flush.borrow_mut().take() {
            source.remove();
        }
        inner.next_art_generation();
        if let Some(connection) = inner.connection.borrow_mut().take() {
            for id in inner.registrations.borrow_mut().drain(..) {
                let _ = connection.unregister_object(id);
            }
        }
        if let Some(owner) = inner.owner.borrow_mut().take() {
            gio::bus_unown_name(owner);
        }
        clean_cache();
    }
}

impl Inner {
    fn register(self: &Rc<Self>, connection: &gio::DBusConnection) {
        let Ok(node) = gio::DBusNodeInfo::for_xml(XML) else {
            eprintln!("lanterna: media controls: bad interface description");
            return;
        };
        for name in [ROOT_IFACE, PLAYER_IFACE] {
            let Some(info) = node.lookup_interface(name) else {
                continue;
            };
            let (calls, gets, sets) = (
                Rc::downgrade(self),
                Rc::downgrade(self),
                Rc::downgrade(self),
            );
            let built = connection
                .register_object(OBJECT_PATH, &info)
                .method_call(move |_, _, _, iface, method, params, invocation| {
                    match calls.upgrade() {
                        Some(inner) => inner.call(iface.unwrap_or(""), method, &params, invocation),
                        None => invocation.return_value(None),
                    }
                })
                .property(move |_, _, _, iface, prop| {
                    gets.upgrade()
                        .and_then(|inner| inner.property(iface, prop))
                        .unwrap_or_else(|| false.to_variant())
                })
                .set_property(move |_, _, _, iface, prop, value| {
                    sets.upgrade()
                        .is_some_and(|inner| inner.set_property(iface, prop, &value))
                })
                .build();
            match built {
                Ok(id) => self.registrations.borrow_mut().push(id),
                Err(e) => eprintln!("lanterna: media controls: cannot register {name}: {e}"),
            }
        }
        *self.connection.borrow_mut() = Some(connection.clone());
    }

    // ---- state

    fn has_media(&self) -> bool {
        self.track.borrow().is_some()
    }

    /// What the controls are told, from the player's state and the bar's own rule for the neighbours
    /// (the repeat mode and the playlist order count).
    fn facts_for(&self, st: &lanterna_core::PlaybackState) -> Facts {
        let folder = self.controller.player().and_then(|p| p.folder_position());
        let (can_previous, can_next) = can_go(folder, self.controller.repeat());
        Facts {
            has_media: self.has_media(),
            profile: self.profile.get(),
            paused: st.paused,
            ended: st.eof_reached,
            position: st.position,
            duration: st.duration,
            speed: st.speed,
            can_previous,
            can_next,
        }
    }

    fn snapshot(&self) -> Snapshot {
        let st = self.controller.state();
        let controls = self.facts_for(&st).controls();
        Snapshot {
            status: controls.status,
            track_rev: self.track_rev.get(),
            has_media: self.has_media(),
            can_pause: controls.can_play,
            can_seek: controls.can_seek,
            volume: st.volume.round() as i32,
            rate: (st.speed * 1000.0).round() as i32,
            can_previous: controls.can_previous,
            can_next: controls.can_next,
        }
    }

    fn touch_track(&self) {
        self.track_rev.set(self.track_rev.get() + 1);
    }

    fn on_update(self: &Rc<Self>, update: &Update) {
        if self.closed.get() {
            return;
        }
        match update {
            Update::Opening => {
                *self.track.borrow_mut() = None;
                *self.track_path.borrow_mut() = None;
                *self.art_file.borrow_mut() = None;
                self.opening.set(true);
                self.touch_track();
                self.next_art_generation();
                *self.timeline.borrow_mut() = None;
                self.length_clock.borrow_mut().reset();
                self.schedule_flush();
            }
            Update::Loaded(info) => {
                self.on_loaded(info);
                self.schedule_flush();
            }
            Update::Error(_) | Update::PlayFailed { .. } | Update::Failed(_) => {
                self.opening.set(false)
            }
            Update::OpenFailed { failure, .. } => {
                self.opening.set(false);
                // A refused file never replaced the playing one: its track comes back.
                if failure.keeps_file()
                    && let Some(info) = self.controller.media()
                {
                    self.on_loaded(&info);
                }
                self.schedule_flush();
            }
            // The neighbours follow the repeat mode and the playlist order, as the bar's buttons do.
            Update::Repeat(_) | Update::Playlist => self.schedule_flush(),
            Update::State | Update::Ended(_) => {
                self.watch_seek();
                if self.watch_length() {
                    self.schedule_flush();
                }
                if self.snapshot() != self.sent.get().unwrap_or_else(|| self.snapshot()) {
                    self.schedule_flush();
                }
            }
            _ => {}
        }
    }

    fn on_loaded(self: &Rc<Self>, info: &MediaInfo) {
        let profile = MediaProfile::for_info(info);
        self.profile.set(profile);
        let n = self.next_track.get();
        self.next_track.set(n + 1);
        let path = PathBuf::from(&info.path);
        *self.track.borrow_mut() = Some(TrackMeta {
            id: track_id(n),
            title: now_playing::title(info.title.as_deref(), Path::new(&info.path)),
            // An address is told without user info or query: other programs read this.
            url: address::from_path(&path).map_or_else(
                || gio::File::for_path(&path).uri().to_string(),
                address::log_label,
            ),
            length_us: if profile.timeline {
                to_micros(info.duration)
            } else {
                0
            },
            art_url: None,
            artist: now_playing::clean_tag(info.artist.as_deref()),
            album: now_playing::clean_tag(info.album.as_deref()),
        });
        *self.track_path.borrow_mut() = Some(info.path.clone());
        *self.art_file.borrow_mut() = None;
        self.opening.set(false);
        self.touch_track();
        *self.timeline.borrow_mut() = None;
        self.length_clock.borrow_mut().reset();
        self.request_art(info);
    }

    /// Takes over the length of the open file when it became known or changed (a stream's does), looked
    /// at when the shared timeline says the position is due, not on every update. True when it differs.
    fn watch_length(&self) -> bool {
        if !self.has_media() {
            return false;
        }
        let st = self.controller.state();
        if st.path != *self.track_path.borrow() {
            return false;
        }
        let facts = self.facts_for(&st);
        if !facts.profile.timeline || !self.length_clock.borrow_mut().due(Instant::now(), &facts) {
            return false;
        }
        let length_us = to_micros(st.duration);
        let changed = {
            let mut track = self.track.borrow_mut();
            match track.as_mut() {
                Some(t) if length_us > 0 && t.length_us != length_us => {
                    t.length_us = length_us;
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.touch_track();
        }
        changed
    }

    /// Sends `Seeked` when the position is not where playback should have brought it.
    fn watch_seek(&self) {
        if !self.has_media() {
            return;
        }
        let st = self.controller.state();
        // A state that still describes the previous file must not seed the timeline: the jump to
        // the new file's position would look like a seek.
        if st.path != *self.track_path.borrow() {
            return;
        }
        let playing = !st.paused && !st.eof_reached;
        let now = Instant::now();
        let seeked = self.timeline.borrow().as_ref().is_some_and(|t| {
            is_seek(
                t.position,
                t.playing,
                t.speed,
                now.duration_since(t.at).as_secs_f64(),
                st.position,
            )
        });
        *self.timeline.borrow_mut() = Some(Timeline {
            at: now,
            position: st.position,
            playing,
            speed: st.speed,
        });
        if seeked {
            self.emit(
                PLAYER_IFACE,
                "Seeked",
                &(to_micros(st.position),).to_variant(),
            );
        }
    }

    // ---- signals

    fn schedule_flush(self: &Rc<Self>) {
        if self.flush.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(FLUSH_AFTER, move || {
            if let Some(inner) = weak.upgrade() {
                inner.flush.borrow_mut().take();
                inner.flush_changes();
            }
        });
        *self.flush.borrow_mut() = Some(id);
    }

    fn flush_changes(&self) {
        if self.closed.get() {
            return;
        }
        self.send_changes();
    }

    fn send_changes(&self) {
        let now = self.snapshot();
        let Some(old) = self.sent.replace(Some(now)) else {
            return;
        };
        let names = changed(&old, &now);
        if names.is_empty() {
            return;
        }
        let mut dict: HashMap<String, glib::Variant> = HashMap::new();
        for name in names {
            if let Some(value) = self.property(PLAYER_IFACE, name) {
                dict.insert(name.to_owned(), value);
            }
        }
        let invalidated: Vec<String> = Vec::new();
        self.emit(
            PROPS_IFACE,
            "PropertiesChanged",
            &(PLAYER_IFACE, dict, invalidated).to_variant(),
        );
    }

    fn emit(&self, iface: &str, signal: &str, parameters: &glib::Variant) {
        if let Some(connection) = self.connection.borrow().as_ref() {
            let _ = connection.emit_signal(None, OBJECT_PATH, iface, signal, Some(parameters));
        }
    }

    // ---- properties

    fn property(&self, iface: &str, name: &str) -> Option<glib::Variant> {
        let st = self.controller.state();
        let has_media = self.has_media();
        let profile = self.profile.get();
        let controls = self.facts_for(&st).controls();
        let value = match (iface, name) {
            (ROOT_IFACE, "CanQuit" | "CanRaise") => true.to_variant(),
            (ROOT_IFACE, "HasTrackList") => false.to_variant(),
            (ROOT_IFACE, "Identity") => window::APP_TITLE.to_variant(),
            (ROOT_IFACE, "DesktopEntry") => APP_ID.to_variant(),
            (ROOT_IFACE, "SupportedUriSchemes") => vec!["file".to_owned()].to_variant(),
            (ROOT_IFACE, "SupportedMimeTypes") => self.mimes.to_variant(),
            (PLAYER_IFACE, "PlaybackStatus") => status_name(controls.status).to_variant(),
            (PLAYER_IFACE, "Rate") => st.speed.to_variant(),
            (PLAYER_IFACE, "Metadata") => metadata(self.track.borrow().as_ref()).to_variant(),
            (PLAYER_IFACE, "Volume") => (st.volume / 100.0).to_variant(),
            (PLAYER_IFACE, "Position") => to_micros(if has_media && profile.timeline {
                st.position
            } else {
                0.0
            })
            .to_variant(),
            (PLAYER_IFACE, "MinimumRate") => MIN_RATE.to_variant(),
            (PLAYER_IFACE, "MaximumRate") => MAX_RATE.to_variant(),
            (PLAYER_IFACE, "CanGoNext") => controls.can_next.to_variant(),
            (PLAYER_IFACE, "CanGoPrevious") => controls.can_previous.to_variant(),
            (PLAYER_IFACE, "CanPlay" | "CanPause") => controls.can_play.to_variant(),
            (PLAYER_IFACE, "CanSeek") => controls.can_seek.to_variant(),
            (PLAYER_IFACE, "CanControl") => true.to_variant(),
            _ => return None,
        };
        Some(value)
    }

    fn set_property(&self, iface: &str, name: &str, value: &glib::Variant) -> bool {
        match (iface, name, value.get::<f64>()) {
            // The receiver sets the volume while the sound goes to it undecoded.
            (PLAYER_IFACE, "Volume", Some(_)) if self.controller.state().audio_passthrough => false,
            (PLAYER_IFACE, "Volume", Some(v)) if v.is_finite() => {
                // Same path as the volume slider: clamped, remembered and saved like it.
                self.controller.set_volume(v * 100.0);
                true
            }
            (PLAYER_IFACE, "Rate", Some(v)) if v.is_finite() => {
                self.controller.set_speed(v.clamp(MIN_RATE, MAX_RATE));
                true
            }
            _ => false,
        }
    }

    // ---- methods

    fn call(
        &self,
        iface: &str,
        method: &str,
        params: &glib::Variant,
        invocation: gio::DBusMethodInvocation,
    ) {
        let controller = &self.controller;
        let has_media = self.has_media();
        let profile = self.profile.get();
        // Between the request for a file and its load, Play and Pause apply to the file being opened.
        let can_toggle = (has_media && profile.play_pause) || self.opening.get();
        let can_seek = has_media && profile.timeline;
        // While casting, the TV is the player: the keys go there.
        let key = match (iface, method) {
            (PLAYER_IFACE, "Play") => Some(MediaKey::Play),
            (PLAYER_IFACE, "Pause") => Some(MediaKey::Pause),
            (PLAYER_IFACE, "PlayPause") => Some(MediaKey::PlayPause),
            (PLAYER_IFACE, "Stop") => Some(MediaKey::Stop),
            (PLAYER_IFACE, "Next") => Some(MediaKey::Next),
            (PLAYER_IFACE, "Previous") => Some(MediaKey::Previous),
            (PLAYER_IFACE, "Seek") => params
                .get::<(i64,)>()
                .map(|(offset,)| MediaKey::SeekBy(from_micros(offset))),
            (PLAYER_IFACE, "SetPosition") => params
                .get::<(glib::variant::ObjectPath, i64)>()
                .map(|(_, position)| MediaKey::SeekTo(from_micros(position))),
            _ => None,
        };
        if let Some(key) = key
            && has_media
            && cast::route_media_key(key)
        {
            invocation.return_value(None);
            return;
        }
        match (iface, method) {
            (ROOT_IFACE, "Raise") => self.window.present(),
            (ROOT_IFACE, "Quit") => self.window.close(),
            (PLAYER_IFACE, "Play") if can_toggle => controller.set_paused(false),
            (PLAYER_IFACE, "Pause") if can_toggle => controller.set_paused(true),
            // Windows' meaning of Stop: the file stays open, paused where it is.
            (PLAYER_IFACE, "Stop") if can_toggle => controller.set_paused(true),
            (PLAYER_IFACE, "PlayPause") if can_toggle => controller.toggle_pause(),
            (PLAYER_IFACE, "Next") => photo_edit::step_from_desktop(controller, true),
            (PLAYER_IFACE, "Previous") => photo_edit::step_from_desktop(controller, false),
            (PLAYER_IFACE, "Seek") if can_seek => {
                if let Some((offset,)) = params.get::<(i64,)>() {
                    controller.seek_relative(from_micros(offset));
                }
            }
            (PLAYER_IFACE, "SetPosition") if can_seek => {
                if let Some((id, position)) = params.get::<(glib::variant::ObjectPath, i64)>() {
                    let current = self
                        .track
                        .borrow()
                        .as_ref()
                        .map(|t| (t.id.clone(), t.length_us));
                    // A stale track id (the file changed since the client looked) is ignored.
                    if let Some((current, length)) = current
                        && id.as_str() == current
                        && position >= 0
                        // A length of 0 means the duration is not known yet: no upper bound.
                        && (length == 0 || position <= length)
                    {
                        controller.seek_exact(from_micros(position));
                    }
                }
            }
            (PLAYER_IFACE, "OpenUri") => {
                if let Some((uri,)) = params.get::<(String,)>() {
                    let file = gio::File::for_uri(&uri);
                    if file.uri_scheme().as_deref() == Some("file")
                        && let Some(path) = file.path()
                    {
                        photo_edit::open_from_desktop(controller, vec![path]);
                    }
                }
            }
            _ => {}
        }
        invocation.return_value(None);
    }

    // ---- artwork

    /// A new request for a picture: the ones before it are no longer wanted.
    fn next_art_generation(&self) -> u64 {
        let generation = self.art_gen.get() + 1;
        self.art_gen.set(generation);
        self.art.supersede(generation);
        generation
    }

    fn request_art(self: &Rc<Self>, info: &MediaInfo) {
        let generation = self.next_art_generation();
        // An address has no picture here, whatever the player allows for previews.
        let request = now_playing::art_request(
            &self.profile.get(),
            info.duration,
            info.video_width > 0 && info.video_height > 0,
            address::from_path(Path::new(&info.path)).is_some(),
            false,
        );
        let secs = match request {
            Some(ArtRequest::Cover) => {
                self.request_cover(generation, info);
                return;
            }
            Some(ArtRequest::Frame { secs }) => secs,
            None => return,
        };
        let (libmpv, dir, file) = (
            startup::libmpv_path(),
            cache_dir(),
            PathBuf::from(&info.path),
        );
        let (weak, gate) = (Rc::downgrade(self), Arc::clone(&self.art));
        glib::spawn_future_local(async move {
            let made = gio::spawn_blocking(move || {
                gate.picture(generation, &file, &format!("frame-{secs}"), |key| {
                    make_art(&libmpv, &dir, &file, secs, key).map(Some)
                })
            })
            .await;
            let Some(inner) = weak.upgrade() else { return };
            match made {
                Ok(Ok(Some(picture))) => inner.art_ready(generation, picture),
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(e)) => eprintln!("lanterna: media controls: no picture: {e}"),
            }
        });
    }

    /// The cover of a music file is the picture the media controls show.
    fn request_cover(self: &Rc<Self>, generation: u64, info: &MediaInfo) {
        let (libmpv, dir, file) = (
            startup::libmpv_path(),
            cache_dir(),
            PathBuf::from(&info.path),
        );
        let (weak, gate) = (Rc::downgrade(self), Arc::clone(&self.art));
        glib::spawn_future_local(async move {
            let made = gio::spawn_blocking(move || {
                gate.picture(generation, &file, "cover", |key| {
                    make_cover(&libmpv, &dir, &file, key)
                })
            })
            .await;
            let Some(inner) = weak.upgrade() else { return };
            match made {
                Ok(Ok(Some(picture))) => inner.art_ready(generation, picture),
                // No cover: the controls show their own placeholder.
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(e)) => eprintln!("lanterna: media controls: no cover: {e}"),
            }
        });
    }

    fn art_ready(self: &Rc<Self>, generation: u64, picture: PathBuf) {
        if self.closed.get() || generation != self.art_gen.get() {
            // Superseded (or too late): nothing will announce this picture; it stays cached.
            return;
        }
        let url = gio::File::for_path(&picture).uri().to_string();
        if let Some(track) = self.track.borrow_mut().as_mut() {
            track.art_url = Some(url);
        } else {
            return;
        }
        self.touch_track();
        *self.art_file.borrow_mut() = Some(picture);
        self.schedule_flush();
    }
}
