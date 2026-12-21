import AppKit
import LanternaCore

extension SeriesController {
    /// Follows the position through the chapters and keeps the button in step.
    func tickSkip(_ now: UInt64) {
        skip.setMode(mode: skipMode)
        skip.setPaused(paused: controls.state.paused)
        let position = controls.state.position
        let duration = controls.info?.duration ?? 0
        let before = skip.segmentAt(position: position)
        // The countdown owns the end of the video, including when automatic skipping is on.
        if let before,
            SeriesRules.endSkipYieldsToNext(
                segment: before, duration: duration, nextShown: nextShown, autoplayEligible: autoplayEligible)
        {
            skip.hold(nowMs: now)
            showSkip(.hidden, nil)
            return
        }
        let view = skip.update(position: position, nowMs: now)
        if let target = view.seekTo {
            autoKind = before?.kind
            seekForSkip(target)
        }
        let shown: SkipShown
        let message: String?
        if let offer = view.offer {
            shown = .offer(offer.kind)
            message = view.autoInMs.map { Strings.format(.skipIn, ["seconds": "\(($0 + 999) / 1000)"]) }
        } else if view.undoTo != nil, let kind = autoKind, !SeriesRules.undoYieldsToNext(kind: kind, nextShown: nextShown) {
            shown = .undo(kind)
            message = SeriesRules.skippedText(kind)
        } else {
            shown = .hidden
            message = nil
        }
        showSkip(shown, message)
    }

    func showSkip(_ shown: SkipShown, _ message: String?) {
        guard shown != skipShown || message != skipMessage else { return }
        let appeared = skipShown == .hidden && shown != .hidden
        skipShown = shown
        skipMessage = message
        let label: String?
        switch shown {
        case .hidden:
            label = nil
            controls.view.clearSkipPrompt()
        case .offer(let kind):
            label = SeriesRules.skipLabel(kind)
            controls.view.setSkipPrompt(label: label!, message: message, end: SeriesRules.isEnd(kind))
        case .undo(let kind):
            label = Strings.text(.skipUndo)
            controls.view.setSkipPrompt(label: label!, message: message, end: SeriesRules.isEnd(kind))
        }
        controls.promptFocusLost()
        if appeared, let label, !controls.view.skipPrompt.isHidden { announce(label) }
    }

    private func seekForSkip(_ target: Double) {
        guard controls.info != nil else { return }
        hooks.seek(target, controls.loadID)
    }

    /// The skip key, or a press on the button: skips the chapter being played, or takes back an automatic skip.
    func skipNow() {
        // Nothing of this while a TV plays.
        guard !controls.cast.isActive else { return controls.osd(Strings.text(.skipNothing)) }
        if case .undo = skipShown {
            if let target = skip.undo() { seekForSkip(target) }
            autoKind = nil
            showSkip(.hidden, nil)
            return
        }
        let position = controls.state.position
        let duration = controls.info?.duration ?? 0
        if let segment = skip.segmentAt(position: position),
            SeriesRules.endSkipYieldsToNext(
                segment: segment, duration: duration, nextShown: nextShown, autoplayEligible: autoplayEligible)
        {
            controls.osd(Strings.text(.skipNothing))
            return
        }
        if let target = skip.skip(position: position) {
            seekForSkip(target)
            showSkip(.hidden, nil)
        } else {
            controls.osd(Strings.text(.skipNothing))
        }
    }
}
