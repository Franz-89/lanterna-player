import AppKit
import LanternaCore

extension PlayerWindow {
    // MARK: Audio

    /// The height of the title bar over the layout area (the window's content runs under it).
    var titleBarHeight: CGFloat {
        guard let content = contentView else { return 28 }
        return max(content.bounds.height - contentLayoutRect.height, 0)
    }

    /// A file with another layout opens (or nothing takes its place). The compact window is the content area of
    /// 440 × 160 pt below the title bar, with a width the user can change (`Theme.audioWindowMinW` at least) and a fixed height.
    /// It stays where the window is. Not applied while the window is fullscreen or zoomed; the video window's
    /// frame is kept, to come back to it.
    func setLayout(_ new: WindowLayout, rememberedWidth: CGFloat? = nil) {
        guard new != windowLayout else { return }
        switch new {
        case .compact:
            if sizedForVideo {
                videoFrameBeforeAudio = AudioGeometry.videoFrameToKeep(
                    current: frame, beforeFullScreen: frameBeforeFullScreen, unzoomed: unzoomedFrame,
                    fullScreen: styleMask.contains(.fullScreen), zoomed: isZoomed, previous: videoFrameBeforeAudio)
            }
            if audioWidth == nil { audioWidth = rememberedWidth }
            windowLayout = .compact
            videoRestorePending = false
            deferredFit = nil
            applyAspect()
            fitToAudio()
        case .full:
            windowLayout = .full
            // A picture or a video closes the panel of the player; one audio file after another keeps it.
            if audioPanel != nil {
                audioPanel = nil
                onAudioPanelChanged?()
            }
            audioFitPending = false
            audioPanelPending = false
            liftAudioSizeLimits()
            // The next video is fitted again, inside the window the previous one had.
            restoredFrame = videoFrameBeforeAudio ?? restoredFrame
            sizedForVideo = false
            videoRestorePending = true
            restoreVideoWindow()
            applyAspect()
        }
    }

    /// Opens the panel under the compact player, at the remembered height, or closes it: the window grows or
    /// shrinks downward, also when zoomed; in full screen when that ends. Nothing happens in the other layouts.
    func setAudioPanel(open: Bool) {
        guard windowLayout == .compact, open != (audioPanel != nil) else { return }
        audioPanel = open ? rememberedPanelHeight?() ?? CGFloat(Theme.audioPanelDefaultH) : nil
        onAudioPanelChanged?()
        audioPanelPending = true
        fitToAudio()
    }

    /// The compact size's limits go away (the minimum and maximum content size of the audio window).
    func liftAudioSizeLimits() {
        contentMinSize = minimumSize
        contentMaxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
    }

    /// Puts the window back to the video frame it had (or the empty window's size) once it is neither
    /// fullscreen nor zoomed, then runs the size rule for the video that was waiting.
    func restoreVideoWindow() {
        guard videoRestorePending, windowLayout != .compact, !styleMask.contains(.fullScreen), !isZoomed else { return }
        videoRestorePending = false
        var target = restoredFrame
        if target == nil {
            let size = frameRect(forContentRect: NSRect(origin: .zero, size: Theme.emptyContentSize)).size
            target = NSRect(x: frame.midX - size.width / 2, y: frame.maxY - size.height, width: size.width, height: size.height)
        }
        if let target, target != frame { sizeByApp { setFrame(target, display: true) } }
        if let deferred = deferredFit {
            fit(toVideo: deferred.size, mode: deferred.mode, afterCompact: deferred.forced, approved: true)
        }
    }

    /// The window moved or changed size: remembers the video window's own frame, and finishes what waited
    /// for zoom to end.
    func noteFrameChanged() {
        noteSizeChange()
        if windowLayout != .compact, !isPip, !styleMask.contains(.fullScreen), !isZoomed { unzoomedFrame = frame }
        fitToAudioIfPending()
        restoreVideoWindow()
        runDeferredFit()
    }

    /// Gives the window the compact size at its current position. A zoomed window keeps its size until it is not,
    /// but for the height of a panel just opened or closed.
    private func fitToAudio() {
        guard windowLayout == .compact, !isPip else { return }
        let zoomed = isZoomed
        guard !styleMask.contains(.fullScreen), !zoomed || audioPanelPending else {
            audioFitPending = true
            return
        }
        audioPanelPending = false
        // The width of a zoomed window stays: what waits for the zoom to end still does.
        if !zoomed { audioFitPending = false }
        let titleBar = titleBarHeight
        guard let area = (screen ?? NSScreen.main)?.visibleFrame else { return }
        let limits = AudioGeometry.heightLimits(titleBar: titleBar, area: area, panelOpen: audioPanel != nil)
        contentMinSize = NSSize(width: Theme.audioWindowMinW, height: limits.min)
        contentMaxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: limits.max)
        let target = AudioGeometry.frame(
            current: frame, titleBar: titleBar, requestedWidth: zoomed ? frame.width : audioWidth, area: area, panel: audioPanel)
        if target != frame { sizeByApp { setFrame(target, display: true) } }
    }

    /// Applies a compact size that had to wait for fullscreen or zoom to end.
    func fitToAudioIfPending() {
        if audioFitPending { fitToAudio() }
    }

    /// The user let go of a window edge: in the audio window that is the width to remember, and the height of the
    /// open panel when that changed.
    func noteDidEndLiveResize() {
        let start = heightAtResizeStart
        heightAtResizeStart = nil
        if windowLayout == .compact, audioPanel != nil, !styleMask.contains(.fullScreen), !isZoomed, let start,
            abs(contentLayoutRect.height - start) >= 0.5 {
            let height = CGFloat(audioPanelShare(height: UInt32(max(contentLayoutRect.height, 0).rounded())))
            audioPanel = height
            onAudioPanelChosen?(height)
        }
        guard windowLayout == .compact, let width = AudioGeometry.widthToRemember(
            layoutWidth: contentLayoutRect.width, fullScreen: styleMask.contains(.fullScreen), zoomed: isZoomed)
        else { return }
        audioWidth = width
        onAudioWidthChosen?(width)
    }
}
