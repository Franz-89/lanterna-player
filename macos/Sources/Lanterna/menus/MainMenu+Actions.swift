import AppKit
import LanternaCore
import UniformTypeIdentifiers

extension MainMenu {
    var seekStep: Int { Int(player()?.settings?.seekStepSecs ?? 5) }
    private var volumeStep: Double { Double(player()?.settings?.volumeStep ?? 5) }

    // MARK: Actions

    @objc func showAbout(_ sender: Any?) { controls.showAbout() }
    @objc func openAddress(_ sender: Any?) { openAddressSheet() }
    @objc func showStatistics(_ sender: Any?) { controls.toggleStatistics() }
    @objc func showImageInfo(_ sender: Any?) { controls.toggleImageInfo() }
    @objc func showPhoneRemote(_ sender: Any?) { controls.showPhoneRemote() }
    /// The submenu's own item: it only needs an action so that it can be enabled and disabled.
    @objc func openSubmenu(_ sender: Any?) {}
    @objc func runMenuAction(_ sender: NSMenuItem) {
        guard let action = (sender as? ActionItem)?.menuAction else { return }
        perform(action)
    }

    /// Runs what a menu entry (or a row of the gear panel) stands for.
    func perform(_ action: MenuAction) {
        switch action {
        case .audio(let id): pickAudio(id)
        case .subtitle(let id): pickSubtitle(id)
        case .loadSubtitles: loadSubtitles(nil)
        case .delayValue: break
        case .subtitleDelay(let ms): controls.changeDelay(audio: false, step: ms)
        case .resetSubtitleDelay: controls.changeDelay(audio: false, step: nil)
        case .resetAudioDelay: controls.changeDelay(audio: true, step: nil)
        case .subtitleSize(let size): controls.changeSettings { $0.subtitleScale = size }
        case .toggleSubtitleBackground: controls.changeSettings { $0.subtitleBackground.toggle() }
        case .repeatMode(let mode): controls.setRepeat(mode)
        case .repeatAb: controls.cycleAbLoop()
        case .toggleShuffle: controls.toggleShuffle()
        case .openPlaylist: controls.togglePlaylist()
        case .toggleFillScreen: controls.toggleFillScreen()
        case .rotate(let degrees): controls.rotateVideo(degrees)
        case .logColors(let id): controls.setLogColors(id)
        case .loadLut: loadLut()
        case .outputDevice(let name): controls.chooseOutputDevice(name)
        case .toggleClearerDialogue: controls.toggleClearerDialogue()
        case .speed(let value): setSpeed(value)
        case .chapter(let index): controls.jumpToChapter(index)
        case .aspect(let choice): setAspect(choice)
        case .projection(let choice): controls.look.choose(choice)
        case .resetView: controls.look.resetView()
        case .toggleLevelHorizon: toggleLevelHorizon()
        case .screenshot: takeScreenshot(nil)
        case .toggleTopmost: toggleTopmost(nil)
        case .togglePip: togglePip(nil)
        case .openFile: openFile()
        case .openAddress: openAddress(nil)
        case .phoneRemote: showPhoneRemote(nil)
        case .showStatistics: showStatistics(nil)
        case .showImageInfo: showImageInfo(nil)
        case .openSettings: showSettings(nil)
        case .openAbout: showAbout(nil)
        case .openRecent(let path): openPath(path)
        case .clearRecents: recents.clear()
        case .markIntroStart: controls.series.markIntroStart()
        case .markIntroEnd: controls.series.markIntroEnd()
        case .forgetIntro: controls.series.forgetIntro()
        case .sleepSetting(let setting): controls.series.setSleepTimer(setting)
        case .sleepAction(let action): controls.series.setSleepAction(action)
        case .castTo, .castStop, .castSearch, .toggleKeepSubStyle: controls.cast.run(action)
        case .speechToggle: controls.speech.toggleGeneration()
        case .spokenLanguage(let code): controls.speech.setSpokenLanguage(code)
        case .translateToggle: controls.speech.toggleTranslation()
        case .secondarySubtitle(let id): controls.chooseSecondarySubtitle(id)
        case .showOriginalSubtitle(let id): controls.toggleOriginalSubtitle(id)
        case .secondaryDelay(let step): controls.changeSecondaryDelay(step: step)
        case .secondaryPosition(let position): controls.changeSecondaryPosition(position)
        case .subtitleSync: controls.subtitleSync.toggle()
        case .undoSubtitleSync: controls.subtitleSync.undo()
        case .previousFile: controls.stepFile(forward: false)
        case .nextFile: controls.stepFile(forward: true)
        case .toggleSlideshow: controls.toggleSlideshow()
        case .toggleMotion: controls.toggleMotion()
        case .slideshowInterval(let secs): controls.changeSettings { $0.slideshowIntervalSecs = secs }
        case .imageFit: controls.resetImageView()
        case .imageActualSize: controls.setImageActualSize()
        case .imageZoomIn: controls.zoomImage(steps: 1)
        case .imageZoomOut: controls.zoomImage(steps: -1)
        case .modelResetView: controls.resetModelView()
        case .modelAutoRotate: controls.toggleTurntable()
        case .modelWireframe: controls.toggleWireframe()
        }
    }

    @objc func cycleRepeat(_ sender: Any?) { controls.cycleRepeat() }
    @objc func repeatAb(_ sender: Any?) { controls.cycleAbLoop() }
    @objc func toggleShuffle(_ sender: Any?) { controls.toggleShuffle() }
    @objc func showPlaylist(_ sender: Any?) { controls.togglePlaylist() }
    @objc func toggleFillScreen(_ sender: Any?) { controls.toggleFillScreen() }
    @objc func showSettings(_ sender: Any?) { controls.toggleSettings() }
    @objc func showShortcuts(_ sender: Any?) { controls.toggleShortcuts() }
    @objc func openDocument(_ sender: Any?) { openFile() }
    /// A compact (Picture-in-Picture) window has no close button, so `performClose` would only beep.
    @objc func closeWindow(_ sender: Any?) {
        if window.isPip { window.close() } else { window.performClose(nil) }
    }

    @objc func playPause(_ sender: Any?) { player()?.togglePause() }
    @objc func seekForward(_ sender: Any?) { seek(Double(seekStep)) }
    @objc func seekBack(_ sender: Any?) { seek(-Double(seekStep)) }
    @objc func nextFile(_ sender: Any?) { player()?.stepFile(forward: true) }
    @objc func previousFile(_ sender: Any?) { player()?.stepFile(forward: false) }
    @objc func toggleSlideshow(_ sender: Any?) { controls.toggleSlideshow() }
    @objc func toggleMotion(_ sender: Any?) { controls.toggleMotion() }
    @objc func imageFit(_ sender: Any?) { controls.resetImageView() }
    @objc func imageActualSize(_ sender: Any?) { controls.setImageActualSize() }
    @objc func imageZoomIn(_ sender: Any?) { controls.zoomImage(steps: 1) }
    @objc func imageZoomOut(_ sender: Any?) { controls.zoomImage(steps: -1) }
    @objc func modelResetView(_ sender: Any?) { controls.resetModelView() }
    @objc func modelAutoRotate(_ sender: Any?) { controls.toggleTurntable() }
    @objc func modelWireframe(_ sender: Any?) { controls.toggleWireframe() }
    @objc func nextChapter(_ sender: Any?) { controls.jumpChapter(forward: true) }
    @objc func previousChapter(_ sender: Any?) { controls.jumpChapter(forward: false) }
    @objc func speedUp(_ sender: Any?) { setSpeed(controls.state.speed + 0.25) }
    @objc func speedDown(_ sender: Any?) { setSpeed(controls.state.speed - 0.25) }
    @objc func speedReset(_ sender: Any?) { setSpeed(1) }
    @objc func volumeUp(_ sender: Any?) { setVolume(controls.state.volume + volumeStep) }
    @objc func volumeDown(_ sender: Any?) { setVolume(controls.state.volume - volumeStep) }
    @objc func toggleFullscreen(_ sender: Any?) { window.toggleFullScreen(nil) }

    @objc func toggleMute(_ sender: Any?) {
        if controls.passthroughBlocksMute() || !controls.cast.commandsWork { return }
        let muted = !controls.state.muted
        player()?.setMuted(muted)
        controls.osd(muted ? Strings.muted : Strings.unmuted)
    }

    private func pickAudio(_ id: Int64) {
        player()?.selectAudio(id)
        if let track = controls.info?.tracks.first(where: { $0.id == id }) { controls.osd(Strings.audioTrack(label(track))) }
    }

    private func pickSubtitle(_ id: Int64?) {
        controls.lastSecondarySubtitleTrack = nil
        player()?.selectSubtitle(id)
        if let id, let track = controls.info?.tracks.first(where: { $0.id == id }) {
            controls.osd(Strings.subtitleTrack(label(track)))
        } else {
            controls.osd(Strings.subtitlesOff)
        }
    }

    private func setAspect(_ choice: AspectChoice) {
        guard controls.profile.aspect else { return }
        aspect = choice
        let ratio = choice.ratio
        player()?.run("aspect ratio") { try $0.setAspectOverride(ratio: ratio) }
        controls.osd(Strings.aspectRatio(choice.label))
    }

    @objc func togglePip(_ sender: Any?) { controls.togglePip() }

    var isTopmost: Bool { window.level == .floating }

    @objc func toggleTopmost(_ sender: Any?) {
        // The compact window always floats; the menu item is off there, this guards the other paths.
        guard !window.isPip else { return }
        window.level = isTopmost ? .normal : .floating
    }

    /// Video > Log colors > "Load LUT file": the chosen `.cube` file converts the recording.
    private func loadLut() {
        controls.dismissTransient()
        // The load the panel is opened for: it can return after the next file began.
        guard let generation = player()?.fileGeneration else { return }
        let panel = NSOpenPanel()
        panel.message = Strings.text(.loadLutTitle)
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        let chooser = FileTypePopUp.attach(
            to: panel, kindTitle: Strings.text(.lutFiles), types: [UTType(filenameExtension: "cube")].compactMap { $0 })
        // Not modal: playback keeps running while the panel is open.
        panel.begin { [weak self] response in
            _ = chooser
            guard response == .OK, let url = panel.url else { return }
            self?.controls.setLogColors("lut:" + url.path, generation: generation)
        }
    }

    @objc private func loadSubtitles(_ sender: Any?) {
        controls.dismissTransient()
        let panel = NSOpenPanel()
        panel.message = Strings.loadSubtitlesMessage
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        let chooser = FileTypePopUp.attach(
            to: panel, kindTitle: Strings.text(.subtitleFiles),
            types: SubtitleFiles.extensions.compactMap { UTType(filenameExtension: $0) })
        // Not modal: playback keeps running while the panel is open.
        panel.begin { [weak self] response in
            _ = chooser
            guard response == .OK, let url = panel.url else { return }
            self?.player()?.addSubtitleFile(url.path) { error in
                if let error { Log.error("subtitles: \(error)") }
                self?.controls.osd(error == nil ? Strings.subtitlesLoaded : Strings.subtitlesFailed)
            }
        }
    }

    @objc func takeScreenshot(_ sender: Any?) {
        guard controls.profile.screenshot else { return }
        let dir = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Pictures/Lanterna", isDirectory: true)
        let title = WindowTitle.make(mediaTitle: controls.info?.title, path: controls.info?.path)
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        } catch {
            Log.error("screenshot folder: \(error)")
            controls.osd(Strings.screenshotFailed)
            return
        }
        player()?.screenshot(to: ScreenshotName.path(in: dir, title: title, date: Date())) { [weak self] error in
            if let error { Log.error("screenshot: \(error)") }
            self?.controls.osd(error == nil ? Strings.screenshotSaved : Strings.screenshotFailed)
        }
    }

    private func seek(_ seconds: Double) {
        guard controls.cast.commandsWork else { return }
        player()?.seekRelative(seconds)
        controls.osd(Strings.seekOffset(seconds))
    }

    /// "Level horizon": flips the setting (the core levels the picture again at once and the choice is saved).
    private func toggleLevelHorizon() {
        guard let player = player(), var settings = player.settings else { return }
        settings.levelHorizon.toggle()
        player.updateSettings(settings)
    }

    private func setSpeed(_ speed: Double) {
        let clamped = min(max(speed, 0.25), 4)
        player()?.setSpeed(clamped)
        controls.osd(Strings.speed(clamped))
    }

    private func setVolume(_ volume: Double) {
        if controls.passthroughVolumeNotice() || !controls.cast.commandsWork { return }
        let clamped = min(max(volume, 0), volumeLimit(casting: controls.cast.isActive))
        player()?.setVolume(clamped)
        controls.osd(Strings.volume(clamped))
    }
}
