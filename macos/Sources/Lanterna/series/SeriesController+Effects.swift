import AppKit
import LanternaCore

extension SeriesController {
    /// Carries out what the session asked, in order.
    func carryOut(_ effects: [SeriesEffect]) {
        // Before the effects: a sleep request finds the Mac free to sleep.
        holdAwake()
        for effect in effects {
            switch effect {
            case .skip(let shown, let autoInSecs, let appeared): showSkip(shown, autoInSecs: autoInSecs, appeared: appeared)
            case .next(let button): showNext(button)
            case .seek(let load, let target): hooks.seek(target, Int(load))
            case .playNext(let load, _): hooks.stepToNextFile(Int(load))
            case .castNext: _ = controls.cast.goesOn()
            case .fadeGain(let gain): hooks.setFadeGain(gain)
            case .pause: hooks.pause()
            case .close: hooks.quit()
            case .askPower(let id, let text): askPower(id: id, text: text)
            case .powerSeconds(let text): openQuestion?.dialog?.update(text)
            case .closePower(let id): closePower(id: id)
            case .runPower(let action): runPower(action)
            case .notice(let notice):
                controls.osd(notice.text, severity: Self.severity(notice.severity), hold: notice.holdSeconds)
            }
        }
    }

    private static func severity(_ severity: SeriesSeverity) -> NoticeSeverity {
        switch severity {
        case .info: .info
        case .warning: .warning
        case .error: .error
        }
    }

    // MARK: The buttons

    private func showSkip(_ shown: SkipShown, autoInSecs: UInt64?, appeared: Bool) {
        let label: String?
        switch shown {
        case .hidden:
            label = nil
            controls.view.clearSkipPrompt()
        case .offer(let kind):
            let text = SeriesRules.skipLabel(kind)
            let message = autoInSecs.map { Strings.format(.skipIn, ["seconds": "\($0)"]) }
            label = text
            controls.view.setSkipPrompt(label: text, message: message, end: chapterIsEnd(kind: kind))
        case .undo(let kind):
            let text = Strings.text(.skipUndo)
            label = text
            controls.view.setSkipPrompt(label: text, message: SeriesRules.skippedText(kind), end: chapterIsEnd(kind: kind))
        }
        controls.promptFocusLost()
        if appeared, let label, !controls.view.skipPrompt.isHidden { announce(label) }
    }

    private func showNext(_ button: NextButton?) {
        guard let button else {
            controls.view.clearNextPrompt()
            controls.promptFocusLost()
            return
        }
        let help = Strings.format(.nextEpisodeTitle, ["episode": button.episode])
        let clock = CountdownClock(remainingMs: button.remainingMs, capturedAt: hooks.monotonic(), running: button.running)
        controls.view.setNextPrompt(label: Strings.text(.nextEpisodeButton), help: help, countdown: clock)
        if button.appeared {
            announce(help)
            controls.promptFocusLost()
        }
    }

    // MARK: The power question

    private func askPower(id: UInt64, text: String) {
        let question = PowerQuestion(id: id)
        // Set before the dialog is made: an answer that comes at once must find it.
        openQuestion = question
        let dialog = hooks.presentCountdown(text) { [weak self] chosen in
            self?.questionClosed(question, chosen: chosen)
        }
        if !question.answered { question.dialog = dialog }
    }

    private func closePower(id: UInt64) {
        guard let question = openQuestion, question.id == id, let dialog = question.dialog else { return }
        question.withdrawn = true
        dialog.close()
    }

    /// The button pressed (0 Cancel, 1 Do it now), or `nil` for a dialog closed without one.
    private static func powerChoice(_ chosen: Int?) -> PowerChoice {
        switch chosen {
        case 1: .now
        case .some: .cancel
        case nil: .closed
        }
    }

    /// The dialog closed (a button, Esc, or the app at the deadline). What it was is read now, not later.
    private func questionClosed(_ question: PowerQuestion, chosen: Int?) {
        guard !question.answered else { return }
        question.answered = true
        if openQuestion === question { openQuestion = nil }
        let choice = Self.powerChoice(chosen)
        call { session, facts in
            session.powerAnswered(id: question.id, choice: choice, withdrawn: question.withdrawn, facts: facts)
        }
    }

    /// The Mac suspends or shuts down: what a computer that goes down would lose is saved first.
    private func runPower(_ action: SleepAction) {
        hooks.saveBeforePower()
        // The request goes to the login window and may wait for it: never on the main thread.
        let power = power, shutDown = action == .shutdown
        offMain { [weak self] in
            do {
                if shutDown { try power.shutDown() } else { try power.sleep() }
            } catch {
                DispatchQueue.main.async { self?.controls.osd(Strings.text(.errorPower), severity: .error) }
            }
        }
    }
}
