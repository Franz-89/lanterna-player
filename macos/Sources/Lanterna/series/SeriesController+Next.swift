import AppKit
import LanternaCore

extension SeriesController {
    var nextAutoplaySettingsEnabled: Bool {
        autoplaySettingsEnabled(
            autoNext: autoNextEnabled, sleep: sleepTimer.setting(), repeatFile: controls.repeatMode == .file,
            abLoopSet: controls.abLoop != .off)
    }

    var autoplayEligible: Bool {
        LanternaCore.autoplayEligible(
            settingsEnabled: nextAutoplaySettingsEnabled, hasTrigger: next.hasTrigger(), candidate: next.isCandidate(),
            cancelled: next.isCancelled())
    }

    /// Returns true when the countdown ran out and playback went on to the next file.
    @discardableResult
    func tickNext(_ now: UInt64) -> Bool {
        next.setEnabled(enabled: nextAutoplaySettingsEnabled)
        switch next.update(position: controls.state.position, paused: controls.state.paused || sleepStopped, nowMs: now) {
        case .hidden:
            nextCounting = false
            showNext(nil)
        case .counting(let remaining):
            nextCounting = true
            showNext(remaining)
        case .playNow:
            nextCounting = false
            showNext(nil)
            startNextFile()
            return true
        }
        return false
    }

    func showNext(_ remainingMs: UInt64?) {
        let wasShown = nextShown
        let running = !controls.state.paused && !overlayOpen
        if let remainingMs, let episode = nextLabel {
            let help = Strings.format(.nextEpisodeTitle, ["episode": episode])
            let clock = CountdownClock(remainingMs: remainingMs, capturedAt: hooks.monotonic(), running: running)
            nextShown = true
            controls.view.setNextPrompt(label: Strings.text(.nextEpisodeButton), help: help, countdown: clock)
            if !wasShown { announce(help) }
        } else {
            nextShown = false
            if wasShown { controls.view.clearNextPrompt() }
        }
        if wasShown != nextShown { controls.promptFocusLost() }
    }

    /// Esc cancels the visible countdown, also with a control focused or in full screen; Return plays at once
    /// when no control has the focus. Returns whether the key was taken.
    func handleKey(_ event: NSEvent) -> Bool {
        let active = !controls.settingsOpen && !controls.menuOpen && !controls.gearOpen && !controls.view.nextPrompt.isHidden
        let key = SeriesRules.nextKey(keyCode: event.keyCode)
        let modified = SeriesRules.isModified(event.modifierFlags)
        switch nextPromptKey(
            key: key, modified: modified, repeat: event.isARepeat, hasFocus: controls.hasKeyboardFocus, promptActive: active)
        {
        case .cancel:
            nextCancel()
            return true
        case .playNow:
            nextPlayNow()
            return true
        case nil:
            return false
        }
    }

    /// The button was pressed, or Return: starts the following episode now, after checking it is still due.
    func nextPlayNow() {
        let following = followingEpisode()
        next.setCandidate(candidate: following != nil)
        nextLabel = following
        let enabled = nextAutoplaySettingsEnabled
        next.setEnabled(enabled: enabled)
        guard following != nil, enabled, promptsAllowed else {
            nextCounting = false
            showNext(nil)
            return
        }
        if next.playNow() {
            nextCounting = false
            showNext(nil)
            startNextFile()
        }
    }

    /// Plays the following episode of the file that is open now.
    func startNextFile() {
        guard controls.info != nil else { return }
        hooks.stepToNextFile(controls.loadID)
    }

    /// Cancel: the file plays to its end and playback stops there.
    func nextCancel() {
        let now = hooks.now()
        next.cancel()
        nextCounting = false
        showNext(nil)
        tickSkip(now)
        controls.osd(Strings.text(.nextEpisodeCancelled))
    }

    /// A file reached its end: what the playlist should do.
    @discardableResult
    func fileEnded() -> FileEnd {
        let held = heldEnd != nil
        heldEnd = nil
        let last = isLastFile
        if sleepTimer.fileEnded(isLastFile: last) {
            sleepFire()
            return .stop
        }
        let following = followingEpisode()
        next.setCandidate(candidate: following != nil)
        nextLabel = following
        next.setEnabled(enabled: nextAutoplaySettingsEnabled)
        let selection = hooks.playsSelection()
        if overlayHoldsNext(overlayOpen: overlayOpen, nextDue: nextCounting || autoplayEligible, selection: selection) {
            next.cancel()
            nextCounting = false
            showNext(nil)
            return .stop
        }
        let finished = next.fileEnded()
        let decision = decideFileEnd(
            facts: FileEndFacts(
                sleepStopped: sleepStopped, overlayHeld: false, nextFinishedAtEnd: finished, nextCancelled: next.isCancelled(),
                sleepPlaysThrough: sleepTimer.playsThrough(), isLast: last, inPip: controls.window.isPip,
                autoplayEligible: autoplayEligible, nextStarted: false, selection: selection, repeat: controls.repeatMode,
                canStep: controls.canStep(forward: true), questionOpen: hooks.questionOpen(), held: held))
        if finished {
            nextCounting = false
            showNext(nil)
            if decision == .advanced { startNextFile() }
        } else if decision == .advanced {
            startNextFile()
        }
        if decision == .wait { holdEnd(.here) }
        return decision
    }

    /// The next file waits for the answer to an open question; the clock looks for it.
    private func holdEnd(_ end: HeldEnd) {
        heldEnd = end
        ensureTimer()
    }

    /// One beat for an end that waits for an answer.
    func decideHeldEnd() {
        guard let held = heldEnd else { return }
        let plan = heldEndPlan(
            held: held, questionOpen: hooks.questionOpen(), atEnd: controls.hasMedia && controls.localState.eofReached,
            paused: controls.localState.paused, casting: controls.cast.isActive)
        switch plan {
        case .keep: break
        case .forget: heldEnd = nil
        case .decide:
            if held == .here { fileEnded() } else { _ = controls.cast.goesOn() }
        }
    }

    /// The file being cast reached its end on the TV: whether the next one goes there now.
    func tvEnded() -> Bool {
        let held = heldEnd != nil
        heldEnd = nil
        let last = isLastFile
        let decision = decideTvEnd(
            facts: FileEndFacts(
                sleepStopped: sleepStopped || sleepTimer.waitsForEnd(isLastFile: last), overlayHeld: false, nextFinishedAtEnd: false,
                nextCancelled: next.isCancelled(), sleepPlaysThrough: false, isLast: last, inPip: controls.window.isPip,
                autoplayEligible: false, nextStarted: false, selection: hooks.playsSelection(), repeat: controls.repeatMode,
                canStep: controls.canStep(forward: true), questionOpen: hooks.questionOpen(), held: held))
        if decision == .wait { holdEnd(.onTv) }
        return decision == .advanced
    }
}
