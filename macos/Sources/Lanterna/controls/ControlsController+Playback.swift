import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Playback options (delays, repeat, clearer dialogue)

    /// Moves the subtitle or audio delay by `step` ms, or back to 0 with `nil`; the core saves it for the file.
    /// Subtitles need a video, the audio delay needs an audio track.
    func changeDelay(audio: Bool, step: Int?) {
        guard let info, hasMedia, let player, audio ? state.audioTrack != nil : profile.subtitles else { return }
        delayEdits += 1
        let old = DelayFormat.millis(audio ? audioDelay : subtitleDelay)
        let ms = step.map { old &+ $0 } ?? 0
        if audio { audioDelay = Double(ms) / 1000 } else { subtitleDelay = Double(ms) / 1000 }
        player.setDelay(audio: audio, ms: ms, path: info.path)
        osd(DelayFormat.message(audio: audio, ms: ms))
    }

    func cycleRepeat() { setRepeat(RepeatModes.next(after: repeatMode)) }

    func setRepeat(_ mode: Repeat) {
        guard hasMedia, mode != repeatMode else { return }
        repeatMode = mode
        player?.setRepeat(mode)
        series.settingsChanged()
        syncBar()
        osd(RepeatModes.message(mode))
    }

    /// The D key and the menu item: the settings carry the choice.
    func toggleClearerDialogue() {
        guard let player, var settings = player.settings else { return }
        settings.clearerDialogue.toggle()
        player.updateSettings(settings)
        clearerDialogueNotice()
    }

    func clearerDialogueNotice() {
        guard let on = player?.settings?.clearerDialogue else { return }
        osd(Strings.text(on ? .clearerDialogueOn : .clearerDialogueOff))
    }

    // MARK: Video and playlist (fill screen, rotation, A-B repeat, shuffle, playlist)

    /// The video options need a flat picture (a 360 video has its own view).
    var canFillScreen: Bool { hasMedia && profile.fillScreen && !look.is360 }

    var canRotate: Bool { hasMedia && profile.rotate && !look.is360 }

    var canRepeatAb: Bool { hasMedia && profile.abLoop && !cast.isActive && state.duration > 0 }

    /// Z and the menu item: crops the black bars until the picture fills the window.
    func toggleFillScreen() {
        guard canFillScreen else { return }
        fillScreen.toggle()
        player?.setFillScreen(fillScreen)
        osd(Strings.text(fillScreen ? .fillScreenOn : .fillScreenOff))
    }

    /// The Rotate submenu: adds `degrees` to the file's own rotation. The window follows the new shape.
    func rotateVideo(_ degrees: Int) {
        // The core ignores a rotation the file already has, so a not yet read `rotation` cannot cause a wrong skip.
        guard canRotate, let info else { return }
        // A picture has no saved rotation for the core to compare with: it is compared here.
        if profile.imagePipeline, rotation == degrees { return }
        player?.rotate(to: UInt32(degrees), path: info.path, skipsSame: !profile.imagePipeline) { [weak self] effective in
            guard let self, var current = self.info, current.path == info.path else { return }
            current.videoRotation = effective
            self.info = current
            self.rotation = degrees
            self.preview.aspectChanged(current)
            self.onRotated?(current)
            self.osd(Strings.format(.osdRotation, ["degrees": String(degrees)]))
        }
    }

    /// The log colour conversions apply to any video, flat or 360.
    var canLogColors: Bool { hasMedia && profile.logColors }

    /// The Log colors submenu: converts the recording with `id` (`off`, a format id or `lut:<path>`).
    /// `generation` is the load the choice was made for (a file panel returns later): `nil` is the open one.
    func setLogColors(_ id: String, generation: UInt64? = nil) {
        guard canLogColors, let generation = generation ?? player?.fileGeneration else { return }
        let name = id.hasPrefix("lut:") ? URL(fileURLWithPath: String(id.dropFirst(4))).lastPathComponent : ""
        let load = loadID
        // On a paused picture mpv applies a conversion in two steps: the old look stays until both are in.
        let hold = localState.paused ? onHoldPicture?() : nil
        let release = { [weak self] in
            if let hold { self?.onReleasePicture?(hold) }
        }
        player?.setLogColors(id, generation: generation, finished: release) { [weak self] reason, now in
            guard let self, self.loadID == load else { return }
            if let reason {
                self.osd(Strings.format(.logColorsLutError, ["file": name, "reason": reason.isEmpty ? Strings.text(.logColorsLutNotFound) : reason]), severity: .error)
            } else {
                self.logColors = now
                self.onLogColorsChanged?()
            }
        }
    }

    /// Where the player is at this moment, for the actions that record or compare a time: `state` holds the position last
    /// reported, which can be a tenth of a second old.
    /// The reported position stays when the player has gone on to another file, or when a TV plays this one.
    var positionNow: Double {
        guard !cast.isActive, let now = player?.currentState(), now.path == state.path else { return state.position }
        return now.position
    }

    /// B and the menu item: sets A, then B (the stretch loops, drawn on the seek bar), then clears.
    func cycleAbLoop() {
        guard canRepeatAb, let info else { return }
        // The last committed seek while the player catches up, never the pointer of a drag in progress.
        let position = min(max(settling?.target ?? positionNow, 0), state.duration)
        let old = abLoop
        abLoop = old.advance(at: position)
        let range = abLoop.range
        if range?.0 != old.range?.0 || range?.1 != old.range?.1 {
            player?.setAbLoop(path: info.path, range: range) { [weak self] in
                guard let self, self.info?.path == info.path else { return }
                self.abLoop = .off
                self.syncBar()
            }
        }
        series.settingsChanged()
        syncBar()
        osd(abLoop.message)
    }

    /// Forgets the loop as soon as another file is about to start.
    func clearAbLoop() {
        guard abLoop != .off else { return }
        abLoop = .off
        syncBar()
    }

    /// The Shuffle menu item: random order without repeats, the playing file first; off, the natural order again.
    func toggleShuffle() {
        guard hasMedia, let count = folder?.count, count > 1 else { return }
        let enabled = !shuffled
        player?.setShuffle(enabled) { [weak self] in self?.syncPlaylist() }
        osd(Strings.text(enabled ? .shuffleOn : .shuffleOff))
    }

    // MARK: Output device

    /// The menu choice: `nil` follows the system default.
    func chooseOutputDevice(_ name: String?) {
        deviceFallback = false
        changeSettings { $0.audioDevice = name }
    }

    /// Checks, off the main thread and only when a device is remembered, that it is still there: while it is absent
    /// playback uses the default device (with a message), and the saved one is used again as soon as it is listed.
    /// The setting itself is never changed by this.
    func checkRememberedDevice() {
        guard let player, let name = player.settings?.audioDevice, name != "auto" else {
            deviceFallback = false
            return
        }
        player.checkAudioDevice(name) { [weak self] present in self?.deviceChecked(name, present: present) }
    }

    private func deviceChecked(_ name: String, present: Bool) {
        guard let player, player.settings?.audioDevice == name else { return }
        if !present, !deviceFallback {
            deviceFallback = true
            player.useAudioDevice("auto")
            osd(Strings.text(.audioDeviceMissing), severity: .warning)
        } else if present, deviceFallback {
            deviceFallback = false
            player.useAudioDevice(name)
        }
    }

    /// Sets a subtitle or audio option kept in the settings (size, background, output device) and saves it.
    func changeSettings(_ change: (inout Settings) -> Void) {
        guard let player, var settings = player.settings else { return }
        let before = settings
        change(&settings)
        if settings != before { player.updateSettings(settings) }
    }
}
