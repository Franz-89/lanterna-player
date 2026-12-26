import AppKit
import LanternaCore

/// Generated and translated subtitles on the window side: the words of the messages, the questions the runs ask
/// (the confirmation of a download, why the translation cannot run on this Mac) and the deletion of the models.
/// The work itself (the engines, the track in the player, what the menu shows)
/// is in the core's `SpeechController`; this class is its `SpeechHost`. The core calls the host from its own threads, so every method that touches the window hops
/// to the main thread; `settings()` and the other reads answer from a copy kept under a lock.
final class SpeechUI: SpeechHost, @unchecked Sendable {
    private unowned let controls: ControlsController
    private var controller: SpeechController?
    private let lock = NSLock()
    private var settingsCopy: Settings?
    /// The rows of the settings panel show the space of the models.
    var onRowsChanged: (() -> Void)?

    init(controls: ControlsController) {
        self.controls = controls
    }

    /// The texts the worker threads put into questions: every text of the active language by its key name.
    static var coreTexts: [String: String] { Strings.allTexts }

    // MARK: Connecting

    /// Makes the core's controller for `player`. Called once, when the controls start following the player.
    func connect(player: Player, settings: Settings?) {
        lock.withLock {
            settingsCopy = settings
            languageCode = Strings.language.code
        }
        controller = SpeechController(
            player: player, host: self, texts: Self.coreTexts, ffmpegPath: FfmpegLocator.find())
    }

    /// The settings changed (main thread): the copy the core reads follows.
    func settingsChanged(_ settings: Settings) {
        lock.withLock { settingsCopy = settings }
        controller?.surroundingsChanged()
    }

    func languageChanged() {
        lock.withLock { languageCode = Strings.language.code }
        controller?.setTexts(texts: Self.coreTexts)
    }

    func shutdown() { controller?.shutdown() }

    /// The core's controller: the transcript panel talks to it directly.
    var core: SpeechController? { controller }

    // MARK: What the player reports (any thread)

    func opening() { controller?.opening() }

    /// A file that was asked for did not open; `loading`: another one is still on its way.
    func openRefused(loading: Bool) { controller?.openRefused(loading: loading) }

    /// The file that played is gone and none took its place.
    func closed() { controller?.closed() }

    func loaded(_ info: MediaInfo) {
        controller?.loaded(media: SpeechMedia(
            path: info.path, duration: info.duration,
            speech: info.profile.speech, transcript: info.profile.transcript, tracks: info.tracks))
    }

    func tracksChanged(_ tracks: [Track]) { controller?.tracksChanged(tracks: tracks) }

    func stateChanged() { controller?.stateChanged() }

    // MARK: Commands (main thread)

    /// A question about the open file waits for its answer.
    var asks: Bool { controller?.asks() ?? false }

    var menuState: SpeechMenuState {
        controller?.menuState()
            ?? SpeechMenuState(
                run: .idle, language: nil, canGenerate: false, translateRun: .idle, translateTarget: "", translate: .noSubtitle)
    }

    /// The track the shown translation was made from: the second subtitle can show it next to the translation.
    var translationOriginal: Int64? { controller?.translationOriginal() }

    // MARK: Automatic translation (main thread)

    /// The user picked a subtitle track by hand (called before the choice is made).
    func userChoseSubtitle() { controller?.userChoseSubtitle() }
    /// The switch of the settings was turned on (translation starts as soon as it can) or off.
    func translateAutoChanged(_ on: Bool) { controller?.translateAutoChanged(on: on) }
    func settingsOpenChanged(_ open: Bool) { controller?.settingsOpenChanged(open: open) }

    func toggleGeneration() { controller?.toggleGeneration() }
    func toggleTranslation() { controller?.toggleTranslation() }
    func setSpokenLanguage(_ code: String?) { controller?.setSpokenLanguage(language: code) }

    /// Bytes the downloaded engines and models use (read from the disk).
    var spaceUsed: UInt64 { controller?.spaceUsed() ?? 0 }

    func deleteModels() { controller?.deleteModels() }

    // MARK: SpeechHost (core threads)

    func settings() -> Settings {
        // The core exists only after `connect`, which sets the copy.
        lock.withLock { settingsCopy }!
    }

    /// The core hands back the whole struct it read some time ago: only the fields it owns are taken, so a
    /// setting the user changed meanwhile is not overwritten.
    func updateSettings(settings: Settings) {
        lock.withLock { settingsCopy = settingsCopy.map { Self.applying(speech: settings, onto: $0) } ?? settings }
        DispatchQueue.main.async { [self] in
            guard let current = controls.player?.settings else { return }
            controls.applySpeechSettings(Self.applying(speech: settings, onto: current))
        }
    }

    /// `current` with the settings the speech core writes (language, measured speed, translation switches)
    /// taken from `speech`.
    static func applying(speech: Settings, onto current: Settings) -> Settings {
        var merged = current
        merged.speechLanguage = speech.speechLanguage
        merged.speechTurboRtf = speech.speechTurboRtf
        merged.translateAuto = speech.translateAuto
        merged.translateNeverAsk = speech.translateNeverAsk
        merged.transcriptLanguage = speech.transcriptLanguage
        return merged
    }

    func interfaceLanguage() -> String { lock.withLock { languageCode } }

    func castActive() -> Bool { lock.withLock { castFlag } }
    private var castFlag = false
    private var languageCode = "en"
    /// The cast state is read from the main thread and copied here for the core.
    func castChanged(active: Bool) {
        let changed = lock.withLock {
            defer { castFlag = active }
            return castFlag != active
        }
        if changed { controller?.surroundingsChanged() }
    }

    func message(message: SpeechMessage, severity: SpeechSeverity) {
        DispatchQueue.main.async { [self] in
            controls.osd(Self.text(message), severity: Self.severity(severity))
        }
    }

    func ask(id: UInt64, answers: SpeechAnswers, text: String, link: String?) {
        Self.outsideTheMainQueue { [self] in
            let yes = runQuestion(.run(id), text: text, answers: answers, link: link)
            controller?.answer(id: id, yes: yes)
            closeWithdrawn()
        }
    }

    func askWithdraw(id: UInt64) { withdraw(.run(id)) }

    func confirmDelete(megabytes: UInt64) {
        Self.outsideTheMainQueue { [self] in
            controls.dismissTransient()
            let yes = ConfirmDialog.ask(Strings.format(.speechDeleteConfirm, ["size": "\(megabytes)"]), buttons: .yesNo)
            controller?.answerDelete(yes: yes)
            closeWithdrawn()
        }
    }

    func settingsChanged() {
        DispatchQueue.main.async { [self] in onRowsChanged?() }
    }

    /// The question about translating the subtitles that are shown. The alert is the native one; the text and
    /// the words of the buttons and the box are those of the Windows window. A question the core withdraws
    /// closes, and its answer counts for nothing.
    func autoAsk(id: UInt64, source: String, target: String) {
        Self.outsideTheMainQueue { [self] in
            #if DEBUG
            // `LANTERNA_DEBUG_SPEECH=1`: the question is answered No without a dialog (checks with nobody at the keyboard).
            if ProcessInfo.processInfo.environment["LANTERNA_DEBUG_SPEECH"] != nil {
                print("auto translation question (answered no): \(source) -> \(target)")
                controller?.answerAuto(id: id, yes: false, never: false)
                return
            }
            #endif
            guard !isWithdrawn(.offer(id)) else {
                controller?.answerAuto(id: id, yes: false, never: false)
                return
            }
            let alert = Self.autoAlert(source: source, target: target)
            openQuestions[.offer(id)] = alert
            controls.dismissTransient()
            let answer = ConfirmDialog.askWithCheck(alert)
            openQuestions[.offer(id)] = nil
            controller?.answerAuto(id: id, yes: answer.agreed, never: answer.checked)
            closeWithdrawn()
        }
    }

    func autoWithdraw(id: UInt64) { withdraw(.offer(id)) }

    private func withdraw(_ question: Asked) {
        // Noted at once: the question may still be on its way to the screen.
        lock.withLock { _ = withdrawn.insert(question) }
        DispatchQueue.main.async { [self] in closeWithdrawn() }
    }

    private func isWithdrawn(_ question: Asked) -> Bool { lock.withLock { withdrawn.contains(question) } }

    /// Closes the question on screen when it was withdrawn. One that lies under another question waits: it is
    /// looked at again when that one is answered.
    private func closeWithdrawn() {
        guard let modal = NSApp.modalWindow,
            let open = openQuestions.first(where: { $0.value.window === modal }), isWithdrawn(open.key)
        else { return }
        NSApp.stopModal(withCode: .abort)
        // The modal loop looks at the stop only after an event.
        if let wake = NSEvent.otherEvent(
            with: .applicationDefined, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
            subtype: 0, data1: 0, data2: 0)
        {
            NSApp.postEvent(wake, atStart: false)
        }
    }

    /// Runs a question on the main thread but not as a block of the main queue: that queue takes nothing else until
    /// its block ends, so the player, the panels and the withdrawal of the question itself would wait for the answer.
    private static func outsideTheMainQueue(_ question: @escaping @MainActor () -> Void) {
        CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue) {
            MainActor.assumeIsolated(question)
        }
        CFRunLoopWakeUp(CFRunLoopGetMain())
    }

    func workingChanged(visible: Bool) {
        DispatchQueue.main.async { [self] in controls.setWorking(visible) }
    }

    func transcriptChanged(anotherFile: Bool) {
        DispatchQueue.main.async { [self] in controls.transcript.changed(anotherFile: anotherFile) }
    }

    func transcriptAnnounce(text: String) {
        DispatchQueue.main.async { [self] in Announcer.say(text, from: controls.view) }
    }

    /// A question the core may take back: that of a run, or the offer to translate. Each has numbers of its own.
    private enum Asked: Hashable {
        case run(UInt64), offer(UInt64)
    }

    /// The questions that are on screen (main thread).
    private var openQuestions: [Asked: NSAlert] = [:]
    /// The questions the core took back (under the lock).
    private var withdrawn: Set<Asked> = []

    /// The alert of the offer: "The subtitles of this video are in {source}. ... {target} ...", with the box.
    @MainActor
    static func autoAlert(source: String, target: String) -> NSAlert {
        let text = Strings.format(.translateAskText, ["source": languageName(source), "target": languageName(target)])
        return ConfirmDialog.makeAlert(text, buttons: .translate, check: Strings.text(.translateAskNever))
    }

    /// A language code (`en`, `pt-BR`, `eng`) in words, in the interface language; the code in capitals when
    /// the name is not known.
    static func languageName(_ code: String) -> String {
        let language = code.trimmingCharacters(in: .whitespaces).split(whereSeparator: { $0 == "-" || $0 == "_" }).first.map(String.init) ?? code
        return Strings.languageName(language) ?? code.uppercased()
    }

    func trackTitle(translated: Bool, language: String?) -> String {
        let name = language.flatMap { $0.isEmpty ? nil : (Strings.languageName($0) ?? $0.uppercased()) }
        if translated { return Strings.format(.translationTrackTitle, ["language": name ?? ""]) }
        guard let name else { return Strings.text(.speechTrackTitleUnknown) }
        return Strings.format(.speechTrackTitle, ["language": name])
    }

    // MARK: Words

    static func severity(_ severity: SpeechSeverity) -> NoticeSeverity {
        switch severity {
        case .info: .info
        case .warning: .warning
        case .error: .error
        }
    }

    static func failure(_ fail: SpeechFail) -> String {
        switch fail {
        case .network: Strings.text(.speechErrorNetwork)
        case .corrupt: Strings.text(.speechErrorCorrupt)
        case .disk: Strings.text(.speechErrorDisk)
        case .extract: Strings.text(.speechErrorExtract)
        case .unavailable: Strings.text(.speechErrorUnavailable)
        case .engine: Strings.text(.speechErrorEngine)
        case .missingFfmpeg: Strings.text(.speechErrorFfmpeg)
        case .unknown: Strings.text(.speechErrorUnknown)
        }
    }

    static func text(_ message: SpeechMessage) -> String {
        switch message {
        case .starting: Strings.text(.osdSpeechStarting)
        case .done: Strings.text(.osdSpeechDone)
        case .stopped: Strings.text(.osdSpeechStopped)
        case .downloadCancelled: Strings.text(.osdSpeechDownloadCancelled)
        case .downloadingEngine(let percent): Strings.format(.osdSpeechDownloadingEngine, ["percent": "\(percent)"])
        case .downloadingModel(let percent): Strings.format(.osdSpeechDownloadingModel, ["percent": "\(percent)"])
        case .failed(let fail): failure(fail)
        case .deleted: Strings.text(.osdSpeechDeleted)
        case .deleteFailed: Strings.text(.osdSpeechDeleteFailed)
        case .deleteBusy: Strings.text(.speechDeleteBusy)
        case .translateStarting: Strings.text(.osdTranslateStarting)
        case .translateStopped: Strings.text(.osdTranslateStopped)
        case .translateDone: Strings.text(.osdTranslateDone)
        case .translateDownloading(let percent): Strings.format(.osdTranslateDownloading, ["percent": "\(percent)"])
        case .translateFailed(let reason): Strings.format(.translationFailed, ["reason": reason])
        case .translateDownloadFailed(let fail): failure(fail)
        case .translateEngineFailed: Strings.text(.translationErrorEngine)
        case .translateSourceFailed: Strings.text(.translationErrorSource)
        case .translateUnknown: Strings.text(.translationErrorUnknown)
        case .missingFfmpeg: Strings.text(.speechErrorFfmpeg)
        }
    }

    /// Shows a question of a run and returns the answer. The buttons are the ones of the Windows dialog.
    @MainActor
    private func runQuestion(_ asked: Asked, text: String, answers: SpeechAnswers, link: String?) -> Bool {
        #if DEBUG
        // `LANTERNA_DEBUG_SPEECH=1`: questions are answered yes without a dialog (checks with nobody at the keyboard).
        if ProcessInfo.processInfo.environment["LANTERNA_DEBUG_SPEECH"] != nil {
            print("speech question (answered yes): \(text)")
            return true
        }
        #endif
        let buttons: ConfirmButtons
        switch answers {
        case .download: buttons = .download
        case .ok: buttons = .okCancel
        }
        guard !isWithdrawn(asked) else { return false }
        let alert = ConfirmDialog.makeAlert(text, buttons: buttons, link: link)
        openQuestions[asked] = alert
        defer { openQuestions[asked] = nil }
        return alert.runModal() == .alertFirstButtonReturn
    }
}
