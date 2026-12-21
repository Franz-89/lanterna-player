import AppKit
import LanternaCore

extension PlayerWindow {
    // MARK: Audio

    /// The height of the title bar over the layout area (the window's content runs under it).
    var titleBarHeight: CGFloat {
        guard let content = contentView else { return 28 }
        return max(content.bounds.height - contentLayoutRect.height, 0)
    }

    /// An audio file opens (or a video, or nothing, takes its place). The audio window is the content area of
    /// 440 × 160 pt below the title bar, with a width the user can change (360 at least) and a fixed height.
    /// It stays where the window is. Not applied while the window is fullscreen or zoomed; the video window's
    /// frame is kept, to come back to it.
    func setAudio(_ on: Bool, rememberedWidth: CGFloat? = nil) {
        guard on != isAudio else { return }
        if on {
            // Leaving Picture-in-Picture without animation: the frame below is then the window's real one.
            if isPip { leavePip(animated: false) }
            if sizedForVideo {
                videoFrameBeforeAudio = AudioGeometry.videoFrameToKeep(
                    current: frame, beforeFullScreen: frameBeforeFullScreen, unzoomed: unzoomedFrame,
                    fullScreen: styleMask.contains(.fullScreen), zoomed: isZoomed, previous: videoFrameBeforeAudio)
            }
            if audioWidth == nil { audioWidth = rememberedWidth }
            isAudio = true
            videoRestorePending = false
            deferredFit = nil
            applyAspect()
            fitToAudio()
        } else {
            isAudio = false
            audioFitPending = false
            liftAudioSizeLimits()
            // The next video is fitted again, inside the window the previous one had.
            restoredFrame = videoFrameBeforeAudio ?? restoredFrame
            sizedForVideo = false
            userResized = false
            videoRestorePending = true
            restoreVideoWindow()
            applyAspect()
        }
    }

    /// The compact size's limits go away (the minimum and maximum content size of the audio window).
    func liftAudioSizeLimits() {
        contentMinSize = Theme.minimumContentSize
        contentMaxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
    }

    /// Puts the window back to the video frame it had (or the empty window's size) once it is neither
    /// fullscreen nor zoomed, then runs the size rule for the video that was waiting.
    func restoreVideoWindow() {
        guard videoRestorePending, !isAudio, !styleMask.contains(.fullScreen), !isZoomed else { return }
        videoRestorePending = false
        var target = restoredFrame
        if target == nil {
            let size = frameRect(forContentRect: NSRect(origin: .zero, size: Theme.emptyContentSize)).size
            target = NSRect(x: frame.midX - size.width / 2, y: frame.maxY - size.height, width: size.width, height: size.height)
        }
        if let target, target != frame { setFrame(target, display: true) }
        if let deferred = deferredFit { fit(toVideo: deferred.size, mode: deferred.mode, isAudio: false) }
    }

    /// The window moved or changed size: remembers the video window's own frame, and finishes what waited
    /// for zoom to end.
    func noteFrameChanged() {
        if !isAudio, !isPip, !styleMask.contains(.fullScreen), !isZoomed { unzoomedFrame = frame }
        fitToAudioIfPending()
        restoreVideoWindow()
    }

    /// Gives the window the compact size at its current position.
    private func fitToAudio() {
        guard isAudio, !isPip else { return }
        guard !styleMask.contains(.fullScreen), !isZoomed else {
            audioFitPending = true
            return
        }
        audioFitPending = false
        let titleBar = titleBarHeight
        let height = Theme.audioClientH + titleBar
        contentMinSize = NSSize(width: Theme.audioWindowMinW, height: height)
        contentMaxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: height)
        guard let area = (screen ?? NSScreen.main)?.visibleFrame else { return }
        let target = AudioGeometry.frame(current: frame, titleBar: titleBar, requestedWidth: audioWidth, area: area)
        if target != frame { setFrame(target, display: true) }
    }

    /// Applies a compact size that had to wait for fullscreen or zoom to end.
    func fitToAudioIfPending() {
        if audioFitPending { fitToAudio() }
    }

    /// The user let go of a window edge: in the audio window that is the width to remember.
    func noteDidEndLiveResize() {
        guard isAudio, let width = AudioGeometry.widthToRemember(
            layoutWidth: contentLayoutRect.width, fullScreen: styleMask.contains(.fullScreen), zoomed: isZoomed)
        else { return }
        audioWidth = width
        onAudioWidthChosen?(width)
    }
}
