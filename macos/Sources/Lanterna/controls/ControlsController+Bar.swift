import AppKit
import LanternaCore

extension ControlsController {
    // MARK: The bar

    var bar: BottomBarView { view.bottomBar }

    func syncBar() {
        view.setCastStatus(CastModel.statusText(cast.session))
        let imageView = imageViewState
        bar.apply(BarModel(
            hasMedia: hasMedia,
            position: scrub ?? settling?.target ?? state.position,
            duration: state.duration,
            buffered: state.buffered,
            paused: state.paused,
            ended: state.eofReached,
            volume: state.volume,
            muted: state.muted,
            hasPrevious: canStep(forward: false),
            hasNext: canStep(forward: true),
            hasSubtitles: info?.tracks.contains { $0.kind == .subtitle } ?? false,
            subtitlesOn: state.subtitleTrack != nil,
            gearOpen: gearOpen,
            castAvailable: cast.isAvailable && !SourceName.isAddress(state.path ?? ""),
            casting: cast.isActive,
            fullscreen: window.styleMask.contains(.fullScreen),
            showRemaining: showRemaining,
            volumeBlocked: passthroughActive,
            chapters: info?.chapters.map(\.start) ?? [], abLoop: abLoop,
            hasPlayPause: profile.playPause, hasTimeline: profile.timeline, canPip: profile.pip,
            canZoom: imageView != nil, zoomed: imageView.map { !$0.fit } ?? false,
            canRotate: canRotate, canSlideshow: canSlideshow, slideshowOn: state.slideshow,
            canInfo: ImageInfoPanel.offered(hasMedia: hasMedia, profile: profile), infoOpen: settingsPanel?.imageInfoOpen ?? false,
            canMotion: motionOffered, motionOn: state.motion,
            canModel: modelState != nil, turntableOn: modelState?.autoRotate ?? false, wireframeOn: modelState?.wireframe ?? false))
        view.refreshBarWidth()
        reconcileBarFocus()
        refreshBarTooltip()
        refreshGear()
    }

    func wireBar() {
        bar.onPlayPause = { [weak self] in self?.player?.togglePause() }
        bar.onPrevious = { [weak self] in self?.stepFile(forward: false) }
        bar.onNext = { [weak self] in self?.stepFile(forward: true) }
        bar.onToggleRemaining = { [weak self] in
            guard let self else { return }
            showRemaining.toggle()
            syncBar()
        }
        bar.onMute = { [weak self] in self?.toggleMute() }
        bar.onSubtitles = { [weak self] in self?.toggleSubtitles() }
        bar.onSettings = { [weak self] in
            guard let self else { return }
            toggleGear(byKeyboard: keyboardActivation)
        }
        bar.onPip = { [weak self] in self?.togglePip() }
        bar.volumeMayOpen = { [weak self] in
            guard let self else { return false }
            return !menuOpen && !settingsOpen && !gearOpen
        }
        bar.onVolumeClosed = { [weak self] in self?.activity() }
        bar.onCast = { [weak self] anchor in self?.showCastMenu(from: anchor) }
        bar.onFullscreen = { [weak self] in self?.window.toggleFullScreen(nil) }
        bar.onZoom = { [weak self] in self?.toggleImageActualSize() }
        bar.onRotate = { [weak self] in self?.rotateImage(by: 1) }
        bar.onSlideshow = { [weak self] in self?.toggleSlideshow() }
        bar.onMotion = { [weak self] in self?.toggleMotion() }
        bar.onInfo = { [weak self] in self?.toggleImageInfo() }
        bar.onResetView = { [weak self] in self?.resetModelView() }
        bar.onTurntable = { [weak self] in self?.toggleTurntable() }
        bar.onWireframe = { [weak self] in self?.toggleWireframe() }
        bar.onRestore = { [weak self] in self?.window.leavePip() }
        bar.onClose = { [weak self] in self?.window.performClose(nil) }

        bar.seek.onBegin = { [weak self] f in self?.scrub(to: f, release: false) }
        bar.seek.onChange = { [weak self] f in self?.scrub(to: f, release: false) }
        bar.seek.onEnd = { [weak self] f in self?.scrub(to: f, release: true) }
        // The seek tooltip follows the pointer over the track and a scrub; it goes when the pointer leaves.
        bar.seek.onHover = { [weak self] f in self?.previewSeek(f) }

        bar.volume.onBegin = { [weak self] f in
            self?.volumeDragging = true
            self?.setVolume(f)
        }
        bar.volume.onChange = { [weak self] f in self?.setVolume(f) }
        bar.volume.onEnd = { [weak self] f in
            self?.setVolume(f)
            self?.volumeDragging = false
            self?.activity()
            // The receiver has the volume: the knob goes back to where the player has it, and nothing is spoken.
            if self?.passthroughActive == true {
                self?.syncBar()
                return
            }
            // Only the value the drag ends on is spoken, not every step on the way.
            Announcer.say(Strings.volume(((f * (self?.volumeRange ?? 100))).rounded()), from: self?.view)
        }

        // Assistive technology: increment/decrement and "set value" on the sliders, and the bar waking up
        // when it is reached (see `AutoHide.Situation.assistiveTechnology`).
        bar.seek.onAccessibilityStep = { [weak self] direction in self?.accessibilitySeek(direction) }
        bar.seek.onAccessibilitySet = { [weak self] f in self?.scrub(to: f, release: true) }
        bar.volume.onAccessibilityStep = { [weak self] direction in self?.accessibilityVolume(direction) }
        bar.volume.onAccessibilitySet = { [weak self] f in self?.setVolume(f) }
        bar.onAccessibilityFocus = { [weak self] in self?.activity() }
        bar.onControlHover = { [weak self] control, inside in self?.barHover(control, inside: inside) }
        view.compass.onAccessibilityFocus = { [weak self] in self?.activity() }
    }

    private func toggleMute() {
        if passthroughBlocksMute() { return }
        let muted = !state.muted
        localState.muted = muted
        player?.setMuted(muted)
        syncBar()
        osd(muted ? Strings.muted : Strings.unmuted)
    }

    /// What the full volume slider stands for in percent: 130 for the local player, 100 for a TV.
    var volumeRange: Double { cast.isActive ? VolumeTrack.normalVolume : VolumeTrack.maxVolume }

    /// `fraction` of the slider's whole range (0...1).
    func setVolume(_ fraction: Double) {
        if passthroughVolumeNotice() { return }
        let volume = (fraction * volumeRange).rounded()
        localState.volume = volume
        player?.setVolume(volume)
        // Moving the slider unmutes, like the keys and the wheel (all three apps).
        if localState.muted && volume > 0 {
            localState.muted = false
            player?.setMuted(false)
        }
        syncBar()
        osd(Strings.volume(volume), announce: !volumeDragging)
    }

    /// VoiceOver's increment/decrement on the seek bar: the same step as the arrow keys.
    private func accessibilitySeek(_ direction: Int) {
        let step = Double(player?.settings?.seekStepSecs ?? 5) * Double(direction)
        player?.seekRelative(step)
        osd(Strings.seekOffset(step))
        activity()
    }

    /// VoiceOver's increment/decrement on the volume slider: the volume step of the settings.
    private func accessibilityVolume(_ direction: Int) {
        let step = Double(player?.settings?.volumeStep ?? 5) * Double(direction)
        setVolume(min(max(state.volume + step, 0), volumeRange) / volumeRange)
        activity()
    }

    private func previewSeek(_ fraction: Double?) {
        guard let fraction, view.isShown else { return preview.hide() }
        let anchor = view.seekAnchor(fraction: fraction)
        preview.hover(fraction: fraction, anchorX: anchor.x, barTop: anchor.barTop, containerWidth: view.contentWidth)
    }

    /// Click or drag on the seek bar: keyframe seeks while dragging (fast), an exact one on release.
    func scrub(to fraction: Double, release: Bool) {
        let duration = state.duration
        guard duration > 0 else { return }
        let target = fraction * duration
        player?.seek(to: target, precision: release ? .exact : .keyframes)
        if release {
            scrub = nil
            settling = (target, Date().addingTimeInterval(Theme.seekSettle))
            activity()
        } else {
            scrub = target
            previewSeek(fraction)
        }
        syncBar()
    }

    /// Next or previous chapter, with the chapter's name on screen. Does nothing on a TV or without chapters.
    func jumpChapter(forward: Bool) {
        guard !cast.isActive, let chapters = info?.chapters,
            let target = ChapterText.jumpTarget(starts: chapters.map(\.start), position: state.position, forward: forward)
        else { return }
        if forward { player?.nextChapter() } else { player?.previousChapter() }
        osd(ChapterText.osdText(index: target, title: chapters[target].title))
    }

    /// The chapter `index` from the gear panel, with its name on screen. Does nothing on a TV.
    func jumpToChapter(_ index: Int) {
        guard !cast.isActive, let chapters = info?.chapters, chapters.indices.contains(index) else { return }
        player?.seek(to: chapters[index].start, precision: .exact)
        osd(ChapterText.osdText(index: index, title: chapters[index].title))
    }

    /// Whether there is a file to step to: the folder's edges count only without "repeat folder", which wraps.
    func canStep(forward: Bool) -> Bool {
        guard let folder else { return false }
        return canStepInFolder(index: UInt32(folder.index), count: UInt32(folder.count), forward: forward, repeat: repeatMode)
    }

    /// `expecting` is the load the step was decided for: nothing at all happens if another file is open by now.
    func stepFile(forward: Bool, play: Bool = false, expecting load: Int? = nil) {
        if let load, load != loadID { return }
        if !canStep(forward: forward) {
            osd(forward ? Strings.lastFile : Strings.firstFile)
            return
        }
        player?.stepFile(forward: forward, play: play)
    }
}
