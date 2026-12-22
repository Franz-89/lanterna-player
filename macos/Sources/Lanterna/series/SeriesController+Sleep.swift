import AppKit
import LanternaCore

extension SeriesController {
    /// What the menus and the gear panel show of the timer.
    var sleepMenuState: SleepMenuState {
        SleepMenuState(
            setting: sleepTimer.setting(), minutesLeft: sleepTimer.minutesLeft(nowMs: hooks.now()), action: sleepAction)
    }

    func setSleepTimer(_ setting: SleepSetting) {
        sleepTimer.set(setting: setting, nowMs: hooks.now())
        sleepStopped = false
        cancelCountdown()
        if setting == .off { restoreVolume() }
        ensureTimer()
        // The end-of-file setting stops automatic advance: the button and the key follow it.
        settingsChanged()
        controls.osd(SeriesRules.sleepStateText(setting, minutesLeft: nil))
    }

    /// The T key: off, the minutes, the end of the file, the end of the playlist, off again.
    func cycleSleepTimer() { setSleepTimer(nextSleepSetting(current: sleepTimer.setting())) }

    func setSleepAction(_ action: SleepAction) {
        guard var settings = hooks.settings(), settings.sleepAction != action else { return }
        settings.sleepAction = action
        hooks.saveSettings(settings)
    }

    func tickSleep(_ now: UInt64) {
        if sleepTimer.tick(nowMs: now) { sleepFire() }
        tickPowerCountdown(now)
        // The end of the file is known only with a real duration: without one nothing fades.
        var endGain = 1.0
        if let duration = controls.info?.duration, duration.isFinite, duration > 0 {
            endGain = sleepTimer.endGain(remainingSecs: max(duration - controls.state.position, 0), isLastFile: isLastFile)
        }
        applyFade(min(sleepTimer.minutesGain(nowMs: now), endGain))
    }

    /// Sets the volume to `gain` times the user's own; 1 gives the user's volume back. A fade that may not run any more
    /// (a TV plays, the audio goes out as a bitstream and the volume belongs to the receiver, nothing is open) gives
    /// the level it took back too.
    private func applyFade(_ gain: Double) {
        let allowed = fadeAllowed(casting: controls.cast.isActive, passthrough: controls.passthroughActive, open: controls.hasMedia)
        let wasFading = fade.isFading()
        guard let volume = fade.drive(gain: gain, allowed: allowed, current: controls.state.volume) else { return }
        if wasFading, !fade.isFading() { returnedVolume = volume }
        hooks.setVolume(volume)
    }

    func restoreVolume() {
        guard let base = fade.restore(current: controls.state.volume) else { return }
        returnedVolume = base
        hooks.setVolume(base)
    }

    /// The user moved the volume: a fade in progress notices it by itself and gives that level back.
    func userSetVolume(_ volume: Double) {
        returnedVolume = nil
    }

    /// The volume to remember for the next launch: the user's own, not the faded one.
    func rememberedVolume(_ current: Double?) -> Double? { fade.base() ?? returnedVolume ?? current }

    /// The timer ran out.
    func sleepFire() {
        let action = sleepAction
        // Pausing is asynchronous: until the player says so, the countdown and the end of the file are held.
        sleepStopped = action != .close
        switch action {
        case .pause:
            if !controls.state.paused { hooks.pause() }
            restoreVolume()
            controls.osd(Strings.text(.osdSleepPaused))
        case .close:
            restoreVolume()
            hooks.quit()
        case .suspend, .shutdown:
            if !controls.state.paused { hooks.pause() }
            restoreVolume()
            beginPowerCountdown(action)
        }
    }

    private func beginPowerCountdown(_ action: SleepAction) {
        guard countdown == nil else { return }
        let secs = sleepPowerCountdownSecs()
        // Set before the dialog is made: an answer that comes at once must find the countdown.
        countdown = PowerCountdown(action: action, deadlineMs: hooks.now() + UInt64(secs) * 1000, shownSecs: secs, dialog: nil)
        let dialog = hooks.presentCountdown(countdownText(action, seconds: secs)) { [weak self] chosen in
            self?.dialogAnswered(chosen)
        }
        if countdown != nil { countdown?.dialog = dialog }
        ensureTimer()
    }

    private func countdownText(_ action: SleepAction, seconds: UInt32) -> String {
        Strings.format(action == .shutdown ? .sleepCountdownShutdown : .sleepCountdownSuspend, ["seconds": "\(seconds)"])
    }

    private func tickPowerCountdown(_ now: UInt64) {
        guard var current = countdown else { return }
        let left = current.deadlineMs > now ? current.deadlineMs - now : 0
        if left == 0 {
            if !current.expired {
                current.expired = true
                countdown = current
                current.dialog?.close()
            }
            return
        }
        let secs = UInt32((left + 999) / 1000)
        guard secs != current.shownSecs else { return }
        current.shownSecs = secs
        countdown = current
        current.dialog?.update(countdownText(current.action, seconds: secs))
        let key: Key = current.action == .shutdown ? .sleepCountdownOsdShutdown : .sleepCountdownOsdSuspend
        controls.osd(Strings.format(key, ["seconds": "\(secs)"]), hold: 1.5)
    }

    /// The button pressed (0 Cancel, 1 Do it now), or `nil` for a dialog closed without one.
    private static func powerChoice(_ chosen: Int?) -> PowerChoice {
        switch chosen {
        case 1: .now
        case .some: .cancel
        case nil: .closed
        }
    }

    /// The dialog closed (a button, Esc, or the app at the deadline).
    private func dialogAnswered(_ chosen: Int?) {
        guard let current = countdown else { return }
        countdown = nil
        let answer = readPowerAnswer(choice: Self.powerChoice(chosen), withdrawn: current.expired)
        let deadlinePassed = hooks.now() >= current.deadlineMs
        guard powerGoesAhead(answer: answer, deadlinePassed: deadlinePassed) else {
            controls.osd(Strings.text(.osdSleepCancelled))
            return
        }
        // The request goes to the login window and may wait for it: never on the main thread.
        let power = power, shutDown = current.action == .shutdown
        offMain { [weak self] in
            do {
                if shutDown { try power.shutDown() } else { try power.sleep() }
            } catch {
                DispatchQueue.main.async { self?.controls.osd(Strings.text(.errorPower), severity: .error) }
            }
        }
    }

    /// Something that makes the action meaningless happened (casting started, a file closed): the countdown goes.
    func cancelCountdown() {
        guard let current = countdown else { return }
        countdown = nil
        current.dialog?.close()
        controls.osd(Strings.text(.osdSleepCancelled))
    }
}

/// What the menus and the gear panel need of the timer.
struct SleepMenuState: Equatable {
    var setting = SleepSetting.off
    var minutesLeft: UInt32?
    var action = SleepAction.pause
}

/// The countdown dialog as a sheet of the player window: "Cancel" is the first button and answers Esc, "Do it
/// now" the second (no key reaches it).
final class SheetCountdown: CountdownDialog {
    let alert = NSAlert()
    private weak var window: NSWindow?

    init(window: NSWindow?, text: String, answer: @escaping (Int?) -> Void) {
        self.window = window
        alert.messageText = text
        alert.alertStyle = .warning
        alert.addButton(withTitle: Strings.text(.setupCancel))
        alert.addButton(withTitle: Strings.text(.sleepNow))
        // Esc cancels in every language: NSAlert only finds its Esc button by the English title "Cancel".
        // Return then does nothing and Space presses the focused Cancel: no key reaches "Do it now".
        alert.buttons[0].keyEquivalent = "\u{1b}"
        let finish: (NSApplication.ModalResponse) -> Void = { response in
            switch response {
            case .alertFirstButtonReturn: answer(0)
            case .alertSecondButtonReturn: answer(1)
            default: answer(nil)
            }
        }
        if let window, window.isVisible {
            alert.beginSheetModal(for: window, completionHandler: finish)
        } else {
            // No window to hang the sheet on: the Mac is left alone.
            DispatchQueue.main.async { finish(.alertFirstButtonReturn) }
        }
    }

    func update(_ text: String) { alert.messageText = text }

    func close() {
        guard let window, window.attachedSheet === alert.window else { return }
        window.endSheet(alert.window, returnCode: .abort)
    }
}
